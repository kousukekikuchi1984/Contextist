import ael
import ael.impl
import ael.ref

ael.Component("commit_store") {
    title = "Context revision writer"
    statement = "Owns the durable revision check and commit transaction."
    forbids = [ael.Forbid(ref.component("handoff_projection")) {
        reason = "The write transaction must remain independent of handoff rendering."
    }]
}

ael.Component("handoff_projection") {
    title = "Handoff projection"
    statement = "Reads a saved context snapshot and selects facts for handoff."
}

ael.Invariant("no_lost_update") {
    title = "No Lost Update"
    statement = "A writer using an older work revision must be rejected so that it cannot overwrite a successful concurrent update."
    scope = [ref.component("commit_store")]
}

ael.Operation(ref.component("commit_store"), "commit") {
    title = "Commit a context update"
    statement = "Compares the caller's revision with the current head within the write transaction."
    preserves = [ref.invariant("no_lost_update")]
}

impl.Bind(ref.component("commit_store")) { owns = [impl.glob("src/store.rs")] }
impl.Bind(ref.component("handoff_projection")) { owns = [impl.glob("src/query.rs")] }
impl.Bind(ref.component("commit_store").operation("commit")) {
    code = [impl.symbol("Store::commit_as", "src/store.rs")]
}
impl.Bind(ref.invariant("no_lost_update")) {
    verified_by = [
        impl.file("poc/ael-lean/NoLostUpdate.lean", "Atomic revision model"),
        impl.symbol("competing_writers_cannot_both_commit_the_same_head", "tests/durable.rs"),
    ]
}
