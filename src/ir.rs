use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::query::{Clause, Plan, render};
use crate::{Binding, Error, Result, Snapshot, require};

#[derive(Deserialize)]
struct ArtifactHeader {
    kind: String,
    name: String,
    version: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ontology {
    query_types: Vec<NamedQuery>,
}

#[derive(Deserialize)]
struct NamedQuery {
    kind: String,
    name: String,
    query: Query,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Query {
    find: Vec<String>,
    #[serde(rename = "where")]
    clauses: Vec<Vec<Value>>,
    #[serde(default)]
    order_by: Vec<Sort>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sort {
    variable: String,
    direction: Direction,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Asc,
    Desc,
}

fn pattern(values: &[Value]) -> Result<[String; 3]> {
    let terms: Vec<_> = values
        .iter()
        .map(|value| value.as_str().map(str::to_owned))
        .collect::<Option<_>>()
        .ok_or_else(|| Error::Invalid("IR pattern must contain string terms".into()))?;
    let [entity, attribute, value]: [String; 3] = terms
        .try_into()
        .map_err(|_| Error::Invalid("IR pattern must have three terms".into()))?;
    require(attribute.starts_with(':'), || {
        "IR pattern requires a literal attribute".into()
    })?;
    Ok([entity, attribute, value])
}

fn lower(query: Query) -> Result<Plan> {
    require(
        !query.find.is_empty() && query.find.iter().all(|var| var.starts_with('?')),
        || "IR projections must contain variables".into(),
    )?;
    let mut clauses = Vec::new();
    for clause in &query.clauses {
        if clause.first().and_then(Value::as_str) == Some("not") {
            require(clause.len() > 1, || "IR negation needs a pattern".into())?;
            let patterns = clause[1..]
                .iter()
                .map(|inner| {
                    let values = inner
                        .as_array()
                        .ok_or_else(|| Error::Invalid("IR negation requires patterns".into()))?;
                    pattern(values)
                })
                .collect::<Result<_>>()?;
            clauses.push(Clause::Not(patterns));
        } else {
            clauses.push(Clause::Match(pattern(clause)?));
        }
    }
    let mut order = Vec::new();
    for sort in query.order_by {
        require(query.find.contains(&sort.variable), || {
            "IR ordering requires a projected variable".into()
        })?;
        order.push((sort.variable, matches!(sort.direction, Direction::Desc)));
    }
    Ok(Plan {
        find: query.find,
        clauses,
        order,
    })
}

pub(crate) fn verify_artifact(binding: &Binding, bytes: &[u8]) -> Result<()> {
    let digest = format!("sha256:{:x}", Sha256::digest(bytes));
    require(binding.digest == digest, || {
        "IR bytes do not match the release digest".into()
    })?;
    let header: ArtifactHeader = serde_json::from_slice(bytes)?;
    require(
        header.kind == "ontology"
            && header.name == "contextist"
            && !header.version.is_empty()
            && format!("{}@{}", header.name, header.version) == binding.id,
        || "IR version does not match the release ID".into(),
    )
}

/// Experimental query-only adapter for the two pinned Open Ontology releases.
pub fn handoff_from_ir(snapshot: &Snapshot, work: &str, bytes: &[u8]) -> Result<Value> {
    verify_artifact(&snapshot.release, bytes)?;
    let ir: Ontology = serde_json::from_slice(bytes)?;
    let mut plans = BTreeMap::new();
    for declaration in ir.query_types {
        require(declaration.kind == "query-type", || {
            "invalid IR query declaration".into()
        })?;
        let plan = lower(declaration.query)?;
        require(plans.insert(declaration.name, plan).is_none(), || {
            "duplicate IR query".into()
        })?;
    }
    render(snapshot, work, Some(&plans))
}
