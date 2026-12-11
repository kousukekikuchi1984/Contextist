use std::path::Path;

use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{Change, Request, Result, Snapshot, require, store::required_read};

const CT: &str = "https://github.com/kousukekikuchi1984/Contextist#";

/// Export a single saved revision under a caller-chosen, stable dataset identifier.
pub fn export_provenance(
    path: impl AsRef<Path>,
    work: &str,
    revision: i64,
    dataset: &str,
) -> Result<Value> {
    require(revision > 0, || "revision must be positive".into())?;
    require(!dataset.trim().is_empty(), || {
        "dataset identifier must not be empty".into()
    })?;
    let mut connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let tx = connection.transaction()?;
    let version: i64 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    require(matches!(version, 1 | 2), || {
        "unsupported Contextist database version for export".into()
    })?;
    let (head, snapshot) = required_read(&tx, work, Some(revision))?;
    let request = {
        let mut query =
            tx.prepare("SELECT request FROM receipts WHERE work = ?1 AND revision = ?2 LIMIT 2")?;
        let mut rows = query.query(params![work, revision])?;
        let request = rows
            .next()?
            .map(|row| row.get::<_, String>(0))
            .transpose()?;
        require(rows.next()?.is_none(), || {
            "multiple receipts for saved revision".into()
        })?;
        request
            .map(|request| serde_json::from_str::<Request>(&request))
            .transpose()?
    };

    let iri = |kind: &str, key: &str| resource_iri(dataset, work, kind, key);
    let revision_iri = iri("revision", &revision.to_string());
    let mut saved = revision_node(&revision_iri, work, &snapshot);
    saved["ctx:mappingVersion"] = json!(1);
    let mut graph = Vec::new();

    if let Some(Request {
        expected,
        actor,
        change: Change::RecordObservation { id, evidence, .. },
        ..
    }) = request
    {
        require(
            expected.revision == snapshot.parent
                && expected.generation == head.generation
                && snapshot.has_recorded_observation(&id, evidence.as_deref()),
            || "observation receipt does not match saved revision".into(),
        )?;
        let (parent_head, parent) = required_read(&tx, work, Some(expected.revision))?;
        require(parent_head == expected, || {
            "observation receipt does not match parent head".into()
        })?;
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

fn resource_iri(dataset: &str, work: &str, kind: &str, key: &str) -> String {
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
