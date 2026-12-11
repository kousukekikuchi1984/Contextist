# PROV-O alignment experiment

The Forma and RDF models represent the same decision-making activity. A software agent uses a review artifact and generates a decision record. A separate operator authorizes the record under the local example vocabulary. The PROV association links the activity and software agent. The local authority relation records a distinct fact.

Set up the pinned upstream checkout from the [Open Ontology instructions](../open-ontology/README.md). From the Contextist repository root, use an existing Python virtual environment or create a temporary one. These tools are used only for the experiment.

```sh
contextist_experiment=$(mktemp -d)
python3 -m venv "$contextist_experiment/venv"
"$contextist_experiment/venv/bin/python" -m pip install -r poc/ontology-reuse/requirements.txt

sh poc/open-ontology/run.sh /tmp/contextist-open-ontology provenance > "$contextist_experiment/forma.json"
"$contextist_experiment/venv/bin/python" poc/ontology-reuse/check_rdf.py < "$contextist_experiment/forma.json"
```

The Forma runner validates the local model, checks that a direct PROV-O import and a class IRI as a declaration name are rejected, and emits the Datalog result. The RDF check runs SPARQL over the hand-written Turtle graph and compares its full result with Datalog. It checks that SHACL rejects a missing authorizer and a second generating activity under the example profile. It then checks that OWL-RL infers the explicitly specified subclass and subproperty relationships.

The experiment uses W3C PROV-O identifiers from the [30 April 2013 Recommendation](https://www.w3.org/TR/2013/REC-prov-o-20130430/). The Turtle and shapes are local and the run resolves no ontology imports. A conforming example shape establishes completeness for this record format. Authorization and the authority of evidence remain application concerns. [Investigation and mapping matrix](../../docs/research/ontology-reuse.md)
