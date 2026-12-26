# rusty-blox Monitoring Setup

## Setup Options

You have two options for running the monitoring stack:

### Option A: Docker (see README.md, recommended)
### Option B: Native binaries (below)

---

## Option B: Native Setup (macOS)

### Prerequisites

Install via Homebrew:
```bash
brew install prometheus grafana
```

### 1. Configure Prometheus

Prometheus config is already at `ops/prometheus/prometheus.yml`

### 2. Start Prometheus

```bash
# Start on port 9091 (9090, the Prometheus default, is often taken;
# rustyblox metrics are on the API port, 3005)
prometheus \
  --config.file=/Users/liquid/Projects/rusty-blox/ops/prometheus/prometheus.yml \
  --storage.tsdb.path=/Users/liquid/Projects/rusty-blox/ops/prometheus/data \
  --storage.tsdb.retention.time=30d \
  --web.listen-address=127.0.0.1:9091 \
  --web.enable-lifecycle &

# Or run in background with brew services:
# First, create a custom plist file
```

### 3. Start Grafana

```bash
# Start on port 3002 (3000, the Grafana default, is often taken)
export GRAFANA_ADMIN_PASSWORD=...   # only the first start applies it
GF_SECURITY_ADMIN_PASSWORD="$GRAFANA_ADMIN_PASSWORD" \
GF_SERVER_HTTP_ADDR=127.0.0.1 \
grafana-server \
  --config=/usr/local/etc/grafana/grafana.ini \
  --homepath=/usr/local/share/grafana \
  --packaging=brew \
  cfg:default.paths.logs=/Users/liquid/Projects/rusty-blox/ops/grafana/logs \
  cfg:default.paths.data=/Users/liquid/Projects/rusty-blox/ops/grafana/data \
  cfg:default.paths.plugins=/usr/local/var/lib/grafana/plugins \
  cfg:default.server.http_port=3002 &

# Or with brew services on different port:
# brew services start grafana
# First set http_port, http_addr = 127.0.0.1 and admin_password in
# /usr/local/etc/grafana/grafana.ini: the defaults are all interfaces, admin/admin
```

### 4. Configure Grafana

1. Open http://localhost:3002
2. Login: admin / the `GRAFANA_ADMIN_PASSWORD` set at first start
3. Add Prometheus data source:
   - URL: http://localhost:9091
   - Access: Server (default)
4. Import dashboard from `ops/grafana/dashboards/rustyblox-improved.json`

---

## Quick Start Scripts

`ops/start-prometheus.sh`, `ops/start-grafana.sh`, `ops/start-monitoring.sh`
(both), `ops/stop-monitoring.sh` wrap the commands above.
