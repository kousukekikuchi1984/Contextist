# Durable Rust milestone

The Rust prototype stores immutable work revisions in SQLite and reads each revision under its original ontology release. It accepts the existing V1 fixture and can record an observation or migrate one work to V2. The native binary runs without Node or Triplex.

## Run the store

Use Rust 1.90 or later and a working C toolchain for bundled SQLite. Run these commands from the repository root.

```sh
cargo test --locked
cargo build --locked

contextist_demo=$(mktemp -d)
target/debug/contextist import "$contextist_demo/context.db" catalog \
  poc/open-ontology/fixtures/context-v1.json
target/debug/contextist handoff "$contextist_demo/context.db" catalog
```

The initial catalog import starts at revision 4, activation generation 1. Publish the pinned V2 artifact, grant activation to the local operator, and prepare the migration from that revision. The prepared migration binds the exact approval and source head.

```sh
context_db="$contextist_demo/context.db"
v2_ir=poc/open-ontology/fixtures/contextist-v2.ir.json
v2_digest=sha256:4039d5168bd2adb1cd5b7530d3a64af76e2d3ef39bc1c2fd74be7e9491c13bc8
target/debug/contextist publish "$context_db" contextist@2 "$v2_digest" "$v2_ir"
approval=$(target/debug/contextist approve "$context_db" catalog local-operator contextist@2 "$v2_digest")
preparation=$(target/debug/contextist prepare "$context_db" catalog local-operator "$approval" 4 1)
cat > "$contextist_demo/activate.json" <<JSON
{
  "expected": {"revision": 4, "generation": 1},
  "command_id": "catalog-v2",
  "actor": "local-operator",
  "change": {"type": "activate", "preparation": $preparation}
}
JSON
target/debug/contextist commit-as "$context_db" catalog local-operator "$contextist_demo/activate.json"
target/debug/contextist handoff "$contextist_demo/context.db" catalog
target/debug/contextist handoff "$contextist_demo/context.db" catalog 4
```

The first read after activation returns revision 5, generation 2, and the new delivery risk. The historical read still returns revision 4 with the V1 binding and its original handoff. Repeating the same commit returns its earlier receipt. A request that reuses the command ID with a different payload or actor fails. Use `revoke DB APPROVAL` to withdraw an approval before activation. Granting it again creates a new approval and requires a new preparation.

An ordinary instance update uses the same request format. With the V2 head from the example above:

```json
{
  "expected": {"revision": 5, "generation": 2},
  "command_id": "catalog-preview-review",
  "actor": "local-planner",
  "change": {
    "type": "record_observation",
    "id": "observation-preview-review",
    "text": "The review group opened the preview.",
    "category": "progress",
    "evidence": "evidence-review"
  }
}
```

The observation advances the revision and preserves the activation generation. Its optional evidence reference must resolve within the same work. Creating a new V2 risk is outside this command's contract.

## Storage and consistency

Each import selects one work and retains the actor records referenced by its links. The fixture's revision 3 is an external parent of the imported revision 4. Local historical reads begin at the imported anchor. Both revisions and receipts are append-only through the API. The head points to a single revision that carries the snapshot, its release ID and digest, and the activation generation used at that revision.

A write takes a SQLite immediate transaction before reading the receipt and head. It compares the supplied revision and generation, validates the replacement snapshot, inserts it, advances the head, and records the request receipt before commit. Preparation validates and stores the migrated snapshot. The activation transaction rechecks the caller, the preparation’s approval, and the expected source head before committing the snapshot and head together. A reader selects the requested revision or resolves the current head with one SQL statement. The known release digests and the matching native query contracts are pinned in the code.

The tests cover separate CLI processes reopening the database, two writers racing, an ordinary write racing activation, stale requests, retries, historical reads, cross-work references, and an interrupted SQL commit path. In the failure test a trigger aborts the receipt insert after the revision and head writes, and reopening sees the original V1 head with no V2 revision. Storage fault injection covers that transaction error. Power-loss behavior was not exercised.

The publication registry retains exact artifact bytes and refuses to rebind a release ID. Native migration is available for the pinned V1-to-V2 pair. A version 1 database opens in place, retaining its full history and existing receipts. Existing activation receipts can be replayed through `commit-as` by the matching principal. Fresh requests require an approved preparation.

The local CLI and SQLite file are trusted. A service integrating the library must supply the authenticated principal to `commit_as` and restrict publication, approval, revocation, and receipt reads to authorized callers. Multi-work activation, power-loss testing, and production retention policies are future work. [Lean + Veil model and checks](../formal/README.md)

Use the [PROV-O export](prov-o-export.md) to exchange the recorded provenance for a saved observation commit as JSON-LD.

## Forma IR experiment

Set up the pinned upstream checkout as described in the [Open Ontology PoC](../poc/open-ontology/README.md), then run:

```sh
sh poc/open-ontology/compare-rust.sh /tmp/contextist-open-ontology
```

The script exports the exact V1/V2 IR bytes, checks their SHA-256 digests against the saved revisions, and compares the imported query plans with the hand-written Rust plans. It also compares both outputs to Triplex on the same fixture. The Rust plans and imported plans use the same evaluator. Triplex provides an independent result for this fixture. The adapter reads only the two pinned releases and supports triple patterns, negation, projection, and ordering. It does not import action execution, general Datalog, or arbitrary ontology releases.

On macOS, if the selected Xcode installation blocks linking on license setup and the standalone Command Line Tools are already installed, the standalone toolchain can be selected for these commands with `DEVELOPER_DIR=/Library/Developer/CommandLineTools`. This worked for the milestone checks.
