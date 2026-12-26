# Maintenance & Diagnostic Tools

Production diagnostic, maintenance, and utility tools for the explorer, organized
under `tools/<category>/` and declared as `[[bin]]` in the root `Cargo.toml`:

```bash
cargo run --release --bin <tool-name> -- [args]      # always use --release
```

**DB path:** every tool resolves the RocksDB path from **`config.toml`**
(`paths.db_path`), so run each from the repo root (where `config.toml` lives); no
hardcoded paths. `inspect-leveldb` is the exception: it takes a LevelDB path as
its argument or in `LEVELDB_PATH`. To point a tool at a different DB without editing config, set
`DB_PATH`:

```bash
DB_PATH=/srv/rustyblox/data/blocks.db cargo run --release --bin <tool>
```

**Safety:**
- **Read-only** tools open RocksDB read-only or as a *secondary* instance, safe to
  run **while the explorer is running**.
- **Read-write (RW)** tools take the RocksDB lock: **stop the backend first**, and
  back up the DB before maintenance.

---

## Live daily-analytics ops (`live_analytics` feature)

The live updater keeps the `analytics_tx_day:<date>` blobs current as the monitor
advances. Gated by `analytics_live_ready` (set only by a full enrich) + the
`analytics_live_height` watermark.

### `build-orphan-index` - rebuild the orphan index *(RW, backend stopped)*
Builds the persistent orphan index (`orphanseen:` / `orphancount:`) from the
`blocks` CF + blk-tail's `tail_blocks`, then rewrites every `analytics_tx_day`
blob's `orphan_blocks` from the persistent count. **Run once** after first enabling
the feature (existing orphans are unmarked until this runs). Idempotent. Afterwards
the live tail-only path maintains it automatically.

### `reset-live-watermark [days=2]` - repair a stale/partial live window *(RW, backend stopped)*
Deletes the last `N` calendar days' `analytics_tx_day` blobs and their difficulty/
interval side keys, and resets `analytics_live_height` so Lane I rebuilds those days
on the next tick. Treasury data is not touched. `N` is 1 or 2.
Refuses to run unless `sync.live_analytics = true`, `sync.live_analytics_shadow = false`,
`sync.auto_start` is on, `analytics_live_ready` is set, the indexed tip is under a day
old and Lane I is not behind the days to redo: otherwise they would not be rebuilt
correctly. `DB_PATH` may not name another DB here. It reads those settings from
the `config.toml` in the current directory, so use the same file as the explorer (in
Docker, the mounted one). Restart the explorer right after; staker, address and orphan
counts return within about an hour.
Use when the watermark ended up ahead of actual coverage (e.g. a day shows
too few `blocks` and drops off the chart).

### `live-debug` - dump live-analytics state *(read-only)*
Prints `sync_height`, the live watermark, the ready/complete flags, the
`analytics_tx_days` index tail, and four fixed day blobs (2026-06-17 to 20). First stop when the analytics
look frozen or wrong.

---

## Address index & balances

### `rebuild-address-index` - clear + rebuild the address index *(RW, backend stopped, ~10–30 min)*
Clears the old index and rebuilds it via the canonical `enrich_addresses` module
(Pass 1 finds spent outputs, Pass 2 indexes only unspent), so it stays consistent
with normal sync. It exits without waiting for the daily analytics pass, so the
charts need a full re-enrich by the explorer afterwards. Use after an enrichment-logic change, index corruption, or
balance drift across many addresses.

### `import-chainstate` - verify balances vs PIVX Core *(RW)*
Compares explorer balances with a prepared copy of Core's chainstate LevelDB
(`paths.chainstate_copy_dir`). Does not change explorer balances, but takes the DB
lock: stop the backend.

### `diagnose-address [ADDRESS]` - deep address analysis *(backend stopped)*
Dumps an address's UTXOs, tx history, and balance. Writes nothing, but opens the
DB read-write, so it needs the lock. Use to troubleshoot a specific balance discrepancy.

---

## Heights & orphans

All three write heights: back up first. None proves that a tx belongs to its block.
Core's block index is read from the macOS default path only.

### `revalidate-heights` - reset heights from the local `B` index *(RW)*
Uses the local per-height tx lists, so a wrong `B` entry gives a wrong height.

### `validate-all-tx-heights` - orphan-mark impossible heights *(RW)*
Sets -1 on records whose height is unresolved or not in Core's chain. Never assigns a
correct height: do not run it to fix -1 records.

### `mark-orphaned-zero-height` - resolve height=0 txs *(RW)*
Writes the height found in the local `B` index, or -1 if there is none.

### `count-orphans` - orphan count for one address *(read-only)*
Counts orphaned transactions of a hardcoded test address. (`analyze-orphans` lives in
the `tools/diagnostics/` sub-crate, see below.)

---

## Sync validation

### `validate-sync` - full sync validation *(read-only)*
Reports tx counts, the address-index marker and orphan
counts, and compares one fixed address's transaction count with explorer.pivx.org. Run after the initial
sync, after any maintenance tool, and periodically as a production health check.

---

## Diagnostics *(read-only, safe while running)*

| Tool | Purpose |
|---|---|
| `check-db` | chain state, sample heights and record counts (first-line look, not an integrity check) |
| `db-query <spent\|find-spender> <txid> <vout>` | look up a spent-UTXO undo record |
| `inspect-leveldb` | inspect a **copy** of PIVX Core's block-index LevelDB; it takes the LevelDB lock, so not the live one |

`db-marker <get|clear> <marker>` and `db-marker set-height <marker> <i32>` read or
write a `chain_state` marker (e.g. `address_index_complete`). *(RW, backend
stopped, even for `get`)*

Additional ad-hoc diagnostics live in the nested `tools/diagnostics/` sub-crate
(`verify-txid-format`, `diagnose-tx`, `find-xpub-address`, `analyze-orphans`). Run
them from the repo root, where `config.toml` is:
`cargo run --release --manifest-path tools/diagnostics/Cargo.toml --bin <name>`.

---

## Governance vote log sidecar

`rustyblox-govlog` is a long-running service for the pivxd host, not a one-off
tool; its own `--db` store is separate from the explorer DB. Setup, flags and
troubleshooting: README, "Governance vote log".

| Command | Purpose |
|---|---|
| `rustyblox-govlog run --log <debug.log> --db <dir> [--p2p <pivxd P2P addr>] [--retention-days 90]` | follow `debug.log`, store vote events; with `--p2p`, read back votes rejected as older or too soon *(RW on its own store; read-only toward pivxd)* |
| `rustyblox-govlog report --db <dir> [--hours 24] [--recent 20]` | summary of the store *(read-only, safe while `run` is live)* |

---

## Migration & export

### `backfill-offsets` - backfill offset mappings from Core LevelDB *(RW, one-time)*
Reads offset mappings from PIVX's block index into the RocksDB `chain_metadata` CF.
Reads Core from the macOS default path only.
Prerequisite: Core synced with the block index available. Consider a full resync
as an alternative.

### `export-txids` - export one address's txids *(read-only)*
Writes the txids of a hardcoded test address to `/tmp/our_txids.txt`.

---

## Testing

### `test-parser` - parse one known transaction *(read-only)*
Parses one hardcoded mainnet tx from the DB and prints the result. Exits 0 even on a
parse error, so read the output. The unit tests are the regression suite.

---

## Re-enabling a flag-gated feature

Both are **off by default** in `config.toml`:

- `sync.live_analytics` - the live daily-analytics updater. Activates only after a
  full enrich sets `analytics_live_ready`. Run `build-orphan-index` once for the
  orphan metric. Use `sync.live_analytics_shadow = true` +
  `sync.live_analytics_shadow_validate_days = N` to validate against the enrich
  before promoting (`shadow = false`).
- `sync.live_tail_blkfiles` - blk-file tailing for live orphan capture (feeds the
  orphan index via the private `tail_blocks` CF).

---

## Troubleshooting

- **Database connection errors:** confirm `paths.db_path` in `config.toml`, or pass
  `DB_PATH=…`. Read-only tools can run while the backend is up; RW tools cannot.
- **Slow:** always build/run with `--release` (debug is ~10× slower).
- **Won't build:** `cargo clean && cargo build --release --bin <tool>`.
