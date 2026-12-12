# Ontology activation protocol

The Lean + Veil specification covers the transaction and replay contract exercised in [PR #2](https://github.com/kousukekikuchi1984/Contextist/pull/2) and the Rust store’s publication, staging, approval, and revocation rules.

## Model

[Activation.lean](Activation.lean) models two works, two principals, and two command IDs per work in the default check. Each work starts at revision 0, representing the imported V1 snapshot, and can advance two more revisions. The version flag represents the pinned release digest and its activation generation for the V1-to-V2 transition. The V2 release has one fixed digest in this model. Grants and revocations come from a trusted governance input and are scoped to one work and principal. The finite model allows two grant epochs per principal and work. A preparation made under a revoked approval cannot be used under a later grant. The model treats one mandatory constraint as a marker copied from parent to child during an ordinary write or migration.

- An ordinary commit requires the expected head and generation to match, and records the new head, binding, and receipt together.
- Activation requires a published release, approval at commit time, and a staged migration based on the current head. It advances the head and generation together.
- An exact replay selects an existing receipt and leaves durable state unchanged. A replay must match the principal, prior head, change kind, and an abstract payload fingerprint. Rejection is represented by a disabled transition.
- The safety clauses check head/release agreement, retained access to the initial revision, receipt references, at most one commit per source revision, approval and the correct grant epoch at activation, and preservation of the mandatory marker.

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
)
sh "$contextist_model/verify.sh" /tmp/contextist-veil
```

Veil's interpreted checker explores up to six transitions from the initial state. The script first requires a successful check of the model's seven safety properties. It then removes each of two activation guards in a temporary copy and requires Veil to find a counterexample to the corresponding property. Removing live approval permits activation after revocation. Removing the grant-epoch match permits activation under a fresh grant with an earlier preparation. The temporary variants exercise that the checked behavior is reachable and that each guard matters. These are bounded checks. The pinned SMT preprocessing path encountered a tactic error on symbolic traces involving `Fin` fields, so the verification uses Veil’s concrete model checker for all three runs. [Veil model checking guide](https://github.com/verse-lab/veil/blob/b1128cc5e0df337443b268e3c78dd2aaabf2706e/docs/ModelChecker-Guide.md)

## Rust correspondence

Rust integration tests exercise the same successful activation and revocation sequences, as well as rejected digest substitutions, different work and principal, stale preparations, competing activations, and a failed receipt insert. The regrant test checks that a new approval requires a fresh preparation. The Rust store preserves command receipts after revocation for exact retries by the same principal. [Rust reproduction and trust boundary](../docs/durable-rust.md)

## Agent operations

[AgentOperations.lean](AgentOperations.lean) checks admission for an empty work, rejects an ungranted initialization or checkpoint, rejects stale revision and generation tokens, and proves that a saved checkpoint preserves the abstract mandatory records and activation generation. Its transport model derives the actor from the credential verifier's principal and requires an effective grant for the given work and operation. It rejects revoked credentials and privileged operations, proves that rotation preserves the admitted principal, and composes admission with stale checkpoint rejection. The Veil activation model supplies the transaction and replay abstraction. These models assume correct credential resolution, loaded grants, and atomic storage. Rust HTTP tests independently exercise actual auth, SQLite rollback, replay, and provenance.

```sh
elan run leanprover/lean4:v4.35.0 lean -DwarningAsError=true formal/AgentOperations.lean
```

## Remote read protocol

[ReadProtocol.lean](ReadProtocol.lean) checks authentication, scoped listing, and exact saved-revision semantics. [ReadProtocolVeil.lean](ReadProtocolVeil.lean) checks authorization and revision selection under policy and head changes. With the same built Veil checkout used above:

```sh
sh formal/verify-read-protocol.sh /tmp/contextist-veil
cargo test --locked --features service --test service
```

The [read protocol contract](../docs/read-protocol.md) describes the wire behavior and the limits of the model-to-implementation correspondence.

## Private MCP write protocol

[PrivateMcpVeil.lean](PrivateMcpVeil.lean) explores up to four transitions for two works, two principals and three credentials. A grant or credential can be revoked, and A's original credential can be replaced by a credential for the same principal. A checkpoint commit records its actor and the admission facts for the new revision. The invariants require a live credential, a grant on the target work, attribution to the verified principal, an exact head, and invalidation of the old credential after rotation. The runner removes or substitutes each guard in a temporary model and checks that its named invariant fails.

The model treats admission and persistence as one abstract commit. Rust authorizes each request at admission, so a request already admitted can finish after a revoke. The model covers a checkpoint as an operational write and delegates generation checks and replay to the Lean agent-operations and Veil activation models. The [AEL bindings](../poc/read-protocol/.ael/system.k) connect the invariant to those models and the HTTP tests. Run the read-protocol script above for both Veil models.
