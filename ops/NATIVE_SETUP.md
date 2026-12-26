# Native monitoring setup (macOS)

For the Docker stack see `README.md`.

```bash
brew install prometheus grafana
cd ops
export GRAFANA_ADMIN_PASSWORD=...   # required; only the first start applies it
./start-monitoring.sh
```

`stop-monitoring.sh` stops only the wrapper scripts and can leave both servers
running; check with `lsof -i :9091 -i :3002` and stop those.

Both listen on 127.0.0.1 only: Prometheus on 9091, Grafana on 3002 (the stock
9090 and 3000 are often taken). Logs: `ops/prometheus.log`, `ops/grafana.log`. Data and Grafana logs stay under `ops/prometheus/data`,
`ops/grafana/data` and `ops/grafana/logs`. `start-prometheus.sh` and
`start-grafana.sh` run one of them in the foreground.

Avoid `brew services start grafana` unless `http_addr = 127.0.0.1`, `http_port`
and `admin_password` are set in its `grafana.ini`: the defaults are all
interfaces and admin/admin.

## Configure Grafana

1. Open http://localhost:3002 and log in as `admin` with that password.
2. Add a Prometheus data source with URL `http://localhost:9091` and make it the
   default. The provisioned `Prometheus` source uses a Docker hostname and does
   not resolve here.
3. Import `ops/grafana/dashboards/rustyblox-improved.json`.
