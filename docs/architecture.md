# Contextist architecture

## Work is the unit of continuity

Contextist is the authority for operational records attached to a stable work identifier. A scope is a tenant, project, or comparable access boundary that can contain multiple works. The proposed authoritative address is `(scope_id, work_id)`. Every work-owned record and link carries this boundary, either directly or through a validated owner. Agents and people appear as actors with attributable actions. The current assignee or session can change without moving any operational records.

The Outer Loop Agent uses Contextist to prepare decisions, recover a checkpoint, or evaluate results. Other components can report verified execution outcomes and artifact references through the same contract. Contextist need not know which provider hosted an agent or which system carried out a task. Conversation excerpts can be cited as evidence when warranted. The committed operational records are the source of truth.

## Proposed core operations

- `ReadRevision(work, revision)` returns a coherent snapshot and its exact ontology binding. `ReadHead(work)` resolves a head before rendering a snapshot.
- `ReadForOperation(work, revision, operation)` reads one revision and runs the named retrieval contract stored with its release. For handoff, the bundle includes the work address, revision, release, latest checkpoint, applicable objectives and constraints, active decisions, linked evidence, and unresolved questions.
- `Commit(work, expected_revision, expected_activation, command_id, changes)` validates authority, schema, scope, and domain invariants. One storage transaction persists a new revision, its binding and provenance, and the head advance. A stale request receives the actual revision and activation token so its caller can reread and re-evaluate. Bind a command ID to its principal and request digest so retries can return the original result or report key reuse for a different payload.

An initial durable implementation could use one transactional store. The relevant contract is snapshot reads and atomic conditional writes, including the activation change described in the [evolution design](ontology-evolution.md). Retain immutable revisions first. Index normalized facts for queries if measured read costs justify it. Keep artifact bytes in their existing stores and record stable locators, digests where practical, and ownership information in evidence. A query adapter treats inaccessible mandatory evidence as an explicit unavailable item or a blocker, depending on the operation.

## Operational vocabulary

The PoC models a work item, its objectives and constraints, and the records involved in continuity. A **Proposal** is an actor's recommendation. A **Decision** records confirmation, links to the objective it supports and the actor who authorized it, and can cite a proposal, governing constraints, and supporting evidence. An **Observation** is a recorded claim about what happened. **Evidence** points to the supporting material. An **OpenQuestion** remains visible until explicitly resolved. A **Checkpoint** names the work, the revision observed, and the next step. It supplies a recovery point within the latest snapshot, which may contain newer facts than the checkpoint.

A new decision supersedes an earlier decision with a same-work link. Preserve the earlier decision and its provenance. For the PoC an active decision has no incoming supersession edge. Acyclicity and the presence of objective and authorizer links are checked before loading. Production policy still has to settle how to withdraw a decision, how to resolve competing successors, and when a scope-level constraint applies to a work.

The [local agent interface](agent-operations.md) provides typed updates and revision-bound context with supplemental limits. A protected host policy identifies the caller and controls its allowed work and operations. The [Delegist handoff scenario](../poc/delegist-dogfood/README.md) exercises replacement-agent recovery in a separate database.

The [private MCP integration](private-agent-mcp.md) resolves each HTTP request to a principal and work grants using a separate operator-managed credential store. Client and model-provider identities have no role in this decision. Typed mutations reuse the local agent authority checks and SQLite commit transactions. A replacement credential preserves the principal in future receipts and leaves historical provenance in the work store intact. RDF is an exported snapshot for reads. Credential administration and ontology activation stay in the trusted operator boundary.

## Mandatory context retrieval

Each operation needs an explicit inclusion rule. Handoff in the PoC includes all constraints linked to the work, even if absent from individual decision links. This is why the accounting freeze appears when the next step is reviewing a catalog preview. Evidence linked to active decisions is mandatory. Pending proposals, observations, and domain risk records are supplemental in this experiment. A domain can propose making a supplemental class mandatory for a specific operation by changing a versioned retrieval contract.

The retrieval guarantee is conditional on complete facts and a correct applicability rule. Scope-wide inheritance, exceptions, time-effective rules, and partial or inaccessible sources need explicit policy before a durable implementation can claim their coverage. Similarity can rank supplemental items once mandatory selection has completed.

A budgeted reader should enumerate mandatory records and measure their projected size before selecting supplemental records. Use a versioned projection that preserves IDs, actionable conditions, provenance, and other operation-required fields. If mandatory material still exceeds the budget, emit a typed budget error with the required size and continuation references tied to the same revision. A caller can increase capacity or consume all pages before acting. Report any supplemental truncation separately.

## Reuse and exchange

Reuse standardized vocabulary at a defined boundary. The first profile projects provenance with PROV-O. A decision-making activity uses evidence, is associated with the operating agent, and generates a decision record. A separately authorized actor can approve that record. These claims have different meanings and map to separate fields. IBIS issues, positions and arguments, and Kuaba's richer design rationale model are candidates for a rationale profile once there are examples of alternatives and rejections.

Authoritative work revisions and decision policies stay in the version-bound native store. A read-only RDF projection carries the source work, revision, release, and mapping version. Optional SHACL validation applies to the exchange graph. If a use case needs OWL inference, publish the entailment regime and pin the ontology closure for that projection. Any imported assertions require explicit reconciliation before becoming operational facts. [Reuse assessment and mapping matrix](research/ontology-reuse.md)

## PoC boundary

The fixture contains two work IDs in one local dataset. The loader checks typed endpoints and work ownership. Retrieval binds named Datalog rules to a specific work key. This exercises logical scoping and deterministic inclusion on a snapshot in one process. Authentication, a scope ACL, concurrent writes, durable checkpoints, remote artifact lookup, and token accounting are design work. The operation uses no conversation, model API, vector store, or external runtime.
