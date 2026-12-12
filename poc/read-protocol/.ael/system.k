import ael
import ael.impl
import ael.ref

ael.Component("remote_read_transport") {
    title = "MCP transport"
    statement = "Authenticate each request, resolve its principal and grants, and decode a typed Contextist operation."
}

ael.Component("scoped_read_backend") {
    title = "Scoped Contextist backend"
    statement = "Owns work authorization, saved-revision lookup, and operational commits."
    forbids = [ael.Forbid(ref.component("remote_read_transport")) {
        reason = "The policy and revision rules apply independently of the transport."
    }]
}

ael.Invariant("remote_read_contract") {
    title = "Scoped access to saved revisions"
    statement = "A remote read uses the current work grant, returns only the selected saved revision, and cannot create or migrate the store."
    scope = [ref.component("remote_read_transport"), ref.component("scoped_read_backend")]
}

ael.Operation(ref.component("scoped_read_backend"), "read") {
    title = "Evaluate a scoped read"
    statement = "Resolve the captured request against the trusted policy and read-only store."
    preserves = [ref.invariant("remote_read_contract")]
}

ael.Invariant("private_mcp_write_contract") {
    title = "Credential-bound, revision-checked work updates"
    statement = "Private writes use the authenticated principal and its work grant. The commit requires the current head and retains an exact replay receipt. Rotation keeps the principal and revokes the original credential."
    scope = [ref.component("remote_read_transport"), ref.component("scoped_read_backend")]
}

ael.Operation(ref.component("scoped_read_backend"), "commit") {
    title = "Apply an authorized operational update"
    statement = "Pass the trusted principal and typed operation to the existing SQLite commit transaction."
    preserves = [ref.invariant("private_mcp_write_contract")]
}

impl.Bind(ref.component("remote_read_transport")) { owns = [impl.glob("src/service/**")] }
impl.Bind(ref.component("scoped_read_backend")) {
    owns = [impl.glob("src/agent.rs"), impl.glob("src/store.rs"), impl.glob("src/rdf_store.rs")]
}
impl.Bind(ref.component("scoped_read_backend").operation("read")) {
    code = [impl.symbol("agent_service_response", "src/agent.rs")]
}
impl.Bind(ref.component("scoped_read_backend").operation("commit")) {
    code = [impl.symbol("agent_service_response", "src/agent.rs")]
}
impl.Bind(ref.invariant("private_mcp_write_contract")) {
    verified_by = [
        impl.file("formal/AgentOperations.lean", "Principal integrity, rotation, and stale checkpoint rejection"),
        impl.file("formal/PrivateMcpVeil.lean", "Credential and work grant transitions"),
        impl.file("formal/Activation.lean", "Transaction and replay model"),
        impl.symbol("private_mcp_handoff_persists_authority_history_and_receipts_after_restart", "tests/service.rs"),
        impl.symbol("private_mcp_rejects_unauthorized_or_partial_writes_at_the_transport_boundary", "tests/service.rs"),
    ]
}
impl.Bind(ref.invariant("remote_read_contract")) {
    verified_by = [
        impl.file("formal/ReadProtocol.lean", "Saved-revision query semantics"),
        impl.file("formal/ReadProtocolVeil.lean", "Grant and revision transition model"),
        impl.symbol("mcp_read_contract_is_equivalent_across_sqlite_and_rdf", "tests/service.rs"),
        impl.symbol("read_protocol_neither_creates_nor_migrates_a_database", "tests/service.rs"),
    ]
}
