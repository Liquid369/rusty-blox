# Previous explorer UI

Vue 3 + Vite app, replaced by `../frontend` as the UI the backend serves. New work
goes there. This one is kept as a fallback and is still what the Docker
`frontend` image ships.

```bash
npm ci
npm run dev     # http://localhost:3001, proxies to the backend on 127.0.0.1:3005
npm run build   # dist/
```

To serve it from the backend, set `[paths] frontend_dist = "frontend-legacy/dist"`.
`nginx.conf` is the config of the Docker image. `index.html.legacy` is the older
single-file explorer (no build; loads Vue and Axios from a CDN), kept for reference and
not served.
