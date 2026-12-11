"""Query the billing snapshots and their native provenance with RDFLib."""

import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

from rdflib import Graph, Literal, Namespace, RDF
from rdflib.namespace import PROV

from billing import BillingRationale
from export import CT, HERE, IBIS, NATIVE, load_json

CTX = Namespace(CT)
BIS = Namespace(IBIS)
QUERY = """
SELECT ?revision ?issue ?position ?outcome ?status ?reason ?evidence ?reviewer WHERE {
  ?snapshot a ctx:RationaleSnapshot ; ctx:rationaleRevision ?revision ;
    ctx:aboutRevision ?saved ; ctx:includesOutcome ?outcome .
  ?outcome a ctx:AlternativeOutcome ; ctx:issue ?issue ;
    ctx:alternative ?position ; ctx:status ?status ;
    ctx:justifiedBy ?reason ; ctx:rationaleReviewerId ?reviewer .
  ?position a ibis:Position ; ibis:responds-to ?issue .
  ?issue a ibis:Issue ; ctx:aboutRevision ?saved .
  ?reason a ibis:Argument ; ctx:issue ?issue ; ctx:citesEvidence ?evidence .
  ?saved a ctx:SavedRevision ; ctx:work "billing" ; prov:wasGeneratedBy ?commit .
  ?observation a ctx:Observation ; prov:wasGeneratedBy ?commit ;
    ctx:documentedBy ?evidence .
  ?evidence a prov:Entity .
}
"""


def parse(data):
    return Graph().parse(data=json.dumps(data), format="json-ld", version=1.1)


def query(graph, revision):
    return list(graph.query(
        QUERY, initNs={"ctx": CTX, "ibis": BIS, "prov": PROV},
        initBindings={"revision": Literal(revision)},
    ))


class BillingTest(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(TemporaryDirectory(prefix="contextist-billing-")))
        self.db = self.root / "context.db"
        self.fixture = load_json(HERE / "billing.json")
        self.native = load_json(NATIVE)
        self.native["entities"].append(self.fixture["native_evidence"])
        self.cli("import", "billing", self.write("billing-native.json", self.native))
        self.cli("commit", "billing", self.write("billing-request.json", self.fixture["observation_request"]))
        self.cli("import", "catalog", NATIVE)
        self.cli("commit", "catalog", HERE / "observe-review.json")
        self.db_before = self.db.read_bytes()
        self.source = self.export("billing")
        self.provenance = parse(self.source)
        self.evidence, = self.provenance.objects(None, CTX.documentedBy)
        self.update = dict(self.fixture["update"], evidence=str(self.evidence))
        self.history = BillingRationale(self.fixture, self.source, self.native)

    def write(self, filename, data):
        path = self.root / filename
        path.write_text(json.dumps(data), encoding="utf-8")
        return path

    def cli(self, command, *args):
        return subprocess.run(
            [BINARY, command, str(self.db), *map(str, args)], check=True, capture_output=True
        ).stdout

    def export(self, work):
        return json.loads(self.cli("export-prov", work, 5, "billing-rationale-poc"))

    def assert_rejected(self, error, message, **override):
        before = self.history.read(1)
        with self.assertRaisesRegex(error, message):
            self.history.update(**(self.update | override))
        self.assertEqual(self.history.read(1), before)
        with self.assertRaisesRegex(ValueError, "unknown rationale revision"):
            self.history.read(2)

    def test_one_position_has_two_issue_scoped_outcomes(self):
        rationale = parse(self.history.read(1))
        rows = query(rationale + self.provenance, 1)
        self.assertEqual(len(rows), 2)
        self.assertEqual(len(set(rationale.subjects(RDF.type, BIS.Position))), 1)
        self.assertEqual(len({row.position for row in rows}), 1)
        self.assertEqual(len({row.issue for row in rows}), 2)
        self.assertEqual(len({row.reason for row in rows}), 2)
        self.assertEqual({row.evidence for row in rows}, {self.evidence})
        self.assertEqual(
            {(str(row.reviewer), str(row.status)) for row in rows},
            {("billing-review-lead", "accepted"), ("billing-close-lead", "rejected")},
        )

    def test_authorized_update_replays_both_revisions_and_preserves_the_other_issue(self):
        initial = self.history.read(1)
        self.assertEqual(self.history.update(**self.update), 2)
        revised = self.history.read(2)
        combined = parse(initial) + parse(revised) + self.provenance
        before = {str(row.reviewer): row for row in query(combined, 1)}
        after = {str(row.reviewer): row for row in query(combined, 2)}
        self.assertEqual(set(before), set(after))
        self.assertEqual(len(after), 2)
        review_before, review_after = before["billing-review-lead"], after["billing-review-lead"]
        self.assertEqual(str(review_before.status), "accepted")
        self.assertEqual(str(review_after.status), "rejected")
        self.assertEqual(review_before.position, review_after.position)
        self.assertNotEqual(review_before.outcome, review_after.outcome)
        self.assertNotEqual(review_before.reason, review_after.reason)
        self.assertEqual(before["billing-close-lead"][1:], after["billing-close-lead"][1:])
        self.assertEqual(self.history.read(1), initial)

        recorded_update = self.write("accepted-update.json", self.update)
        fresh = BillingRationale(self.fixture, self.export("billing"), self.native)
        self.assertEqual(fresh.update(**load_json(recorded_update)), 2)
        for revision, expected in ((1, initial), (2, revised)):
            self.assertEqual(json.dumps(fresh.read(revision)), json.dumps(expected))
        self.assertEqual(self.db.read_bytes(), self.db_before)

    def test_observer_and_other_issue_reviewer_cannot_update(self):
        for principal in ("billing-agent", "billing-close-lead"):
            with self.subTest(principal=principal):
                self.assert_rejected(PermissionError, "cannot update this issue", principal=principal)

    def test_stale_update_leaves_both_snapshots_intact(self):
        initial = self.history.read(1)
        self.history.update(**self.update)
        revised = self.history.read(2)
        with self.assertRaisesRegex(ValueError, "stale rationale revision"):
            self.history.update(**(self.update | {"status": "accepted"}))
        self.assertEqual(self.history.read(1), initial)
        self.assertEqual(self.history.read(2), revised)
        with self.assertRaisesRegex(ValueError, "unknown rationale revision"):
            self.history.read(3)

    def test_catalog_evidence_cannot_justify_a_billing_update(self):
        catalog = self.export("catalog")
        foreign, = parse(catalog).objects(None, CTX.documentedBy)
        self.assertNotEqual(foreign, self.evidence)
        self.assert_rejected(ValueError, "bound work revision", evidence=str(foreign))
        with self.assertRaisesRegex(ValueError, "work, revision or release"):
            BillingRationale(self.fixture, catalog, self.native)

    def test_reason_must_belong_to_the_updated_issue(self):
        self.assert_rejected(ValueError, "reason from this issue", reason="partial-ledger")


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve()
    unittest.main(verbosity=2)
