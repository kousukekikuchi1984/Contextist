"""Project the catalog fixture against a saved Contextist PROV-O export."""

import argparse
import json
from pathlib import Path
from uuid import UUID, uuid5

HERE = Path(__file__).resolve().parent
CATALOG = HERE / "catalog.json"
NATIVE = HERE.parent / "open-ontology/fixtures/context-v1.json"
CT = "https://github.com/kousukekikuchi1984/Contextist#"
IBIS = "https://vocab.methodandstructure.com/ibis#"
PROV = "http://www.w3.org/ns/prov#"


def load_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def ref(iri):
    return {"@id": iri}


def outcome_node(iri, issue, position, status, reasons):
    return {
        "@id": iri, "@type": "ctx:AlternativeOutcome",
        "ctx:issue": ref(issue), "ctx:alternative": ref(position),
        "ctx:status": status, "ctx:justifiedBy": [ref(reason) for reason in reasons],
    }


def jsonld(graph):
    return {
        "@context": {
            "@version": 1.1, "ctx": CT, "ibis": IBIS,
            "rdfs": "http://www.w3.org/2000/01/rdf-schema#",
        },
        "@graph": graph,
    }


def source_evidence(document, fixture, native):
    context = document.get("@context", {})
    if not isinstance(context, dict) or context.get("ctx") != CT or context.get("prov") != PROV:
        raise ValueError("expected a Contextist PROV-O export")
    graph = document["@graph"]
    selected = [node for node in graph if node.get("ctx:mappingVersion") == 1]
    if len(selected) != 1:
        raise ValueError("expected one selected observation revision in the export")
    saved, = selected
    if (
        saved.get("ctx:work") != fixture["work"]
        or saved.get("ctx:revision", {}).get("@value") != str(fixture["revision"])
        or saved.get("ctx:releaseId") != native["release"]["id"]
        or saved.get("ctx:releaseDigest") != native["release"]["digest"]
    ):
        raise ValueError("PROV-O work, revision or release does not match the rationale fixture")
    commit = saved.get("prov:wasGeneratedBy")
    observations = [
        node for node in graph
        if "ctx:Observation" in node.get("@type", []) and node.get("prov:wasGeneratedBy") == commit
    ]
    if not commit or len(observations) != 1:
        raise ValueError("expected one observation from the selected saved commit")
    evidence = observations[0].get("ctx:documentedBy", {}).get("@id")
    if not evidence or not any(
        node.get("@id") == evidence and node.get("@type") == "prov:Entity" for node in graph
    ):
        raise ValueError("evidence IRI does not resolve in the selected PROV-O export")
    return saved["@id"], evidence


def recorded_authorizer(native, work, decision, proposal):
    entities = {entity["id"]: entity for entity in native["entities"]}
    for name, kind in ((decision, "Decision"), (proposal, "Proposal")):
        entity = entities.get(name, {})
        if entity.get("type") != kind or entity["fields"].get(f":{kind.lower()}/work") != work:
            raise ValueError("decision and proposal must belong to the native work")
    links = [link for link in native["links"] if link["from"] == decision]
    authorizers = [link["to"] for link in links if link["type"] == "authorized-by"]
    if (
        {"type": "confirms", "from": decision, "to": proposal} not in links
        or len(authorizers) != 1
        or entities.get(authorizers[0], {}).get("type") != "Actor"
    ):
        raise ValueError("expected a native confirmation and recorded authorizer")
    return authorizers[0]


def project(fixture, document, native, *, ibis_only=False):
    saved, evidence = source_evidence(document, fixture, native)
    namespace = UUID(saved.removeprefix("urn:uuid:"))

    def iri(kind, key):
        return uuid5(namespace, f"catalog-rationale-v1/{kind}/{key}").urn

    issue = iri("issue", "preview-scope")
    graph = [{
        "@id": issue, "@type": "ibis:Issue",
        "rdfs:label": fixture["issue"], "ctx:aboutRevision": ref(saved),
    }]
    for alternative in fixture["alternatives"]:
        key = alternative["id"]
        position = iri("position", key)
        graph.append({
            "@id": position, "@type": "ibis:Position",
            "rdfs:label": alternative["label"], "ibis:responds-to": ref(issue),
        })
        arguments = {}
        for argument in alternative["arguments"]:
            argument_id = argument["id"]
            argument_iri = iri("argument", argument_id)
            arguments[argument_id] = argument_iri
            node = {
                "@id": argument_iri, "@type": "ibis:Argument", "rdfs:label": argument["claim"],
                f"ibis:{argument['stance']}": ref(position),
            }
            if argument.get("cites_review"):
                node["ctx:citesEvidence"] = ref(evidence)
            graph.append(node)

        outcome = alternative.get("outcome")
        if ibis_only or outcome is None:
            continue
        status = outcome["status"]
        if status not in {"accepted", "rejected"}:
            raise ValueError(f"invalid outcome for {key}")
        reasons = outcome.get("justified_by", [])
        if not reasons or any(reason not in arguments for reason in reasons):
            raise ValueError(f"outcome for {key} requires a reason from that alternative")
        node = outcome_node(
            iri("outcome", key), issue, position, status, [arguments[reason] for reason in reasons]
        )
        if decision := outcome.get("recorded_decision"):
            if status != "accepted":
                raise ValueError("native confirmation requires an accepted outcome")
            proposal = outcome["recorded_proposal"]
            authorizer = recorded_authorizer(native, fixture["work"], decision, proposal)
            decision_iri = iri("native-decision", decision)
            graph.append({
                "@id": decision_iri, "@type": "ctx:RecordedDecision",
                "ctx:nativeDecisionId": decision, "ctx:nativeProposalId": proposal,
                "ctx:recordedAuthorizerId": authorizer, "ctx:nativeRevision": native["revision"],
            })
            node["ctx:recordedDecision"] = ref(decision_iri)
        graph.append(node)

    return jsonld(graph)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("provenance", type=Path, help="saved catalog revision 5 as PROV-O JSON-LD")
    parser.add_argument("--ibis-only", action="store_true", help="omit the local outcome records")
    args = parser.parse_args()
    try:
        result = project(load_json(CATALOG), load_json(args.provenance), load_json(NATIVE),
                         ibis_only=args.ibis_only)
    except (OSError, KeyError, ValueError) as error:
        parser.exit(1, f"{error}\n")
    print(json.dumps(result, ensure_ascii=False, indent=2))
