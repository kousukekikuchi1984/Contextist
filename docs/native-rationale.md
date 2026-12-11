# Record and read rationale outcomes

Rationale outcomes are stored as versions of a `(work, issue, position)` key. An issue is a native `OpenQuestion` and a position is a native `Proposal`. The same position can have independent outcomes for different issues. The first commit creates a recorded outcome, and a later commit appends another version. A key without a version at the selected revision is unassessed.

## Register and commit

The trusted control plane registers an immutable reason for an issue and position and grants a named principal authority over that issue. Register another reason ID for a changed explanation. Repeating a matching registration or active grant is safe.

```sh
contextist register-rationale-reason DB billing review-procedure reviewed-invoice-sample \
  known-cases 'The reviewed sample covers the current review checklist.'
contextist grant-rationale DB billing review-procedure billing-review-lead
```

Use the returned grant ID in the request. This example assumes billing revision 5 contains an observation receipt that cites `evidence-billing-review`, and that the new issue and position are in the saved billing snapshot.

```json
{
  "expected": {"revision": 5, "generation": 1},
  "command_id": "accept-billing-review-sample",
  "actor": "billing-review-lead",
  "change": {
    "type": "record_outcome",
    "outcome": {
      "issue": "review-procedure",
      "position": "reviewed-invoice-sample",
      "status": "accepted",
      "reason": "known-cases",
      "evidence": "evidence-billing-review",
      "source_revision": 5,
      "grant": 1
    }
  }
}
```

```sh
contextist commit-as DB billing billing-review-lead request.json
contextist export-rationale DB billing 6 billing-demo
contextist export-prov DB billing 5 billing-demo
```

`Store::commit_as` checks the current revision and activation generation, a matching active grant, the registered reason, and the same-work observation receipt. The outcome, work revision, work head, and command receipt commit in one SQLite transaction. Updates use the current expected head and a new command ID. A retry of the original command by the same principal returns its existing receipt, including after the grant is revoked. `contextist revoke-rationale DB GRANT` blocks fresh writes using that grant ID.

The CLI runs inside the local database trust boundary. A service must authenticate the principal it passes to `commit_as` and restrict the registration, grant, and revocation operations to its control plane.

## Historical reads and compatibility

`Store::read_rationale(work, revision)` selects the latest stored version of each key at or before that saved work revision. The result includes the original reason text, principal, grant ID, source revision, and recorded revision. The lookup binds to the requested work revision and its ontology release. Newer records and revocations leave historical results readable.

The read-only JSON-LD export uses the same dataset and work scope as the PROV-O export. An outcome cites the evidence IRI and the saved source revision IRI. The native profile carries the recorded reason separately as `ctx:RationaleReason`. The observation's PROV-O graph supplies the cited evidence description. [PROV-O profile](prov-o-export.md)

SQLite schema version 3 adds the rationale tables. Opening a legacy database with the store applies the additive migration. Read-only exports can still read saved revisions in versions 1 and 2 and show an empty rationale. A database schema version is separate from the ontology release carried by a saved work revision.

## Verify

Run `cargo test --locked --test native_rationale` for the native billing suite. The [billing RDFLib verifier](../poc/decision-rationale/verify_billing.py) also exercises the native CLI in separate processes, queries both historical outcomes, and joins their citations to the original PROV-O export. [Dependency setup and command](adr/0002-question-scoped-rationale.md#verification)
