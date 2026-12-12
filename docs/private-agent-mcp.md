# Private agent read/write over MCP

## Diagnosis

On the existing Docker service from `main` at `68c6a8b`, authenticated Streamable HTTP initialized with MCP `2025-11-25`. `tools/list` returned `list_work`, `read`, and `read_evidence`. A `tools/call` for `save_checkpoint` returned JSON-RPC `-32602` for an unknown tool. The request stopped at tool dispatch, before principal authorization, domain validation or a database transaction. The server already had a working authenticated read transport. The existing Rust agent CLI and store supplied the write operations.

## Provision a private instance

Run the following as the trusted operator on a Unix host, from the repository root. The instance listens on loopback. This example grants both principals the same work, with different operations.

```sh
cargo build --locked --features service
umask 077
private_dir=$(mktemp -d)
auth_db="$private_dir/auth/auth.db"
work_db="$private_dir/work.db"
service=target/debug/contextist-service

target/debug/contextist init-db "$work_db"
"$service" auth init "$private_dir/auth"
"$service" auth create-principal "$auth_db" agent-a
"$service" auth create-principal "$auth_db" agent-b
"$service" auth grant "$auth_db" agent-a continuity-trial read initialize plan update
"$service" auth grant "$auth_db" agent-b continuity-trial read update
"$service" auth issue "$auth_db" agent-a --ttl-seconds 86400 > "$private_dir/agent-a.token"
"$service" auth issue "$auth_db" agent-b --ttl-seconds 86400 > "$private_dir/agent-b.token"

"$service" --db "$work_db" --auth-db "$auth_db" --write --bind 127.0.0.1:8001
```

Connect a Streamable HTTP MCP client to `http://127.0.0.1:8001/mcp`. Set `Authorization: Bearer <credential>` in the client's trusted secret configuration. Give each execution its own principal's credential. Keep the token, the authorization database and the work database outside the agent's filesystem and conversation access. If two agents can read each other's credential configuration, the server will attribute either request to the principal associated with the token it receives.

For Docker, keep the work database and client credentials in separate directories. After the initial provisioning, stop the native server and place the closed work database in a dedicated directory before mounting it read/write. Mount the authorization directory read-only. Run administration on the host using the same private database.

```sh
mkdir "$private_dir/data"
mv "$work_db" "$private_dir/data/work.db"
docker build -t contextist-mcp:private .
docker run --rm --user "$(id -u):$(id -g)" -p 127.0.0.1:8001:8000 \
  --mount "type=bind,source=$private_dir/data,target=/data" \
  --mount "type=bind,source=$private_dir/auth,target=/auth,readonly" \
  contextist-mcp:private --db /data/work.db --auth-db /auth/auth.db --write
```

For a remote client, use an existing private route and HTTPS terminating at a trusted proxy or transport endpoint. Restrict forwarded host names with `--allow-host` and keep the underlying listener private. The service validates `Host` and rejects requests carrying `Origin`. The presented credential grants the same access from any client able to reach the endpoint and supply it. This deployment depends on host, proxy and client operators keeping each principal's secret isolated.

## Credentials and authorization

- A principal is the stable operational identity. A credential is a random 256-bit secret bound to one principal. The server stores a SHA-256 verifier and metadata in the separate authorization database. The MCP session and client or model-provider names confer no permissions.
- `auth init` creates a new owner-only directory and database on Unix. Local filesystem access is the administrative bootstrap. `auth permissions` lists one principal's grants. `auth tokens` lists token IDs and times. `auth revoke DB ID` disables one token. `auth rotate DB ID` revokes it and issues a replacement in one transaction. An optional positive `--ttl-seconds` sets expiration. A rotation without that flag retains the old expiration. Only issuance and rotation write the raw token to stdout. Redirect them to protected secret storage.
- The transport verifies the bearer before dispatch, removes the authorization header, and passes a host-resolved principal and its grants. Each request uses a fresh authorization lookup. A revocation or grant change takes effect for subsequent admissions. An already-admitted request can finish. The work transaction derives its actor from the principal and the caller supplies no actor, credentials or policy options in tool arguments.
- Every operation is scoped to an explicit work grant. `read` is required for all work operations. `initialize` adds work creation, `plan` adds objectives and constraints, and `update` adds evidence, observations, questions and checkpoints. Administrators can replace or remove a work grant without rewriting work history.
- SQLite read/write is opt-in through `--write` with explicit `--db` and `--auth-db`. The operator provisions and migrates the work database. Normal tool dispatch uses the existing Rust validation and transaction. RDF/Oxigraph and the legacy single-token configuration remain available for read-only clients.

The private MCP tools do not expose decision approval, supersession, credential management, proposal creation, ontology activation or generic commits. A trusted operator can record a decision through the existing core path, and both agents can read the saved active decision. A future decision-writing tool needs an explicit approval grant and provenance rules.

## Agent workflow

1. Discover tools and call `list_work`. Call `read` on the authorized work to obtain the head and the complete `mandatory` bundle. Set `supplemental_limit` to bound supplemental rows. Omitted rows are counted in the response. Historical reads specify `revision` and are useful for comparison, while new writes use the current head.
2. For a new, preauthorized work ID, call `create_work` with `work`, `title`, and a new `command_id`. Add objectives and constraints with `register_objective` and `register_constraint`. Each call advances the head separately. Use the returned `head` for the next write.
3. Register a stable evidence reference with `register_evidence` and record a fact with `record_observation`. Link the observation to its already-registered evidence ID when applicable. A proposal recommends an action. A confirmed decision records an authorized choice. Keep those meanings separate.
4. Use `register_question` and `resolve_question` for blockers. Use `save_checkpoint` to record the next concrete action before yielding the task. Put the IDs the successor needs in the next-step text. Active decisions' evidence references are also returned in mandatory context. Use `read_evidence` to resolve an ID at the selected revision.
5. Give the replacement agent the work ID and its own credential, then have it read the current context and act from the checkpoint. After writing an observation and advancing the checkpoint, the replacement should hand off the new revision.

Use a unique `command_id` per work and intended mutation. Every write after creation supplies `expected: {revision, generation}`. A tool result contains `id`, `head`, and `status` of `committed` or `replayed`. If a response was lost, retry the same tool and arguments with the same credential principal and command ID. On `stale`, read the current head and reconsider before constructing a new command. Never automatically change the expected head of a failed mutation. `command_conflict` means the ID was already used for another request.

An invalid credential returns HTTP 401. A malformed tool request returns JSON-RPC `-32602`, while authorization and domain errors are MCP tool errors with a machine-readable `structuredContent.error.code`. Validation may return `invalid_change` or `not_found`. `busy` is retryable with the same command. An unexpected storage failure returns `internal`. Inspect current context after a failure before deciding how to proceed.

## Codex client configuration

Set the bearer token in the trusted Codex process environment. The configuration contains the variable name. The runner must keep the token and token file outside any shell or filesystem tools available to the agent.

```toml
[mcp_servers.contextist_private]
url = "http://127.0.0.1:8001/mcp"
bearer_token_env_var = "CONTEXTIST_MCP_TOKEN"
```

For a temporary App Server configuration, use per-process overrides. No config file edit is required. After the App Server handshake, open an ephemeral thread, discover tools with `mcpServerStatus/list` and invoke them with `mcpServer/tool/call`. See the [Codex MCP configuration](https://learn.chatgpt.com/docs/extend/mcp?surface=cli#streamable-http-servers) and [App Server API](https://learn.chatgpt.com/docs/app-server).

```sh
codex -c 'mcp_servers={contextist_private={url="http://127.0.0.1:8001/mcp",bearer_token_env_var="CONTEXTIST_MCP_TOKEN"}}' \
  app-server --listen stdio://
```

## Reproduce the evidence

```sh
cargo test --locked --features service --test service
docker build --target tests .
```

The [HTTP acceptance tests](../tests/service.rs) provision separate credentials and an isolated work database. A creates the work, saves planning context and evidence, records its observation, and leaves a checkpoint. A trusted fixture records the active decision. The test shuts down the server, drops A's client, and starts a fresh server. B uses only the saved state to select the next action, resolves the question and advances the checkpoint. It checks A's stale write, exact replay, conflicting command reuse, credential revocation, B's credential rotation and further progress, exact historical reads, and unchanged PROV-O output and work bytes across credential administration.

The negative cases exercise the real HTTP boundary with missing, invalid, expired and revoked credentials, principal impersonation, read-only and other-work denials, privileged tool attempts, invalid input and evidence, and stale generations. A SQLite trigger rejects receipt insertion and the test verifies the head and the attempted revision were rolled back. Generated tokens are checked for absence from persisted state, response bodies and captured server logs. The transport rejects copied private-token values in POST bodies before passing them to MCP.

[Lean and Veil](../formal/README.md#private-mcp-write-protocol) check the abstract authority and commit rules. The [AEL invariant](../poc/read-protocol/.ael/system.k) links the implementation boundary, Lean and Veil files, and HTTP tests. AEL checks references. The Rust implementation tests exercise the credential verifier and SQLite transactions. The formal checks abstract over cryptography, transport, clock accuracy and database execution.

### Verification on 2026-12-13 JST

- Rust 1.90.0 passed all 28 tests. The Docker test stage ran and passed the four HTTP integration tests. The Docker runtime image committed a checkpoint at revision 2 over loopback and returned HTTP 401 after host-side revocation, with the authorization directory mounted read-only. RDFLib reruns passed for PROV-O, decision rationale and billing outcomes.
- Lean 4.35.0 checked the agent-operations proofs. The pinned Veil checker explored 541 read-contract states, 648 private write states, and 117,557 activation states without violations. All ten deliberate mutations across the three models produced the expected violations.
- AEL 0.1.0 resolved all nine verification references across the read and private write contracts. The disposable slice reported the expected missing-lock warning.
- Two independent Codex App Server 0.153.3 processes discovered the tools and used MCP to read and write an isolated fixture. A saved revision 6, the server restarted, and B resumed using the saved checkpoint and advanced to revision 8. An independent database read checked both actors. The harness drove the Codex client API without invoking a model turn.
- The earlier Dot `initialize` was confirmed by the user against the read-only server. GrokBot and Dot write access and end-to-end autonomous agent execution remain unverified in their actual environments. A live trial requires separate credentials kept outside each agent's shell and conversation access. Record tool discovery separately from tool execution. [Dot connectivity issue](https://github.com/kousukekikuchi1984/Contextist/issues/16)
