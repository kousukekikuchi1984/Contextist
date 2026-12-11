"""Compare the Forma result with a small PROV-O RDF projection."""
import json
from pathlib import Path
import sys

from owlrl import DeductiveClosure, OWLRL_Semantics
from pyshacl import validate
from rdflib import Graph, Namespace, RDF, RDFS
from rdflib.namespace import PROV, SH

HERE = Path(__file__).parent
CT = Namespace("https://example.org/contextist/vocab#")
EX = Namespace("https://example.org/contextist/")
QUERY = """
PREFIX ct: <https://example.org/contextist/vocab#>
PREFIX prov: <http://www.w3.org/ns/prov#>
SELECT ?decision ?activity ?agent ?evidence ?authorizer WHERE {
  ?decision a ct:DecisionRecord ;
    prov:wasGeneratedBy ?activity ;
    ct:authorizedBy ?authorizer .
  ?activity a prov:Activity ;
    prov:wasAssociatedWith ?agent ;
    prov:used ?evidence .
}
"""


def query(graph):
    return [
        {"?" + str(var): str(term) for var, term in result.asdict().items()}
        for result in graph.query(QUERY)
    ]


def conform(graph, shapes):
    return validate(graph, shacl_graph=shapes, inference="none")


def main():
    forma = json.load(sys.stdin)
    graph = Graph().parse(HERE / "provenance.ttl", format="turtle")
    shapes = Graph().parse(HERE / "shapes.ttl", format="turtle")
    valid, _, report = conform(graph, shapes)
    assert valid, report
    assert len(forma) == 1 and query(graph) == forma
    assert (EX.decision, RDF.type, PROV.Entity) not in graph

    graph.remove((EX.decision, CT.authorizedBy, EX.operator))
    valid, results, _ = conform(graph, shapes)
    assert not valid and (None, SH.resultPath, CT.authorizedBy) in results
    graph.add((EX.decision, CT.authorizedBy, EX.operator))

    graph.add((EX.anotherActivity, RDF.type, PROV.Activity))
    graph.add((EX.decision, PROV.wasGeneratedBy, EX.anotherActivity))
    valid, results, _ = conform(graph, shapes)
    assert not valid and (None, SH.sourceConstraintComponent, SH.MaxCountConstraintComponent) in results
    graph.remove((EX.decision, PROV.wasGeneratedBy, EX.anotherActivity))

    graph.remove((EX.evaluation, PROV.used, EX.review))
    graph.add((EX.evaluation, CT.adoptedEvidence, EX.review))
    graph.add((CT.adoptedEvidence, RDFS.subPropertyOf, PROV.used))
    assert not query(graph)
    DeductiveClosure(OWLRL_Semantics).expand(graph)
    assert (EX.decision, RDF.type, PROV.Entity) in graph
    assert query(graph) == forma
    print("Forma and RDF agree on the provenance row. SHACL and OWL-RL checks passed.")


if __name__ == "__main__":
    main()
