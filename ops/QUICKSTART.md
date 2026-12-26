# Monitoring quick start

Setup: `README.md` (Docker) or `NATIVE_SETUP.md` (macOS, native).

| Port | Service |
|---|---|
| 3002 | Grafana, login `admin` / the `GRAFANA_ADMIN_PASSWORD` set at first start |
| 9091 | Prometheus |
| 3005 | rustyblox API, UI and `/metrics` |

These are the `ops/` stack ports. The root `docker-compose.yml` uses 3000 for
Grafana, 9090 for Prometheus, and 3002 for the explorer UI, so do not run both.

## Verify

```bash
curl -s http://localhost:3005/metrics | grep rustyblox_indexed_height
curl -s http://localhost:9091/api/v1/targets | grep -o '"health":"[a-z]*"'   # all "up"
curl -s http://localhost:3002/api/health
```

## Troubleshooting

- Target down: the `rustyblox` target must be reachable from where Prometheus
  runs. See the table in `README.md`, Troubleshooting.
- Dashboard shows "No Data": check that the target is up, then that the panels
  use the working Prometheus data source.
- Port conflict: `lsof -i :3002`, `lsof -i :9091`, `lsof -i :3005`.
