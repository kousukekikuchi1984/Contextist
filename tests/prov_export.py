"""Exercise the Contextist CLI and verify its JSON-LD as an RDF graph."""

from contextlib import closing
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from uuid import UUID

from rdflib import Graph, Literal, Namespace, URIRef
from rdflib.namespace import PROV, RDF

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "poc/open-ontology/fixtures/context-v1.json"
V2_IR = FIXTURE.with_name("contextist-v2.ir.json")
V1 = json.loads(FIXTURE.read_text())["release"]
V2_DIGEST = "sha256:4039d5168bd2adb1cd5b7530d3a64af76e2d3ef39bc1c2fd74be7e9491c13bc8"
CT = Namespace("https://github.com/kousukekikuchi1984/Contextist#")
DATASET = "prov-export-test"
QUERY = """
SELECT ?saved ?commit ?previous ?agent ?observation WHERE {
  ?saved a ctx:SavedRevision, prov:Entity ;
    ctx:mappingVersion 1 ;
    prov:wasGeneratedBy ?commit ;
    prov:wasRevisionOf ?previous .
  ?previous a ctx:SavedRevision, prov:Entity .
  ?commit a prov:Activity ;
    prov:used ?previous ;
    prov:wasAssociatedWith ?agent .
  ?agent a prov:Agent .
  ?observation a ctx:Observation, prov:Entity ;
    prov:wasGeneratedBy ?commit .
}
"""


def parse(document):
    # Accept only the local context before handing the document to the RDF parser.
    assert json.loads(document)["@context"] == {
        "@version": 1.1,
        "ctx": str(CT),
        "prov": str(PROV),
        "xsd": "http://www.w3.org/2001/XMLSchema#",
    }
    return Graph().parse(data=document, format="json-ld", version=1.1)


class ExportTest(unittest.TestCase):
    def setUp(self):
        temp = self.enterContext(TemporaryDirectory(prefix="contextist-prov-"))
        self.db = Path(temp) / "context.db"
        self.request = Path(temp) / "request.json"
        self.cli("import", "catalog", FIXTURE)
        self.cli("import", "billing", FIXTURE)

    def cli(self, command, *args, error=None, db=None):
        result = subprocess.run(
            [BINARY, command, str(db or self.db), *(str(arg) for arg in args)],
            capture_output=True,
        )
        if error:
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(error, result.stderr.decode())
            self.assertEqual(result.stdout, b"")
        else:
            self.assertEqual(result.returncode, 0, result.stderr.decode())
        return result.stdout

    def observe(self, work, revision, generation=1, evidence=None):
        self.request.write_text(json.dumps({
            "expected": {"revision": revision, "generation": generation},
            "command_id": f"observe-{revision}",
            "actor": "test-planner",
            "change": {
                "type": "record_observation",
                "id": f"observation-export-{revision}",
                "text": "Fixture payload",
                "category": "progress",
                "evidence": evidence,
            },
        }))
        self.cli("commit", work, self.request)

    def activate(self, revision):
        self.cli("publish", "contextist@2", V2_DIGEST, V2_IR)
        approval = json.loads(self.cli("approve", "catalog", "operator", "contextist@2", V2_DIGEST))
        preparation = json.loads(self.cli("prepare", "catalog", "operator", approval, revision, 1))
        self.request.write_text(json.dumps({
            "expected": {"revision": revision, "generation": 1},
            "command_id": "activate-v2",
            "actor": "operator",
            "change": {"type": "activate", "preparation": preparation},
        }))
        self.cli("commit-as", "catalog", "operator", self.request)

    def export(self, work, revision, dataset=DATASET):
        return self.cli("export-prov", work, revision, dataset)

    def assert_binding(self, graph, node, work, revision, release, digest):
        self.assertEqual(list(graph.objects(node, CT.work)), [Literal(work)])
        self.assertEqual(list(graph.objects(node, CT.revision)), [Literal(revision)])
        self.assertEqual(list(graph.objects(node, CT.releaseId)), [Literal(release)])
        self.assertEqual(list(graph.objects(node, CT.releaseDigest)), [Literal(digest)])

    def test_committed_graph_and_historical_stability(self):
        self.observe("catalog", 4, evidence="evidence-review")
        original_db = self.db.read_bytes()
        exported = self.export("catalog", 5)
        self.assertEqual(self.db.read_bytes(), original_db)
        graph = parse(exported)
        rows = list(graph.query(QUERY, initNs={"ctx": CT, "prov": PROV}))
        self.assertEqual(len(rows), 1)
        saved, commit, previous, actor, observation = rows[0]
        self.assert_binding(graph, saved, "catalog", 5, V1["id"], V1["digest"])
        self.assert_binding(graph, previous, "catalog", 4, V1["id"], V1["digest"])
        evidence, = graph.objects(observation, CT.documentedBy)
        self.assertIn((evidence, RDF.type, PROV.Entity), graph)
        self.assertEqual(set(graph.objects(commit, PROV.used)), {previous})
        self.assertEqual(set(graph.subjects(RDF.type, PROV.Activity)), {commit})
        self.assertEqual(set(graph.subjects(RDF.type, PROV.Agent)), {actor})
        self.assertEqual(set(graph.subjects(RDF.type, CT.Observation)), {observation})
        self.assertEqual(set(graph.subjects()), {saved, commit, previous, actor, observation, evidence})
        for node in set(graph.subjects()):
            self.assertIsInstance(node, URIRef)
            self.assertTrue(node.startswith("urn:uuid:"))
            self.assertEqual(UUID(node.removeprefix("urn:uuid:")).version, 8)
        self.assertNotIn(b"Fixture payload", exported)

        self.cli("commit", "catalog", self.request)  # Retry the same command.
        self.observe("catalog", 5)
        self.activate(6)
        self.observe("catalog", 7, generation=2)
        self.assertEqual(self.export("catalog", 5), exported)
        newer = parse(self.export("catalog", 8))
        saved_v2, _, parent_v2, _, observation_v2 = next(
            iter(newer.query(QUERY, initNs={"ctx": CT, "prov": PROV}))
        )
        self.assert_binding(newer, saved_v2, "catalog", 8, "contextist@2", V2_DIGEST)
        self.assert_binding(newer, parent_v2, "catalog", 7, "contextist@2", V2_DIGEST)
        self.assertFalse(list(newer.objects(observation_v2, CT.documentedBy)))
        for revision, release, digest in [(4, V1["id"], V1["digest"]), (7, "contextist@2", V2_DIGEST)]:
            metadata = parse(self.export("catalog", revision))
            saved, = set(metadata.subjects())
            self.assert_binding(metadata, saved, "catalog", revision, release, digest)
            self.assertFalse(list(metadata.subject_objects(PROV.wasGeneratedBy)))
            self.assertFalse(list(metadata.subjects(RDF.type, PROV.Activity)))

    def test_work_and_dataset_scope(self):
        self.observe("catalog", 4)
        self.observe("billing", 4)  # Same command ID, revision, observation ID and actor.
        catalog = parse(self.export("catalog", 5))
        billing = parse(self.export("billing", 5))
        other_dataset = parse(self.export("catalog", 5, "another-dataset"))
        self.assertTrue(set(catalog.subjects()).isdisjoint(billing.subjects()))
        self.assertTrue(set(catalog.subjects()).isdisjoint(other_dataset.subjects()))
        self.assertEqual(set(catalog.objects(None, CT.work)), {Literal("catalog")})
        self.assertEqual(set(billing.objects(None, CT.work)), {Literal("billing")})

    def test_export_errors_are_read_only(self):
        original_db = self.db.read_bytes()
        self.cli("export-prov", "catalog", 99, DATASET, error="no saved revision")
        self.cli("export-prov", "elsewhere", 4, DATASET, error="no saved revision")
        self.cli("export-prov", "catalog", 0, DATASET, error="revision must be positive")
        self.cli("export-prov", "catalog", 4, " ", error="dataset identifier")
        missing = self.db.with_name("missing.db")
        self.cli("export-prov", "catalog", 4, DATASET, db=missing, error="unable to open")
        self.assertFalse(missing.exists())
        self.assertEqual(self.db.read_bytes(), original_db)

    def test_legacy_layout_is_not_migrated(self):
        with closing(sqlite3.connect(self.db)) as connection:
            connection.executescript("""
                DROP TABLE rationale_outcomes;
                DROP TABLE rationale_grants;
                DROP TABLE rationale_reasons;
                DROP TABLE prepared_migrations;
                DROP TABLE activation_approvals;
                DROP TABLE ontology_releases;
                PRAGMA user_version = 1;
            """)
        before = self.db.read_bytes()
        graph = parse(self.export("catalog", 4))
        saved, = graph.subjects(RDF.type, CT.SavedRevision)
        self.assert_binding(graph, saved, "catalog", 4, V1["id"], V1["digest"])
        self.assertEqual(self.db.read_bytes(), before)

    def test_inconsistent_receipt_fails_without_emitting_a_graph(self):
        self.observe("catalog", 4, evidence="evidence-review")
        inconsistent = json.loads(self.request.read_text())
        inconsistent["change"]["evidence"] = None
        with closing(sqlite3.connect(self.db)) as connection, connection:
            connection.execute(
                "UPDATE receipts SET request = ? WHERE work = ? AND revision = ?",
                (json.dumps(inconsistent), "catalog", 5),
            )
        self.cli("export-prov", "catalog", 5, DATASET, error="receipt does not match saved revision")

    def test_large_revision_preserves_integer_value(self):
        revision = (1 << 53) + 1
        fixture = json.loads(FIXTURE.read_text())
        fixture.update(revision=revision, parent=revision - 1)
        self.request.write_text(json.dumps(fixture))
        large_db = self.db.with_name("large.db")
        self.cli("import", "catalog", self.request, db=large_db)
        graph = parse(self.cli("export-prov", "catalog", revision, DATASET, db=large_db))
        saved, = graph.subjects(RDF.type, CT.SavedRevision)
        self.assert_binding(graph, saved, "catalog", revision, V1["id"], V1["digest"])


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve()
    unittest.main(verbosity=2)
