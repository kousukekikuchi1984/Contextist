# Export saved revision provenance

Use `contextist export-prov DB WORK REVISION DATASET` to write a JSON-LD 1.1 graph to stdout. The revision must already exist. The exporter reads that revision and its receipt in one SQLite read transaction. It opens the database read-only, including legacy databases with the original receipt layout.

```sh
cargo build --locked
target/debug/contextist export-prov /path/to/context.db catalog 5 catalog-demo
```

Choose a stable, unique `DATASET` identifier for each logical database. Keep it when moving or copying the same database, and choose a new one for an independently evolving fork. Exported IRIs are version 8 UUID URNs derived from a scope tag, the dataset identifier, work key, resource kind, and local key. The local key is the saved revision number for revision and commit nodes, and the native ID for actors, observations, and evidence. These inputs are encoded as a UTF-8 JSON array without extra whitespace, hashed with SHA-256, then truncated to 16 bytes with the UUID version and variant bits set. The identifiers support stable references across exports within that dataset and work. [UUID version 8](https://www.rfc-editor.org/rfc/rfc9562.html#name-uuid-version-8)

## Profile version 1

The graph uses the canonical PROV-O namespace and an inline JSON-LD context. The requested revision is a `ctx:SavedRevision` and a `prov:Entity` with `ctx:work`, `ctx:revision`, `ctx:releaseId`, `ctx:releaseDigest`, and `ctx:mappingVersion`. Revision numbers are explicit `xsd:integer` values to preserve the full SQLite integer range across JSON parsers. [W3C PROV-O Recommendation](https://www.w3.org/TR/2013/REC-prov-o-20130430/) · [W3C JSON-LD 1.1 Recommendation](https://www.w3.org/TR/2020/REC-json-ld11-20200716/)

For a saved observation commit:

- The new revision and observation each link to the commit via `prov:wasGeneratedBy`. The new revision also links to the saved parent via `prov:wasRevisionOf`.
- The commit is a `prov:Activity` that `prov:used` the saved parent revision. Its `prov:wasAssociatedWith` edge identifies the actor recorded in the receipt. The actor is a `prov:Agent`. The edge carries the store's recorded attribution.
- An observation's optional evidence reference is `ctx:documentedBy` to a `prov:Entity`. It records the saved citation. The commit's `prov:used` edge describes the parent snapshot actually read by the transaction.

The profile returns revision metadata for imported anchors and activation revisions. In particular, an imported anchor's external parent stays outside the exported graph. This slice covers the requested commit and its immediate saved input. Decisions, their authority and rationale, and broader event history remain in the native store. Record text and evidence locators are outside the profile. The CLI inherits the local store's file access boundary. See the [ontology reuse assessment](research/ontology-reuse.md#executed-evidence-and-open-questions) for the earlier hand-authored decision provenance experiment.

## Verify the export

```sh
cargo test --locked
cargo build --locked
prov_test_env=$(mktemp -d)
python3 -m venv "$prov_test_env"
"$prov_test_env/bin/python" -m pip install -r tests/prov-export-requirements.txt
"$prov_test_env/bin/python" tests/prov_export.py target/debug/contextist
```

The Python test drives the Rust CLI and uses RDFLib 7.1.4 to parse JSON-LD and query the resulting RDF graph with SPARQL. It verifies the generation and usage paths, release bindings, evidence semantics, reproducibility after later commits and activation, and isolation across works and dataset identifiers. It also checks that export leaves the database bytes intact and can read the legacy layout without migrating it. The PR workflow executes the same parser checks.
