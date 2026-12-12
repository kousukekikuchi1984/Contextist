# Contextist MCP service

The Rust service exposes `list_work`, `read`, and `read_evidence` over Streamable HTTP at `/mcp`. It opens a provisioned SQLite database in read-only mode. The service uses an operator-managed work policy and a bearer credential loaded from a file. The credential is checked on every request and does not distinguish agents sharing it.

## Build and verify

```sh
docker build --target tests .
docker build -t contextist-mcp:local .
```

The Rust integration tests negotiate MCP over HTTP, exercise historical reads and evidence lookup, and check unauthorized requests, policy revocation, and the SQLite read-only boundary. To run locally with `curl`, use `cargo test --locked --features service --test service`.

## Run with SQLite

Set `data_dir` to a private Docker-shared directory containing an initialized Contextist database called `contextist.db`. Set the work allowlist to the work the client needs.

```sh
config_dir=$(mktemp -d)
printf '%s\n' '{"principal":"mcp-reader","work":{"delegist-live-handoff":["read"]}}' > "$config_dir/policy.json"
(umask 077; openssl rand -hex 32 > "$config_dir/token")
docker run --rm --user "$(id -u):$(id -g)" -p 127.0.0.1:8000:8000 \
  --mount "type=bind,source=$config_dir,target=/config,readonly" \
  --mount "type=bind,source=$data_dir,target=/data,readonly" \
  contextist-mcp:local --db /data/contextist.db
```

Point a Streamable HTTP client at `http://127.0.0.1:8000/mcp` and configure the `Authorization: Bearer …` header. A remote pilot requires HTTPS, allowed host names, and client authentication. OAuth and live GrokBot, dots, and Muse connections are outside the tested surface.
