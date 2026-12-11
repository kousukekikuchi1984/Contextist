# Ontology activation protocol

This is the first Lean + Veil specification for the proposed milestone. It covers the transaction and replay contract exercised in [PR #2](https://github.com/kousukekikuchi1984/Contextist/pull/2) and adds the publication, staging, approval, and revocation rules proposed for the Rust store.

## Model

[Activation.lean](Activation.lean) models two works, two principals, and two command IDs per work in the default check. Each work starts at revision 0, representing the imported V1 snapshot, and can advance two more revisions. The version flag represents the pinned release digest and its activation generation for the V1-to-V2 transition. The V2 release has one fixed digest in this model. Grants and revocations come from a trusted governance input and are scoped to one work and principal. The model treats one mandatory constraint as a marker copied from parent to child during an ordinary write or migration.

- An ordinary commit requires the expected head and generation to match, and records the new head, binding, and receipt together.
- Activation requires a published release, approval at commit time, and a staged migration based on the current head. It advances the head and generation together.
- An exact replay selects an existing receipt and leaves durable state unchanged. A replay must match the principal, prior head, change kind, and an abstract payload fingerprint. Rejection is represented by a disabled transition.
- The safety clauses check head/release agreement, retained access to the initial revision, receipt references, at most one commit per source revision, approval present at activation, and preservation of the mandatory marker.

The model treats the store commit as one atomic transition. It is separate from the SQLite implementation and assumes that release digests identify content. It abstracts over the authentication of governance principals, conflicting artifact publication, multiple target releases, SQL crash recovery, evidence validity, and the completeness of real applicability rules.

## Reproduce

Use Lean `leanprover/lean4:v4.35.0` via Elan with the pinned Veil checkout. From the Contextist repository root:

```sh
contextist_model="$PWD/formal"
git clone https://github.com/verse-lab/veil.git /tmp/contextist-veil
git -C /tmp/contextist-veil checkout --detach b1128cc5e0df337443b268e3c78dd2aaabf2706e
(
  cd /tmp/contextist-veil
  lake build Veil
  lake env lean --root="$contextist_model" "$contextist_model/Activation.lean"
)
```

The file configures Veil's interpreted model checker for six transitions from the initial state. A passing run establishes the six properties only within that finite search. The Lean + Veil run has not been completed in this workspace. An independent finite transcription explored 27,739 states and found the trace `publish → grant → stage → revoke → activate` when the activation-time approval guard was removed. This exercises the intended guard, while compilation, Veil checking, unbounded induction, and Rust trace conformance remain distinct obligations. [Veil model checking guide](https://github.com/verse-lab/veil/blob/b1128cc5e0df337443b268e3c78dd2aaabf2706e/docs/ModelChecker-Guide.md)

## Proposed implementation milestone

Add a release registry and an authorized activation transaction to the existing Rust store. Store immutable artifact bytes under their digests, bind approvals to the target work and release, and check approval and the source head in the same transaction that writes the migrated head and receipt. Continue using the release and query contract bound to each historical revision.

The acceptance tests should cover an unpublished release, a reused release ID with different bytes, a wrong work or principal, revocation between staging and activation, two candidates racing from the same head, an ordinary write invalidating a staged migration, and a failed write leaving the old head and receipt state intact. Replay successful and rejected model traces against Rust. An exact replay after revocation can return the historical receipt subject to current read authorization, and cannot reactivate the release. Introduce a second domain once this boundary is stable enough to exercise it.
