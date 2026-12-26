# RustyBlox

A high-performance PIVX blockchain explorer written in Rust. RustyBlox syncs
directly from PIVX Core's block files for speed, indexes into RocksDB, and
serves a drop-in Blockbook v2 API (REST + `/websocket` JSON protocol) and a
Vue frontend with a full analytics suite.

## Highlights

- **Fast**: full mainnet sync (12M+ transactions) in ~20 minutes on desktop
  hardware: blk-file parsing guided by Core's own LevelDB block index, with
  parallel file processing and batched RocksDB writes.
- **Core-accurate**: transaction classification, script/address extraction
  (P2PKH, P2SH, P2PK, cold-staking P2CS, exchange/EXM, zerocoin, sapling) and
  the emission schedule are implemented 1:1 against PIVX Core and verified
  against mainnet RPC. Address balances reconcile exactly with the reference
  Blockbook instance.
- **Blockbook v2 drop-in**: the `api/v2` surface implements the Blockbook
  contract (status envelope, paginated blocks, addresses/xpubs/UTXOs with live
  mempool overlays, fiat tickers, broadcast, the `/websocket` JSON protocol),
  so wallets and scripts already speaking Blockbook switch by changing the
  host.
- **Analytics engine**: precomputed daily series and snapshots: transaction
  volumes by type, fees, active/new addresses, staking participation derived
  from chain difficulty, rewards and APY, coin-days destroyed, HODL age bands,
  rich list with Gini/Nakamoto coefficients, cold-staking adoption, treasury
  payout history, orphan rates, block sizes and intervals.
- **Live**: WebSocket feeds for blocks, transactions and mempool; the monitor
  follows the chain tip via RPC after the initial file-based sync.
- **Governance**: proposal vote history that survives the node's own pruning,
  the funded set and payouts per superblock, and an optional vote log of
  everything pivxd accepts and rejects, with rejected votes traced to their
  masternode and grouped by funding transaction.

## Requirements

- Rust **1.88.0** (pinned by `rust-toolchain.toml`; rustup picks it up
  automatically)
- A synced **PIVX Core** node on the same machine, with RPC enabled and
  readable `blocks/` data (blk files + LevelDB block index)
- Clang, CMake (for RocksDB/LevelDB bindings); on Debian/Ubuntu also
  `libclang-dev pkg-config libssl-dev`
- Node 20.19+ or 22.12+ (to build the frontend)

## Quick start

```bash
# 1. Configure
cp config.toml.example config.toml
#    set [rpc] host/user/pass to match your pivx.conf (port = the node's rpcport;
#    Core defaults: 51473 mainnet, 51475 testnet),
#    [paths] blk_dir to your PIVX blocks directory and pivx_data_dir to its parent

# 2. Build the frontend first: the backend looks for it only at startup
(cd frontend && npm ci && npm run build)

# 3. Build and run (initial sync, then serves the API + frontend)
cargo build --release
./target/release/rustyblox
```

The explorer listens on `http://localhost:3005` (configurable via
`[server]` in `config.toml`) and serves both the API and the built frontend.

Testnet: set `RUSTYBLOX_NETWORK=testnet6` in the environment (in Docker, under
`environment:` of the `rustyblox` service). Regtest is not supported.

## Docker

The compose stack runs the backend, the previous UI (`frontend-legacy/`), and
Prometheus + Grafana. The PIVX node is not included.

1. `cp config.toml.example config.toml`, then set for the container:
   - `[paths]`: `db_path = "/data/blocks.db"`, `blk_dir = "/pivx/blocks"`,
     `pivx_data_dir = "/pivx"`.
   - `[rpc] host`: an address the container can reach. `127.0.0.1` is the
     container itself; Docker Desktop offers `http://host.docker.internal:<rpcport>`.
     On Linux, `rpcbind` and `rpcallowip` in `pivx.conf` must admit the Docker network.
2. Mount the node's data directory. The initial sync reads its block files, and
   neither compose file mounts them. In `docker-compose.override.yml`:
   ```yaml
   services:
     rustyblox:
       volumes:
         - /path/to/.pivx:/pivx:ro
   ```
   The container runs as uid 1000, which needs read access there and write
   access to `./data`.
3. In `ops/prometheus/prometheus.yml` (prod compose: `/etc/rustyblox/prometheus.yml`), change the `rustyblox` target from
   `localhost:3005` to `rustyblox:3005`. `localhost` is the Prometheus container.
4. Set a Grafana password and start:
   ```bash
   touch .env && chmod 600 .env
   echo "GRAFANA_ADMIN_PASSWORD=$(openssl rand -hex 16)" >> .env
   docker compose up -d
   ```

The explorer is on port 3002, including `/api` and `/websocket`. The raw API
(`:3005`), Grafana (`:3000`) and Prometheus (`:9090`) listen on 127.0.0.1 only;
reach them remotely over an SSH tunnel. An existing `grafana-data` volume keeps
the password it was created with, so change an old `admin` login in Grafana
itself. Import `ops/grafana/dashboards/rustyblox-improved.json` by hand; this
stack does not mount the dashboards or `alerts.yml`, so no alerts run.

`docker-compose.prod.yml` adds resource limits and log rotation, serves the UI on
port 80, and reads `config.toml`, `prometheus.yml` and `grafana/` (provisioning) from
`/etc/rustyblox`. Create those first, make `/var/rustyblox/data` writable by uid 1000,
and replace `monitoring.yourdomain.com` in the file. An override file is not picked up with `-f`, so pass both:
`docker compose -f docker-compose.prod.yml -f docker-compose.override.yml up -d`.
It publishes 443, but the bundled nginx has no TLS listener: terminate TLS in
front of it, drop the `443:443` line if that runs on the same host, and set
`set_real_ip_from` / `real_ip_header` in `frontend-legacy/nginx.conf`, or all visitors
share one IP's rate and connection limits. The public instance runs bare-metal behind `ops/nginx-rustyblox.conf`.
See `ops/README.md` for monitoring.

## API overview

Blockbook v2 drop-in (`/api/v2/...`):

| Endpoint | Purpose |
|---|---|
| `/api/v2` (also `/api`, `/api/status`) | Blockbook status envelope |
| `status`, `health` | compact sync state, liveness (PIVX extension) |
| `block/{height\|hash}` (paginated), `block-index/{h}`, `rawblock/{id}`, `block-detail/{h}` | blocks |
| `tx/{txid}`, `tx-specific/{txid}`, `/api/rawtx/{txid}`, `sendtx` (GET/POST) | transactions, broadcast |
| `address/{addr}`, `utxo/{addr}`, `xpub/{xpub}`, `balancehistory/{addr}` | addresses, wallets (live mempool overlays) |
| `mempool`, `mempool/{txid}` | unconfirmed transactions |
| `estimatefee/{blocks}`, `feestats/{height\|hash}` | fee estimate, per-block fee stats |
| `tickers`, `tickers-list`, `multi-tickers/` | daily fiat rates, today's refreshed every 15 min, mainnet only (disable via `[price] fiat_sampler = false`) |
| `price`, `moneysupply`, `block-stats/{count}` | live price, supply, recent block stats (PIVX extension) |
| `mncount`, `mnlist`, `relaymnb/{hex}` | masternodes |
| `budgetinfo`, `budgetprojection`, `finalizedbudgets`, `budgetvotes/{name}`, `budgetvotecounts`, `budgetpayouts?sb=`, `mnrawbudgetvote` (POST) | governance |
| `govlog?hours=24\|168`, `govgroups?hours=24\|168` | budget vote log and identical-ballot groups (PIVX extension; see Governance vote log below) |
| `search/{query}` | height / hash / txid / address resolution |

The full reference (params, cache TTLs, money units) is served by the explorer
itself at `/#/api` (not in the previous UI that Docker ships).

Analytics (`/api/v2/analytics/...`): `transactions`, `staking`, `network`,
`supply`, `richlist`, `wealth-distribution`, `hodl`, `treasury`,
`coldstaking`, `snapshots`. Most are served from precomputed series; address-based
ones answer 503 during an address reindex.

WebSockets: `/websocket` speaks the Blockbook JSON protocol (queries +
subscriptions); `/ws/blocks`, `/ws/transactions`, `/ws/mempool` are simple
one-way push channels used by the explorer UI.
Prometheus metrics: `/metrics` (block this path at the edge in production;
`ops/nginx-rustyblox.conf` does).

## Operations

- `target/release/db-marker get|clear <marker>`: inspect or reset sync
  phase markers. Stop the explorer first, even for `get` (e.g. `clear address_index_complete` forces a full address
  index + analytics rebuild on next start; takes minutes, not hours).
- `target/release/db-query`: read-only diagnostics against a running
  instance (spent-record lookups, outpoint spender search).
- Re-syncing from scratch takes ~20 minutes on desktop hardware and up to ~2 h
  on a small VPS, plus up to about an hour in the background for the daily charts: stop the explorer, remove
  the database directory from `[paths] db_path`, start again.
- `[paths] gov_db_path` (default `gov.db` beside `db_path`) holds governance vote
  history polled from the node. It cannot be rebuilt: the node overwrites
  votes and deletes expired proposals. Keep it out of any resync and back it
  up. If this store cannot be opened or written, the explorer keeps serving
  but governance history stops; check the log for "governance". A poll is
  skipped when the system clock is more than 2 h from the tip block time.

### Governance vote log (optional)

`target/release/rustyblox-govlog` runs on the pivxd host and records the
budget votes pivxd logs but RPC never shows: arrival time, votes it rejected
and why, and proposals it removed. The explorer shows them in the
Governance "Vote log" tab and at `/api/v2/govlog`. Without it the tab answers
503 and the rest of the explorer is unaffected; `/api/v2/govgroups`
(identical ballots) needs only `gov.db` and works either way.

1. Turn on budget logging in pivxd: `debug=mnbudget` in `pivx.conf` (kept
   across restarts), or `pivx-cli logging '["mnbudget"]'` at runtime (lost on
   restart).
2. Install `ops/rustyblox-govlog.service`. Run it as the user that owns
   `debug.log` (mode 0600). Set:
   - `--log`: pivxd's `debug.log` (testnet: under the network subdirectory).
   - `--db`: where the sidecar keeps its store, e.g. beside `gov.db`.
   - `--p2p`: pivxd's P2P address, not RPC; find it with `ss -ltnp | grep
     pivxd` (Core defaults: 51472 mainnet, 51474 testnet; Blockbook layouts differ). Use an IP
     literal. Optional: without it, votes rejected as older or too soon show
     only their hash, which is all Core logs for them.
3. Give the explorer's user read access to the `--db` directory (shared group
   or the default 022 umask). The explorer opens it as a RocksDB secondary and
   creates `govlog-secondary/` beside `gov.db`.
4. Set `[governance] govlog_db_path` to the `--db` path and restart the
   explorer. A store that is missing at start is retried on each request, so
   start order does not matter. No reindex.
5. Check: the sidecar journal shows `govlog sidecar started`, with
   `recovered rejected votes` lines once `--p2p` reads votes back; the
   explorer log shows `vote log store (sidecar, read-only)`;
   `rustyblox-govlog report --db <path>` prints a summary;
   `curl localhost:<port>/api/v2/govlog?hours=24` returns JSON.

Upgrading: rebuild, copy the new `rustyblox-govlog` binary to where the unit
runs it from, restart the unit. The sidecar and explorer restart
independently.

What the data can and cannot show:
- Coverage starts at the earliest log line the sidecar read. Lines lost to
  logrotate (copytruncate) while it was down are recorded as gaps. Events are
  kept 90 days by default (`--retention-days`).
- With `--p2p`, a vote rejected as older or too soon is read back from
  pivxd's seen-vote map, usually within ~30 s, and stored with its masternode,
  proposal, choice and signed time. Read-back covers rejections from the
  last 24 h; pivxd drops entries when it rebuilds that map, and older rows
  stay hash-only.
- Evidence levels: `signed` (signature verified, signed at or after the
  stored vote within an hour), `seen` (these exact vote fields are already in
  `gov.db`; the hash excludes the signature, so a resend and an identical
  re-signing look the same), `older` (signature verified, signed before the
  stored vote: resent or backdated, the data cannot tell), `claimed` (names a
  collateral whose signature was never checked).
- Rejected votes are grouped by reason, proposal, choice and evidence, and by
  the transaction that funded each collateral. Collaterals funded by one
  transaction were created together; identical-ballot groups report how many
  funding transactions their members come from. Neither proves a common
  owner.
- Future-dated votes are refused before pivxd checks their signature, so
  the collateral they name is a claim only.

Troubleshooting:
- `/api/v2/govlog` 503 `vote log unavailable`: the server log line with
  the same text names the cause (store missing, permissions). `vote log not
  configured`: set `governance.govlog_db_path`.
- Sidecar `vote recovery: node unreachable over P2P`: wrong `--p2p` port or
  pivxd down; it retries every 60 s and logs once per outage.
- No vote lines at all: check that `mnbudget` logging is on (`pivx-cli
  logging`); outside voting campaigns votes arrive a few per hour.

## Repository layout

```
src/             backend (sync pipeline, parsers, API, analytics)
frontend/        the shipped Vue 3 frontend
frontend-legacy/ previous UI; the Docker frontend image still ships it
ops/             Prometheus/Grafana monitoring, nginx edge config, sidecar unit
tools/           diagnostics, maintenance, and the governance log sidecar
```

## License

MIT, see [LICENSE](LICENSE).
