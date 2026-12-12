# Contextist MCP service

The Rust service exposes `list_work`, `read`, and `read_evidence` over Streamable HTTP at `/mcp`. It uses the same operator-managed work policy with both read backends. The Docker image defaults to embedded Oxigraph with `--rdf /data/contextist.nq`. Use `--db` to read an existing SQLite database. The [read protocol](read-protocol.md) defines the shared behavior.

The service uses a bearer credential from a file. A credential represents the principal and allowlist in the configured policy. The examples publish a loopback port. A remote pilot requires HTTPS, trusted host names, and a client authentication plan. OAuth and live GrokBot, dots, and Muse connections are outside the tested surface.

## Build and verify

```sh
docker build --target tests .
docker build -t contextist-mcp:local .
```

The Rust integration tests negotiate MCP over HTTP, switch between SQLite and RDF, and compare result data, including saved snapshots and evidence. They exercise policy revocation and check the SQLite read-only boundary. To run locally with `curl`, use `cargo test --locked --features service --test service`.

## Run with RDF

Set `data_dir` to a private, Docker-shared directory containing a closed Contextist SQLite database or a consistent SQLite backup named `contextist.db`. Export a bundle under a stable dataset ID. Reuse this ID when exporting PROV-O or rationale for the same data.

```sh
docker run --rm --user "$(id -u):$(id -g)" \
  --mount "type=bind,source=$data_dir,target=/data,readonly" \
  --entrypoint /usr/local/bin/contextist contextist-mcp:local \
  export-rdf /data/contextist.db my-contextist > "$data_dir/contextist.nq"
```

The bundle contains every work in the exported database. Keep it under operator control. Give the MCP client only the required work grants. Adjust `delegist-live-handoff` below to an existing work in the dataset.

```sh
config_dir=$(mktemp -d)
printf '%s\n' '{"principal":"mcp-reader","work":{"delegist-live-handoff":["read"]}}' > "$config_dir/policy.json"
(umask 077; openssl rand -hex 32 > "$config_dir/token")
docker run --rm --user "$(id -u):$(id -g)" -p 127.0.0.1:8000:8000 \
  --mount "type=bind,source=$config_dir,target=/config,readonly" \
  --mount "type=bind,source=$data_dir,target=/data,readonly" \
  contextist-mcp:local --rdf /data/contextist.nq
```

Point a Streamable HTTP client at `http://127.0.0.1:8000/mcp` with the `Authorization: Bearer …` header. Oxigraph indexes the dataset in memory on startup. The N-Quads file is the persistent input. Publish a complete new bundle and restart to load a newer snapshot. For SQLite instead, change the last line to `contextist-mcp:local --db /data/contextist.db`. The SQLite database must already be initialized. If Docker Desktop cannot mount a temporary directory, use a Docker-shared directory.

## Storage boundary

`ReadStore` exposes work-scoped head or explicit revision reads. MCP handlers share the admission, evidence lookup, and handoff projection above this boundary. A new local or remote graph backend implements the same contract and can reuse the same HTTP conformance checks. The bundled RDF backend reads a Contextist dataset profile, with one named graph per saved revision and explicit triples for entities, attributes, and links. Its revision and evidence IRIs are the same ones used by the provenance export. The profile is documented in [the read contract](read-protocol.md).

SQLite still owns the existing write and revision transactions. The RDF mode serves exported snapshots. A graph-backed writer or a remote SPARQL adapter requires its own implementation and verification of authorization, immutable history, atomic head changes, and replay.
