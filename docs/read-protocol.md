# Contextist remote read contract

MCP exposes the three Contextist protocol 1 queries `list_work`, `read`, and `read_evidence`. The SQLite and RDF backends share the work policy, stored revision semantics, and handoff projection. This contract covers the read surface. The [private SQLite configuration](private-agent-mcp.md) can expose additional write tools.

## Request admission and revision selection

- Each HTTP request must use an allowed Host and a valid bearer credential. The service rejects requests with an Origin header. An MCP initialization, protocol version, or session header supplies no authority. The operator binds the credential to grants in the private authorization database or a legacy policy file. Each query uses current grants at admission. A request cannot supply a principal, policy path, or database path.
- `list_work` returns only initialized work with a read grant. For `read` and `read_evidence`, work authorization is evaluated before store lookup. A denied work produces `forbidden` without revealing whether it exists.
- An omitted revision selects the head for that query. An explicit revision selects that exact saved revision and its generation and release. A missing revision returns `not_found`. Evidence IDs are resolved within the requested work and snapshot. A reference found only at another revision or in another work cannot satisfy a lookup.
- Read queries open SQLite with read-only flags, including when the server also offers SQLite writes. Oxigraph loads a fixed RDF input at startup. Provisioning and migration use the operator CLI.
- Equivalent snapshots produce the same MCP response through both backends. The RDF bundle captures the exported heads. The SQLite head may advance after export. Use explicit revisions for reproducible comparisons.

## Wire representation

The HTTP integration test negotiates MCP Streamable HTTP `2025-11-25` through the pinned Rust SDK. MCP returns Contextist results as structured content. A Contextist denial or missing revision is a tool error whose `structuredContent.error.code` carries the domain code. Malformed MCP requests can fail at the JSON-RPC layer. An unauthenticated HTTP request returns 401 before the SDK receives it.

## RDF dataset profile

The default graph includes the dataset identifier on `urn:contextist:rdf-store:v1`, each work's head edge, and metadata for each saved revision. A revision's IRI names its RDF graph and matches the PROV-O export for the same dataset, work, and revision. Each named graph has typed entities with native IDs, explicit attribute predicates, and edges between entities. An evidence entity uses the same IRI as the PROV-O and rationale exports, with its attributes scoped to the containing revision graph.

This profile defines the storage encoding. Ontology release IDs and digests remain pinned in each revision. Reads apply the existing Contextist snapshot validation and projection rules. Loading an RDF dataset does not enable OWL inference or interpret arbitrary RDF vocabularies as Contextist data.

## Verification

- [Lean query semantics](../formal/ReadProtocol.lean) proves the authorization and historical-lookup properties for the abstract store, including evidence lookup in the selected snapshot.
- [Veil transitions](../formal/ReadProtocolVeil.lean) model grant, revoke, an operator advancing the head, and scoped reads across two works and two revisions. The checker explores sequences up to depth four. The runner removes both authorization guards and substitutes the latest revision for an explicit selector in separate runs. Each mutation must produce its named counterexample.
- [Rust HTTP tests](../tests/service.rs) exercise the real SDK and router, backend equivalence, policy changes between calls, absence and historical lookup of evidence, cross-work denials, and the no-create/no-migrate boundary. Reproduce using [the Docker test stage](mcp.md#build-and-verify).
- [AEL binding](../poc/read-protocol/.ael/system.k) records the engineering intent and links the Rust boundary, Lean/Veil sources, and test symbols. It is an opt-in development check. AEL resolves bindings; Lean, Veil, and Cargo execute their checks independently.

Lean and Veil assume a decoded request, an operator-owned policy, and abstract saved revisions. The checked models do not constitute a refinement proof of Rust, SQLite, RDF decoding, JSON-RPC, or an MCP client. The HTTP tests supply implementation evidence for the scenarios they execute. Review changes to admission, revision selection, or the wire contract with the corresponding model and test changes.

### Inspect the AEL bindings

Use AEL 0.1.0 in a disposable SHA-1 Git repository. This leaves the original checkout and its Git settings untouched and works with builds of AEL that do not support SHA-256 repositories. The slice contains the read and private write contracts.

```sh
slice=$(mktemp -d)
mkdir -p "$slice/src/service" "$slice/formal" "$slice/tests"
cp -R poc/read-protocol/.ael "$slice/.ael"
cp src/agent.rs src/store.rs src/rdf_store.rs "$slice/src/"
cp src/service/*.rs "$slice/src/service/"
cp formal/ReadProtocol*.lean formal/AgentOperations.lean formal/Activation.lean formal/PrivateMcpVeil.lean "$slice/formal/"
cp tests/service.rs "$slice/tests/"
git -C "$slice" init -q --object-format=sha1
git -C "$slice" add .
(cd "$slice" && ael check --no-daemon --json &&
  ael inspect --no-daemon --json invariant.remote_read_contract &&
  ael inspect --no-daemon --json invariant.private_mcp_write_contract)
```

The slice has no specification lock, so the `drift/needs-lock` warning is expected. AEL does not resolve Lean theorem identifiers. Run the Lean compiler on the linked source and use the theorem names in that file when reviewing the contract.
