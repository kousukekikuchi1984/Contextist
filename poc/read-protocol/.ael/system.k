import ael
import ael.impl
import ael.ref

ael.Component("remote_read_transport") {
    title = "MCP transport"
    statement = "Authenticate a request and decode it into one Contextist read query."
}

ael.Component("scoped_read_backend") {
    title = "Scoped Contextist read backend"
    statement = "Owns work authorization and saved-revision lookup."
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

impl.Bind(ref.component("remote_read_transport")) { owns = [impl.glob("src/service/**")] }
impl.Bind(ref.component("scoped_read_backend")) {
    owns = [impl.glob("src/agent.rs"), impl.glob("src/store.rs"), impl.glob("src/rdf_store.rs")]
}
impl.Bind(ref.component("scoped_read_backend").operation("read")) {
    code = [impl.symbol("agent_read_response", "src/agent.rs")]
}
impl.Bind(ref.invariant("remote_read_contract")) {
    verified_by = [
        impl.file("formal/ReadProtocol.lean", "Saved-revision query semantics"),
        impl.file("formal/ReadProtocolVeil.lean", "Grant and revision transition model"),
        impl.symbol("mcp_read_contract_is_equivalent_across_sqlite_and_rdf", "tests/service.rs"),
        impl.symbol("read_protocol_neither_creates_nor_migrates_a_database", "tests/service.rs"),
    ]
}
