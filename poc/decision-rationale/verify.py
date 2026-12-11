"""Verify both rationale profiles against the Rust export using RDFLib."""

from copy import deepcopy
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

from rdflib import Graph, Literal, Namespace, RDF, RDFS
from rdflib.namespace import PROV

from export import CATALOG, CT, HERE, IBIS, NATIVE, load_json, project

CTX = Namespace(CT)
BIS = Namespace(IBIS)
NS = {"ctx": CTX, "ibis": BIS, "prov": PROV, "rdfs": RDFS}
OUTCOMES = """
SELECT ?label ?status ?reason ?stance WHERE {
  ?decision a ctx:AlternativeOutcome ;
    ctx:issue ?issue ; ctx:alternative ?position ; ctx:status ?status ;
    ctx:justifiedBy ?reason .
  ?position ibis:responds-to ?issue ; rdfs:label ?label .
  VALUES ?stance { ibis:supports ibis:opposes }
  ?reason ?stance ?position .
}
"""
EVIDENCE = """
SELECT ?evidence ?status WHERE {
  ?outcome a ctx:AlternativeOutcome ; ctx:issue ?issue ;
    ctx:status ?status ; ctx:justifiedBy ?argument .
  ?issue ctx:aboutRevision ?revision .
  ?revision a ctx:SavedRevision ; ctx:work "catalog" ; prov:wasGeneratedBy ?commit .
  ?observation a ctx:Observation ; prov:wasGeneratedBy ?commit ; ctx:documentedBy ?evidence .
  ?argument ctx:citesEvidence ?evidence .
  ?evidence a prov:Entity .
}
"""


def parse(data):
    return Graph().parse(data=data, format="json-ld", version=1.1)


class RationaleTest(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(TemporaryDirectory(prefix="contextist-rationale-")))
        self.db = root / "context.db"
        self.prov = root / "catalog.jsonld"
        self.fixture = load_json(CATALOG)
        self.native = load_json(NATIVE)
        self.cli("import", "catalog", NATIVE)
        self.cli("commit", "catalog", HERE / "observe-review.json")
        db_before = self.db.read_bytes()
        self.prov.write_bytes(self.cli("export-prov", "catalog", 5, "catalog-rationale-poc"))
        self.assertEqual(self.db.read_bytes(), db_before)
        self.source = load_json(self.prov)

    def cli(self, command, *args):
        return subprocess.run(
            [BINARY, command, str(self.db), *map(str, args)], check=True, capture_output=True
        ).stdout

    def export(self, *options):
        return subprocess.run(
            [sys.executable, HERE / "export.py", self.prov, *options],
            check=True, capture_output=True,
        ).stdout

    def test_ibis_comparison_and_explicit_outcomes(self):
        baseline = parse(self.export("--ibis-only"))
        enhanced = parse(self.export())
        self.assertEqual(len(set(baseline.subjects(RDF.type, BIS.Issue))), 1)
        self.assertEqual(len(set(baseline.subjects(RDF.type, BIS.Position))), 2)
        self.assertEqual(len(set(baseline.subjects(RDF.type, BIS.Argument))), 4)
        self.assertEqual(len(list(baseline.subject_objects(BIS.supports))), 2)
        self.assertEqual(len(list(baseline.subject_objects(BIS.opposes))), 2)
        self.assertTrue(set(baseline) < set(enhanced))
        self.assertEqual(len(set(enhanced.subjects()) - set(baseline.subjects())), 3)
        self.assertFalse(list(baseline.query(OUTCOMES, initNs=NS)))
        rows = list(enhanced.query(OUTCOMES, initNs=NS))
        self.assertEqual(len(rows), 2)
        self.assertEqual(
            {(str(row.label), str(row.status), row.stance) for row in rows},
            {
                ("Preview the full catalog", "rejected", BIS.opposes),
                ("Preview the reviewed sample", "accepted", BIS.supports),
            },
        )
        recorded, = enhanced.subjects(RDF.type, CTX.RecordedDecision)
        self.assertIn((recorded, CTX.nativeDecisionId, Literal("decision-sample")), enhanced)
        self.assertIn((recorded, CTX.recordedAuthorizerId, Literal("mira")), enhanced)
        approved_outcome, = enhanced.subjects(CTX.recordedDecision, recorded)
        self.assertIn((approved_outcome, CTX.status, Literal("accepted")), enhanced)

    def test_reuses_evidence_iri_from_actual_prov_export(self):
        db_before = self.db.read_bytes()
        prov_before = self.prov.read_bytes()
        output = self.export()
        self.assertEqual(self.export(), output)
        self.assertEqual(self.db.read_bytes(), db_before)
        self.assertEqual(self.prov.read_bytes(), prov_before)
        provenance = parse(prov_before)
        rationale = parse(output)
        evidence, = provenance.objects(None, CTX.documentedBy)
        self.assertFalse(list(rationale.triples((evidence, None, None))))
        self.assertEqual(set(rationale.objects(None, CTX.citesEvidence)), {evidence})
        self.assertEqual(set(rationale.objects(None, PROV.used)), set())
        self.assertEqual(
            {(row.evidence, str(row.status)) for row in (rationale + provenance).query(EVIDENCE, initNs=NS)},
            {(evidence, "accepted"), (evidence, "rejected")},
        )

    def test_missing_or_unrelated_justification_is_rejected(self):
        outcome = self.fixture["alternatives"][0]["outcome"]
        for reasons in ([], ["sample-reviewed"]):
            with self.subTest(reasons=reasons):
                outcome["justified_by"] = reasons
                with self.assertRaisesRegex(ValueError, "requires a reason from that alternative"):
                    project(self.fixture, self.source, self.native)

    def test_unassessed_is_distinct_from_rejected(self):
        del self.fixture["alternatives"][1]["outcome"]
        graph = parse(json.dumps(project(self.fixture, self.source, self.native)))
        rows = list(graph.query(OUTCOMES, initNs=NS))
        self.assertEqual([(str(row.label), str(row.status)) for row in rows],
                         [("Preview the full catalog", "rejected")])
        positions = set(graph.subjects(RDF.type, BIS.Position))
        self.assertEqual(len(positions - set(graph.objects(None, CTX.alternative))), 1)

    def test_other_work_cannot_supply_evidence(self):
        billing = deepcopy(self.native)
        billing["entities"].append({
            "id": "evidence-billing", "type": "Evidence",
            "fields": {":evidence/work": "billing", ":evidence/source": "artifact:billing-review"},
        })
        fixture = self.db.with_name("billing-fixture.json")
        fixture.write_text(json.dumps(billing), encoding="utf-8")
        self.cli("import", "billing", fixture)
        request = load_json(HERE / "observe-review.json")
        request["change"]["evidence"] = "evidence-billing"
        path = self.db.with_name("billing-request.json")
        path.write_text(json.dumps(request), encoding="utf-8")
        self.cli("commit", "billing", path)
        foreign = json.loads(self.cli("export-prov", "billing", 5, "catalog-rationale-poc"))
        with self.assertRaisesRegex(ValueError, "work, revision or release"):
            project(self.fixture, foreign, self.native)

    def test_dangling_evidence_cannot_create_a_rationale_link(self):
        source = deepcopy(self.source)
        observation, = [node for node in source["@graph"] if "ctx:documentedBy" in node]
        observation["ctx:documentedBy"]["@id"] = "urn:uuid:be2dde18-5815-8ba4-ae04-9c36e519ec3a"
        with self.assertRaisesRegex(ValueError, "evidence IRI does not resolve"):
            project(self.fixture, source, self.native)


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve()
    unittest.main(verbosity=2)
