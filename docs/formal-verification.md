# Formal verification requirements

## Model the commit protocol first

The [activation model](../formal/README.md) starts with the commit and replay contract from PR #2 and adds publication and approval checks for the authorized activation milestone.

Use Lean for the state and invariant definitions and Veil for transitions and interleavings. Start with one abstract transactional store and two works, two competing sessions, and two published releases. Model revisions as immutable records with a work, parent, release binding, and facts. Represent work heads and activation generations separately. Other state includes release definitions, grants, authorizations of candidate digests, and committed request IDs. Model digest equality as content identity under a collision-resistance assumption.

The initial transitions are `Commit`, `ReadForOperation`, `AuthorizeRelease`, `PublishRelease`, `StageMigration`, and `Activate`. Add a read of an explicit historical revision. Model unsuccessful operations as leaving durable state unchanged. Include retries, revocation after validation, races between commits and activations, two overlapping proposals, and a crash before or after the atomic store transition.

## Safety obligations

- **No lost update and atomic context commit.** A successful write consumes the expected head and activation generation at its linearization point. At most one writer advances a given pair. Its facts, provenance, command receipt, and head become visible together. Retries of the same authenticated request do not introduce a second commit.
- **Decision and authority preservation.** Historical decisions and their authority evidence remain immutable. A new decision, supersession, or activation requires the authorizing role at the commit point. Authority and revocation are assumptions about the trusted authorization inputs.
- **Constraint preservation and scope isolation.** Every accepted commit and migration preserves applicable constraints or records an explicitly authorized policy transition. Reads and writes are closed under the authorized scope and work boundaries, including traversed references.
- **Snapshot consistency and mandatory inclusion.** Every returned record and rule comes from the same bound read. If a successful operation response is labeled complete, it contains the mandatory projection of every record applicable under its formal policy. A capacity or access error may prevent a complete response.
- **Release immutability and version binding.** Each published release ID denotes one immutable artifact digest. Every admitted revision binds a published release. A read of a prior revision resolves the evaluator and retrieval contract attached to that release.
- **Evolution authority and core preservation.** Only a principal with the required role can authorize a specific digest and target. Activation checks current authorization, expected state, and the required preservation obligations for the core contracts used by the work.
- **Migration integrity and atomic activation.** An activated target head descends from the checked source head, references the approved target release, and satisfies the specified preservation mapping for core facts. No reachable committed state pairs a migrated head with an old activation or an old head with a new activation.
- **Historical interpretability.** Once committed, a revision's binding and retained facts remain retrievable throughout the promised retention period. Repeat queries with fixed facts, release, evaluator, and evaluation parameters have equivalent results under the contract's defined ordering semantics.

## Model assumptions and validation

Use a small explicit fact and scope vocabulary to find counterexamples first. Then prove the concurrent head and activation invariants symbolically, beginning with competing commits, revocation, and a commit racing activation. Model the retrieval relation as a deterministic function over a finite snapshot and prove completeness relative to a specification of applicability. Test concrete projections and query evaluation separately. If eventually needed, state liveness under bounded contention and storage availability assumptions. A client repeatedly losing compare-and-swap races has no unconditional progress guarantee.

Formal proofs can establish properties of modeled types, transitions, permissions, and an explicit applicability rule. They cannot establish that a constraint was recorded, a human decision was justified, an evidence artifact is truthful, or an ontology change preserves the meaning its users intend. The atomicity assumption must be checked against the selected store. Build conformance tests from model traces, inject crashes around commits, and test retries and concurrent writes in the Rust prototype before claiming any implementation guarantee. [Veil](https://veil.dev/)

The [AEL and Lean experiment](research/ael-lean.md) measures traceability and drift detection for one part of the commit protocol.
