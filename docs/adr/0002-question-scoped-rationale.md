# ADR 0002 · Question-scoped rationale outcomes

**Status** Proposed after the catalog and billing PoCs.

## Context

The catalog PoC reused IBIS for issues, positions, and arguments. Adding Kuaba-inspired outcomes made the two dispositions and their reasons queryable, with citations pointing to real PROV-O evidence IRIs. That case exercised one question and projected historical fixture facts. [Catalog PoC](../../poc/decision-rationale/README.md#comparison-and-adoption-decision)

The billing case holds one position constant, using the reviewed invoice sample, while two questions have different answers. The sample is initially accepted for checking the review procedure and rejected for reconciling the month-end close. The reviewer for the first question later rejects it after the checklist expands. The fixture supplies the claims and issue-specific grants. [Billing fixture](../../poc/decision-rationale/billing.json)

## Proposed decision

Adopt question-scoped outcomes in the experimental exchange profile. Each outcome concerns a position under one issue in one work. Keep the IBIS position identity shared across issues and attach acceptance, rejection, and justification to the outcome. When one argument addresses a position shared by several issues, the PoC explicitly records which issue the argument concerns. Outcome revisions retain their own identity. A snapshot points to the outcome versions visible at that revision.

For the next native design step, define authority for each issue under the work's scope. Start with a named authorized reviewer and a trusted caller principal. A future native command should check the grant, expected head and activation generation, reason, and evidence binding at commit time. Record an accepted update as a new immutable version with its principal and source revision binding. Preserve prior history and leave the other issue's outcome intact. A later reread should resolve the historical outcome and the PROV-O evidence that justified it. [Existing revision and authority contract](../architecture.md#proposed-core-operations) · [PROV-O export profile](../prov-o-export.md)

## Verification

RDFLib 7.1.4 parsed the billing JSON-LD and joined it to the actual Rust PROV-O export through the saved revision and evidence IRIs. The first snapshot returned one position and two issue-scoped outcomes with distinct reasons. The second changed only the review procedure outcome. The close outcome retained its identity, status, reason, and citation. A fresh PoC instance replayed the accepted update from JSON and reproduced both exports byte-for-byte. The Rust fixture database retained its bytes during the rationale operations.

The tests rejected an update by the observation actor, an update by the other issue's reviewer, a stale update, evidence from the catalog work, and a reason belonging to the other issue. Rejected updates preserved the existing snapshots. The JSON-LD renderer can expose both snapshots in one query while retaining exact outcome links and the source revision.

```sh
cargo build --locked
billing_test_env=$(mktemp -d)
python3 -m venv "$billing_test_env"
"$billing_test_env/bin/python" -m pip install -r tests/prov-export-requirements.txt
"$billing_test_env/bin/python" -B poc/decision-rationale/verify_billing.py target/debug/contextist
```

[Billing verification](../../poc/decision-rationale/verify_billing.py)

## Scope of adoption

The billing PoC uses an in-memory rationale history with its own revision counter and anchors it to one saved Rust work revision. The test supplies trusted fixture grants and serializes one accepted update for replay. Its evidence comes from a real Rust export from a disposable SQLite fixture database. The PoC covers deterministic serialization, query semantics, and sequential policy checks.

The native milestone implements and tests durable outcome versions, issue-scoped grants and revocation, stale-head rejection, competing writes, and rollback with the same billing case. A trusted control plane still supplies the principal and manages grants. [Native rationale contract and verification](../native-rationale.md)
