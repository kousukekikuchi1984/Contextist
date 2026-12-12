use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::rationale::rationale_at;
use crate::store::{
    ObservationCommit, observation_commit, readable_database_version, required_read,
};
use crate::{Result, Snapshot, require};

pub(crate) const CT: &str = "https://github.com/kousukekikuchi1984/Contextist#";

/// Export a single saved revision under a caller-chosen, stable dataset identifier.
pub fn export_provenance(
    path: impl AsRef<Path>,
    work: &str,
    revision: i64,
    dataset: &str,
) -> Result<Value> {
    let mut connection = open_export(path, revision, dataset)?;
    let tx = connection.transaction()?;
    readable_database_version(&tx)?;
    let (head, snapshot) = required_read(&tx, work, Some(revision))?;

    let iri = |kind: &str, key: &str| resource_iri(dataset, work, kind, key);
    let revision_iri = iri("revision", &revision.to_string());
    let mut saved = revision_node(&revision_iri, work, &snapshot);
    saved["ctx:mappingVersion"] = json!(1);
    let mut graph = Vec::new();

    if let Some(ObservationCommit {
        parent,
        actor,
        id,
        evidence,
    }) = observation_commit(&tx, work, head, &snapshot)?
    {
        let parent_iri = iri("revision", &parent.revision.to_string());
        let activity_iri = iri("commit", &revision.to_string());
        let actor_iri = iri("actor", &actor);
        saved["prov:wasGeneratedBy"] = json!({ "@id": activity_iri });
        saved["prov:wasRevisionOf"] = json!({ "@id": parent_iri });
        graph.push(revision_node(&parent_iri, work, &parent));
        graph.push(json!({
            "@id": activity_iri,
            "@type": ["prov:Activity", "ctx:ObservationCommit"],
            "prov:used": { "@id": parent_iri },
            "prov:wasAssociatedWith": { "@id": actor_iri }
        }));
        graph.push(json!({ "@id": actor_iri, "@type": "prov:Agent" }));
        let mut observation = json!({
            "@id": iri("observation", &id),
            "@type": ["prov:Entity", "ctx:Observation"],
            "prov:wasGeneratedBy": { "@id": activity_iri }
        });
        if let Some(evidence) = evidence {
            let evidence_iri = iri("evidence", &evidence);
            observation["ctx:documentedBy"] = json!({ "@id": evidence_iri });
            graph.push(json!({ "@id": evidence_iri, "@type": "prov:Entity" }));
        }
        graph.push(observation);
    }
    graph.push(saved);
    tx.commit()?;
    Ok(json!({
        "@context": {
            "@version": 1.1,
            "ctx": CT,
            "prov": "http://www.w3.org/ns/prov#",
            "xsd": "http://www.w3.org/2001/XMLSchema#"
        },
        "@graph": graph
    }))
}

/// Export outcomes visible at a saved work revision and cite their original PROV-O evidence.
pub fn export_rationale(
    path: impl AsRef<Path>,
    work: &str,
    revision: i64,
    dataset: &str,
) -> Result<Value> {
    let mut connection = open_export(path, revision, dataset)?;
    let tx = connection.transaction()?;
    let rationale = rationale_at(&tx, work, revision)?;
    tx.commit()?;

    let iri = |kind: &str, key: &str| resource_iri(dataset, work, kind, key);
    let mut graph = Vec::new();
    let mut outcomes = Vec::new();
    let mut positions = BTreeMap::<&str, Vec<Value>>::new();
    let mut issues = BTreeSet::new();
    for outcome in &rationale.outcomes {
        let issue = iri("rationale-issue", &outcome.issue);
        let position = iri("rationale-position", &outcome.position);
        if issues.insert(&outcome.issue) {
            graph.push(
                json!({ "@id": issue, "@type": "ibis:Issue", "ctx:nativeId": outcome.issue }),
            );
        }
        positions
            .entry(&outcome.position)
            .or_default()
            .push(json!({ "@id": issue }));
        let reason = iri(
            "rationale-reason",
            &json!([outcome.issue, outcome.position, outcome.reason]).to_string(),
        );
        graph.push(json!({
            "@id": reason,
            "@type": "ctx:RationaleReason",
            "ctx:nativeId": outcome.reason,
            "ctx:issue": { "@id": issue },
            "rdfs:label": outcome.explanation
        }));
        let record = iri(
            "rationale-outcome",
            &json!([outcome.issue, outcome.position, outcome.revision]).to_string(),
        );
        outcomes.push(json!({ "@id": record }));
        graph.push(json!({
            "@id": record,
            "@type": "ctx:AlternativeOutcome",
            "ctx:issue": { "@id": issue },
            "ctx:alternative": { "@id": position },
            "ctx:status": outcome.status,
            "ctx:justifiedBy": { "@id": reason },
            "ctx:rationaleReviewerId": outcome.principal,
            "ctx:citesEvidence": { "@id": iri("evidence", &outcome.evidence) },
            "ctx:evidenceRevision": { "@id": iri("revision", &outcome.source_revision.to_string()) },
            "ctx:recordedAtRevision": { "@id": iri("revision", &outcome.revision.to_string()) }
        }));
    }
    for (position, issues) in positions {
        graph.push(json!({
            "@id": iri("rationale-position", position), "@type": "ibis:Position",
            "ctx:nativeId": position, "ibis:responds-to": issues
        }));
    }
    graph.push(json!({
        "@id": iri("rationale-snapshot", &revision.to_string()),
        "@type": "ctx:RationaleSnapshot",
        "ctx:aboutRevision": { "@id": iri("revision", &revision.to_string()) },
        "ctx:rationaleRevision": { "@value": revision.to_string(), "@type": "xsd:integer" },
        "ctx:releaseId": rationale.release.id,
        "ctx:releaseDigest": rationale.release.digest,
        "ctx:rationaleMappingVersion": 1,
        "ctx:includesOutcome": outcomes
    }));
    Ok(json!({
        "@context": {
            "@version": 1.1, "ctx": CT,
            "ibis": "https://vocab.methodandstructure.com/ibis#",
            "rdfs": "http://www.w3.org/2000/01/rdf-schema#",
            "xsd": "http://www.w3.org/2001/XMLSchema#"
        },
        "@graph": graph
    }))
}

fn open_export(path: impl AsRef<Path>, revision: i64, dataset: &str) -> Result<Connection> {
    require(revision > 0, || "revision must be positive".into())?;
    require(!dataset.trim().is_empty(), || {
        "dataset identifier must not be empty".into()
    })?;
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

fn revision_node(iri: &str, work: &str, snapshot: &Snapshot) -> Value {
    json!({
        "@id": iri,
        "@type": ["prov:Entity", "ctx:SavedRevision"],
        "ctx:work": work,
        "ctx:revision": { "@value": snapshot.revision.to_string(), "@type": "xsd:integer" },
        "ctx:releaseId": snapshot.release.id,
        "ctx:releaseDigest": snapshot.release.digest
    })
}

pub(crate) fn resource_iri(dataset: &str, work: &str, kind: &str, key: &str) -> String {
    let input = json!(["contextist:provenance:v1", dataset, work, kind, key]);
    let digest = Sha256::digest(input.to_string());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    // RFC 9562 version 8 UUID with 122 bits from the scoped SHA-256 digest.
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = format!("{:032x}", u128::from_be_bytes(bytes));
    format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}
