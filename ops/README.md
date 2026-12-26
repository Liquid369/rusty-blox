# rusty-blox Monitoring Stack Setup

## Quick Start

Docker stack below. For native Prometheus and Grafana see `NATIVE_SETUP.md`;
on a Linux host with the API on 127.0.0.1, native is the simpler choice.

### 1. Start Monitoring Stack

Prometheus runs in a container, so first change the `rustyblox` target in
`ops/prometheus/prometheus.yml` from `localhost:3005` to an address it can reach
(`host.docker.internal:3005` on Docker Desktop; see Troubleshooting for Linux).

```bash
cd ops/
touch .env && chmod 600 .env
echo "GRAFANA_ADMIN_PASSWORD=$(openssl rand -hex 16)" >> .env   # once; every docker-compose command reads it
docker-compose up -d
```

This starts:
- **Prometheus** on port **9091** (http://localhost:9091)
- **Grafana** on port **3002** (http://localhost:3002)

Both run on non-default ports to avoid conflicts (3000 and 9090 are the stock Grafana/Prometheus ports and are often taken).

### 2. Start rusty-blox

Make sure rusty-blox is running and exposing metrics:

```bash
cd ..
cargo run --release --bin rustyblox
```

Metrics are exposed on the API port: `http://localhost:3005/metrics`

### 3. Access Grafana

1. Open http://localhost:3002
2. Login with:
   - Username: `admin`
   - Password: the `GRAFANA_ADMIN_PASSWORD` set at first start
3. Navigate to **Dashboards** → **rusty-blox** folder
4. Open **"rusty-blox Monitoring - Improved"**

### 4. Verify Metrics

Check Prometheus is scraping metrics:
1. Open http://localhost:9091
2. Go to **Status** → **Targets**
3. Verify `rustyblox` target shows as **UP**

## Dashboard Overview

The main dashboard shows:

- Sync progress, blocks behind, indexed height, chain tip height
- RPC latency p50/p95: `getblockhash`, `getblockcount`, `getblock`
- DB flush latency p50/p95 and batch size, by column family

Known gap: the first three use `stage="block_index"`, set at startup and during bulk
sync. While the explorer follows the tip they fall behind by one block a minute. For
the live height query `rustyblox_indexed_height{stage="rpc_monitor"}`.

## Useful Commands

```bash
# View logs
docker-compose logs -f grafana
docker-compose logs -f prometheus

# Restart services
docker-compose restart

# Stop services
docker-compose down

# Stop and remove volumes (fresh start)
docker-compose down -v

# Check resource usage
docker stats rustyblox-grafana rustyblox-prometheus
```

## Configuration Files

- **ops/docker-compose.yml** - Container orchestration
- **ops/prometheus/prometheus.yml** - Prometheus scrape config
- **ops/prometheus/alerts.yml** - Alert rules
- **ops/grafana/provisioning/** - Auto-provisioning configs
- **ops/grafana/dashboards/** - Dashboard JSON files

## Customization

### Change Ports

Edit `ops/docker-compose.yml`:
```yaml
grafana:
  ports:
    - "127.0.0.1:3002:3000"  # change 3002 to any free port; keep 127.0.0.1
```

### Change Admin Password

Change it in Grafana under Profile, Change password. `GRAFANA_ADMIN_PASSWORD` is
applied only when the `grafana-data` volume is first created, so editing it and
restarting leaves the old password active.

### Add More Dashboards

1. Create dashboard in Grafana UI
2. Export as JSON
3. Save to `ops/grafana/dashboards/`
4. Refresh Grafana (it auto-loads within 10s)

## Troubleshooting

### Prometheus not scraping rustyblox

**Check rustyblox is running:**
```bash
curl http://localhost:3005/metrics
```

**Check the target in `ops/prometheus/prometheus.yml`:**

| Setup | Target |
|---|---|
| Native Prometheus | `localhost:3005` (shipped value) |
| `ops/docker-compose.yml` on Docker Desktop | `host.docker.internal:3005` (not tested with the API on 127.0.0.1) |
| `ops/docker-compose.yml` on Linux | the host IP; needs `server.host` on that address and a firewall on 3005 |
| Root `docker-compose.yml` (its own Prometheus) | `rustyblox:3005` |

All setups share this file, so change it back when switching. The root stack publishes 3005 on 127.0.0.1 only, so a host IP does not reach it.

### Grafana shows "No Data"

1. Check Prometheus target is UP: http://localhost:9091/targets
2. Verify metrics exist in Prometheus: http://localhost:9091/graph
   - Query: `rustyblox_indexed_height`
3. Check time range in Grafana (top right)

### Port Conflicts

If ports 3002 or 9091 are already in use:

```bash
# Find what's using the port
lsof -i :3002
lsof -i :9091

# Change ports in docker-compose.yml
```

## Metrics Catalog

`curl http://localhost:3005/metrics` lists every metric that has a value, with its HELP text.

Key metrics:
- `rustyblox_indexed_height` - Current sync height
- `rustyblox_blocks_behind_tip` - How far behind network
- `rustyblox_rpc_connected` - RPC connection status (0/1)
- `rustyblox_reorg_events_total` - Reorgs handled

`rustyblox_blocks_processed_total` counts blocks imported by a full sync, not
blocks followed at the tip. These are registered but never updated:
`rustyblox_transactions_processed_total`, `rustyblox_invariant_violations_total`,
`rustyblox_tx_parse_errors_total`, `rustyblox_process_resident_memory_bytes`.

## Alert Rules

Prometheus includes pre-configured alerts in `ops/prometheus/alerts.yml`, including:

- **HighBlockLag** - more than 100 blocks behind for 10 minutes
- **RPCConnectionLost** - RPC disconnected for 2 minutes
- **HighErrorRate** - about 10 DB + RPC errors/minute for 5 minutes
- **ExcessiveReorgs** - more than 6 reorgs per 10 minutes, for 10 minutes
- **DeepReorg** - last reorg deeper than 10 blocks; stays on until the next reorg or a restart

Known gaps: `BlockProcessingStalled` is not usable, because its counter moves only
during a full sync: it fires at the tip after one. `HighErrorRate` stays silent until
both a DB and an RPC error have occurred. `CacheHitRateLow` measures the API response cache. `InvariantViolation`,
`HighMemoryUsage` and `HighParseErrorRate` never fire (metrics not updated).
`LowDiskSpace` needs node_exporter.

Alerts show in Prometheus UI: http://localhost:9091/alerts

To receive alert notifications, configure Alertmanager (optional).

Useful queries:
- RPC p99: `histogram_quantile(0.99, sum by (le, method) (rate(rustyblox_rpc_call_duration_seconds_bucket[5m])))`
- RPC errors by type: `sum by (error_type) (rate(rustyblox_rpc_errors_total[5m]))`
- Uptime: `time() - rustyblox_service_start_timestamp_seconds`

## Support

- Metrics missing: Verify rustyblox is exposing them
- Performance: Grafana/Prometheus use ~200MB RAM each
