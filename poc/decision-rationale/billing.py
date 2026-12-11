"""Exercise question-scoped rationale updates without changing the native store."""

from copy import deepcopy
from dataclasses import dataclass
from uuid import UUID, uuid5

from export import jsonld, outcome_node, ref, source_evidence


@dataclass(frozen=True)
class Outcome:
    status: str
    reason: str
    reviewer: str
    revision: int


class BillingRationale:
    """Append-only in-memory rationale snapshots anchored to one native revision."""

    def __init__(self, fixture, provenance, native):
        self._saved, self._evidence = source_evidence(provenance, fixture, native)
        self._namespace = UUID(self._saved.removeprefix("urn:uuid:"))
        self._position = deepcopy(fixture["position"])
        self._issues = {issue["id"]: deepcopy(issue) for issue in fixture["issues"]}
        initial = {
            key: Outcome(**issue["initial"], reviewer=issue["authorized_reviewer"], revision=1)
            for key, issue in self._issues.items()
        }
        self._history = [initial]

    def update(self, *, expected_revision, principal, issue, status, reason, evidence):
        policy = self._issues[issue]
        if principal != policy["authorized_reviewer"]:
            raise PermissionError("principal cannot update this issue")
        if expected_revision != len(self._history):
            raise ValueError("stale rationale revision")
        if evidence != self._evidence:
            raise ValueError("evidence must come from the bound work revision")
        if status not in {"accepted", "rejected"} or reason not in {
            argument["id"] for argument in policy["arguments"]
        }:
            raise ValueError("outcome requires a valid status and a reason from this issue")

        revision = expected_revision + 1
        self._history.append({
            **self._history[-1],
            issue: Outcome(status, reason, principal, revision),
        })
        return revision

    def _iri(self, kind, key):
        return uuid5(self._namespace, f"billing-rationale-v1/{kind}/{key}").urn

    def read(self, revision):
        if not 1 <= revision <= len(self._history):
            raise ValueError("unknown rationale revision")
        position = self._iri("position", self._position["id"])
        graph = [{
            "@id": position, "@type": "ibis:Position", "rdfs:label": self._position["label"],
            "ibis:responds-to": [ref(self._iri("issue", key)) for key in self._issues],
        }]
        outcomes = []
        for key, policy in self._issues.items():
            issue = self._iri("issue", key)
            graph.append({
                "@id": issue, "@type": "ibis:Issue", "rdfs:label": policy["label"],
                "ctx:aboutRevision": ref(self._saved),
            })
            for argument in policy["arguments"]:
                graph.append({
                    "@id": self._iri("argument", f"{key}/{argument['id']}"),
                    "@type": "ibis:Argument", "rdfs:label": argument["claim"],
                    f"ibis:{argument['stance']}": ref(position),
                    "ctx:issue": ref(issue), "ctx:citesEvidence": ref(self._evidence),
                })
            outcome = self._history[revision - 1][key]
            outcome_iri = self._iri(
                "outcome", f"{key}/{self._position['id']}/{outcome.revision}"
            )
            node = outcome_node(
                outcome_iri, issue, position, outcome.status,
                [self._iri("argument", f"{key}/{outcome.reason}")],
            )
            node["ctx:rationaleReviewerId"] = outcome.reviewer
            graph.append(node)
            outcomes.append(ref(outcome_iri))
        graph.append({
            "@id": self._iri("snapshot", revision), "@type": "ctx:RationaleSnapshot",
            "ctx:rationaleRevision": revision,
            "ctx:aboutRevision": ref(self._saved),
            "ctx:includesOutcome": outcomes,
        })
        return jsonld(graph)
