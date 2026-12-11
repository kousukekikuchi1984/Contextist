# Catalog decision rationale PoC

Compare two approaches to one catalog preview question. The **full catalog** offers wider coverage and exceeds the reviewed scope in the experiment. The **reviewed sample** stays within the reviewed scope and covers fewer cases. The rationale fixture records those arguments and the explicit outcome for each alternative. The rejection is a new experiment fact. The native fixture's supersession edge still describes its own decision history.

## Produce and verify both graphs

Run the following from the repository root. The import and observation commands prepare a disposable fixture database. The export commands read the selected revision and project the rationale to stdout.

```sh
cargo build --locked
demo=$(mktemp -d)
fixture=poc/open-ontology/fixtures/context-v1.json
lab=poc/decision-rationale
contextist=target/debug/contextist

"$contextist" import "$demo/catalog.db" catalog "$fixture"
"$contextist" commit "$demo/catalog.db" catalog "$lab/observe-review.json"
"$contextist" export-prov "$demo/catalog.db" catalog 5 catalog-rationale-poc > "$demo/prov.jsonld"
python3 "$lab/export.py" "$demo/prov.jsonld" --ibis-only > "$demo/ibis.jsonld"
python3 "$lab/export.py" "$demo/prov.jsonld" > "$demo/rationale.jsonld"

python3 -m venv "$demo/rdf-env"
"$demo/rdf-env/bin/python" -m pip install -r tests/prov-export-requirements.txt
"$demo/rdf-env/bin/python" -B "$lab/verify.py" "$contextist"
```

## Mapping and scope

- The common graph uses the IBIS (bis) 0.7 vocabulary for one `ibis:Issue`, two `ibis:Position` nodes, and four `ibis:Argument` nodes. The relations are `ibis:responds-to`, `ibis:supports`, and `ibis:opposes`. The profile uses those IRIs directly from the published vocabulary. [IBIS (bis) vocabulary](https://github.com/doriantaylor/owl-ibis/)
- The enhanced graph adds `ctx:AlternativeOutcome`, keyed to the specific issue and position, with an explicit status and links to the arguments used as justification. An alternative with no outcome stays unassessed. This borrows Kuaba's treatment of outcomes and justifications as separate records. The predicates are Contextist's local PoC vocabulary. [Kuaba technical report](https://bib-di.inf.puc-rio.br/ftp/pub/docs/techreports/06_14_medeiros.pdf)
- The projector reads the evidence IRI from the selected observation's `ctx:documentedBy` in the actual Rust PROV-O output. The rationale's `ctx:citesEvidence` points to that same node. The source graph supplies the evidence description when the graphs are joined. The issue points to the exact exported revision. The projector checks the expected work, revision, and release binding before using the source. [Saved revision PROV-O profile](../../docs/prov-o-export.md)
- The sample outcome refers separately to the native fixture's `decision-sample`, its confirmation of `proposal-sample`, and the recorded authorizer `mira` at revision 4. The PROV-O actor on the observation at revision 5 records a different role. The fixture supplies the rationale and native record reference for this experiment. The recorded authorizer is a reference to a historical fixture fact.

## Comparison and adoption decision

Both outputs carry all four arguments, their stances, and the same evidence references. In RDFLib 7.1.4, the IBIS-only projection returns zero explicit outcome-and-justification rows. The enhanced projection returns two, and both join to the evidence entity in the Rust export. The tests also check that removing an outcome leaves the alternative unassessed, and that missing or unrelated justifications, another work's export, and a dangling evidence IRI are rejected. The output is deterministic for the same inputs and both the source file and the SQLite database retain their bytes.

Use IBIS (bis) terms for the experimental interchange profile and keep the two Kuaba-derived outcome records in the PoC. They pay for three additional nodes in this example with explicit, queryable acceptance, rejection, and justification. Retain the native record as the authority source. A second case should exercise the same idea under two different questions and establish who can record or revise an outcome before the operational schema changes. The PoC uses explicit triples and one fixture. RDFLib verification covers the graph and its links, while the scenario claims come from the supplied fixture.
