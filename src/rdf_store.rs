use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Write},
    path::Path,
};

use oxigraph::{
    io::RdfFormat,
    model::{
        GraphName, Literal, NamedNode, NamedOrBlankNode, Quad, Term,
        vocab::{rdf, xsd},
    },
    store::Store as GraphStore,
};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Map, Value, json};

use crate::{
    Error, Head, ReadStore, Result, Snapshot,
    provenance::{CT, resource_iri},
    require,
    store::{readable_database_version, required_read},
};

const MANIFEST: &str = "urn:contextist:rdf-store:v1";

pub struct RdfReader {
    graph: GraphStore,
    dataset: String,
}

impl RdfReader {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_reader(File::open(path)?)
    }

    pub fn from_reader(input: impl Read) -> Result<Self> {
        let graph = GraphStore::new().map_err(graph_error)?;
        graph
            .load_from_reader(RdfFormat::NQuads, input)
            .map_err(graph_error)?;
        let dataset =
            string(property(&graph, &node(MANIFEST), "dataset")?.ok_or_else(invalid_graph)?)?;
        require(!dataset.trim().is_empty(), || {
            "empty RDF dataset identifier".into()
        })?;
        Ok(Self { graph, dataset })
    }

    fn read_snapshot(&self, work: &str, graph_name: &NamedNode) -> Result<Value> {
        let mut entities = BTreeMap::<String, EntityRecord>::new();
        let mut links = Vec::new();
        for quad in self
            .graph
            .quads_for_pattern(None, None, None, Some(graph_name.into()))
        {
            let quad = quad.map_err(graph_error)?;
            let NamedOrBlankNode::NamedNode(subject) = quad.subject else {
                return Err(invalid_graph());
            };
            let subject = subject.into_string();
            if quad.predicate.as_ref() == rdf::TYPE {
                let kind = named(quad.object)?;
                let kind = kind.as_str().strip_prefix(CT).ok_or_else(invalid_graph)?;
                let record = entities.entry(subject).or_default();
                if record.kind.replace(kind.into()).is_some() {
                    return Err(invalid_graph());
                }
            } else {
                let predicate = quad
                    .predicate
                    .as_str()
                    .strip_prefix(CT)
                    .ok_or_else(invalid_graph)?;
                match quad.object {
                    Term::NamedNode(target) => {
                        links.push((subject, predicate.to_owned(), target.into_string()))
                    }
                    Term::Literal(literal) => {
                        let record = entities.entry(subject).or_default();
                        if predicate == "nativeId" {
                            let id = string(literal.into())?;
                            if record.id.replace(id).is_some() {
                                return Err(invalid_graph());
                            }
                        } else {
                            let value = if literal.datatype() == xsd::INTEGER {
                                json!(integer(literal.into())?)
                            } else {
                                json!(string(literal.into())?)
                            };
                            if record
                                .fields
                                .insert(format!(":{predicate}"), value)
                                .is_some()
                            {
                                return Err(invalid_graph());
                            }
                        }
                    }
                    _ => return Err(invalid_graph()),
                }
            }
        }
        let resolve_id = |iri: &str| {
            entities
                .get(iri)
                .and_then(|entity| entity.id.as_deref())
                .ok_or_else(invalid_graph)
        };
        let links = links
            .into_iter()
            .map(|(from, relation, to)| {
                Ok(json!({"type": relation, "from": resolve_id(&from)?, "to": resolve_id(&to)?}))
            })
            .collect::<Result<Vec<_>>>()?;
        let entities = entities
            .into_iter()
            .map(|(iri, entity)| {
                let id = entity.id.ok_or_else(invalid_graph)?;
                let kind = entity.kind.ok_or_else(invalid_graph)?;
                if iri != entity_node(&self.dataset, work, &kind, &id).as_str() {
                    return Err(invalid_graph());
                }
                Ok(json!({"id": id, "type": kind, "fields": entity.fields}))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(json!({"entities": entities, "links": links}))
    }
}

#[derive(Default)]
struct EntityRecord {
    id: Option<String>,
    kind: Option<String>,
    fields: Map<String, Value>,
}

impl ReadStore for RdfReader {
    fn read(&self, work: &str, revision: Option<i64>) -> Result<(Head, Snapshot)> {
        let missing = || Error::NotFound {
            work: work.into(),
            revision,
        };
        let work_node = resource(&self.dataset, work, "work", work);
        let Some(current) = property(&self.graph, &work_node, "head")? else {
            return Err(missing());
        };
        let selected = match revision {
            Some(revision) => resource(&self.dataset, work, "revision", &revision.to_string()),
            None => named(current)?,
        };
        let Some(saved_work) = property(&self.graph, &selected, "work")? else {
            return Err(missing());
        };
        let field = |key| property(&self.graph, &selected, key)?.ok_or_else(invalid_graph);
        let saved_revision = integer(field("revision")?)?;
        if string(saved_work)? != work
            || saved_revision <= 0
            || selected != resource(&self.dataset, work, "revision", &saved_revision.to_string())
        {
            return Err(invalid_graph());
        }
        let generation = integer(field("generation")?)?;
        if generation <= 0 {
            return Err(invalid_graph());
        }
        let mut snapshot = self.read_snapshot(work, &selected)?;
        snapshot["revision"] = json!(saved_revision);
        snapshot["parent"] = json!(integer(field("parentRevision")?)?);
        snapshot["release"] = json!({
            "id": string(field("releaseId")?)?, "digest": string(field("releaseDigest")?)?,
        });
        let snapshot: Snapshot = serde_json::from_value(snapshot).map_err(graph_error)?;
        snapshot.validate_work(work).map_err(graph_error)?;
        Ok((
            Head {
                revision: saved_revision,
                generation,
            },
            snapshot,
        ))
    }
}

/// Export a consistent SQLite read snapshot as a versioned Contextist RDF dataset.
pub fn export_rdf(path: &Path, dataset: &str, output: impl Write) -> Result<()> {
    require(!dataset.trim().is_empty(), || {
        "dataset identifier must not be empty".into()
    })?;
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let transaction = db.transaction()?;
    readable_database_version(&transaction)?;
    let graph = GraphStore::new().map_err(graph_error)?;
    put(
        &graph,
        &node(MANIFEST),
        "dataset",
        Literal::new_simple_literal(dataset),
        &GraphName::DefaultGraph,
    )?;
    {
        let mut statement = transaction.prepare(
            "SELECT work, revisions.revision, work_heads.revision
             FROM revisions JOIN work_heads USING(work)
             ORDER BY work, revisions.revision",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let work: String = row.get(0)?;
            let revision: i64 = row.get(1)?;
            let current: i64 = row.get(2)?;
            let (head, snapshot) = required_read(&transaction, &work, Some(revision))?;
            write_snapshot(&graph, dataset, &work, head, &snapshot, revision == current)?;
        }
    }
    transaction.commit()?;
    graph
        .dump_to_writer(RdfFormat::NQuads, output)
        .map_err(graph_error)?;
    Ok(())
}

fn write_snapshot(
    graph: &GraphStore,
    dataset: &str,
    work: &str,
    head: Head,
    snapshot: &Snapshot,
    current: bool,
) -> Result<()> {
    let revision = resource(dataset, work, "revision", &head.revision.to_string());
    let work_node = resource(dataset, work, "work", work);
    let default = GraphName::DefaultGraph;
    if current {
        put(graph, &work_node, "head", revision.clone(), &default)?;
    }
    graph
        .insert(&Quad::new(
            revision.clone(),
            rdf::TYPE,
            term("SavedRevision"),
            default.clone(),
        ))
        .map_err(graph_error)?;
    put(
        graph,
        &revision,
        "work",
        Literal::new_simple_literal(work),
        &default,
    )?;
    put(
        graph,
        &revision,
        "revision",
        Literal::from(head.revision),
        &default,
    )?;
    put(
        graph,
        &revision,
        "generation",
        Literal::from(head.generation),
        &default,
    )?;
    put(
        graph,
        &revision,
        "parentRevision",
        Literal::from(snapshot.parent),
        &default,
    )?;
    put(
        graph,
        &revision,
        "releaseId",
        Literal::new_simple_literal(&snapshot.release.id),
        &default,
    )?;
    put(
        graph,
        &revision,
        "releaseDigest",
        Literal::new_simple_literal(&snapshot.release.digest),
        &default,
    )?;

    let named_graph = GraphName::NamedNode(revision);
    let snapshot = serde_json::to_value(snapshot)?;
    let mut names = BTreeMap::new();
    for entity in snapshot["entities"].as_array().ok_or_else(invalid_graph)? {
        let id = entity["id"].as_str().ok_or_else(invalid_graph)?;
        let kind = entity["type"].as_str().ok_or_else(invalid_graph)?;
        let subject = entity_node(dataset, work, kind, id);
        graph
            .insert(&Quad::new(
                subject.clone(),
                rdf::TYPE,
                term(kind),
                named_graph.clone(),
            ))
            .map_err(graph_error)?;
        put(
            graph,
            &subject,
            "nativeId",
            Literal::new_simple_literal(id),
            &named_graph,
        )?;
        for (key, value) in entity["fields"].as_object().ok_or_else(invalid_graph)? {
            let key = key.strip_prefix(':').ok_or_else(invalid_graph)?;
            let literal = match (value.as_str(), value.as_i64()) {
                (Some(text), _) => Literal::new_simple_literal(text),
                (_, Some(number)) => Literal::from(number),
                _ => return Err(invalid_graph()),
            };
            put(graph, &subject, key, literal, &named_graph)?;
        }
        names.insert(id, subject);
    }
    for link in snapshot["links"].as_array().ok_or_else(invalid_graph)? {
        let resolve = |field: &str| {
            link[field]
                .as_str()
                .and_then(|id| names.get(id))
                .ok_or_else(invalid_graph)
        };
        let predicate = link["type"].as_str().ok_or_else(invalid_graph)?;
        put(
            graph,
            resolve("from")?,
            predicate,
            resolve("to")?.clone(),
            &named_graph,
        )?;
    }
    Ok(())
}

fn entity_node(dataset: &str, work: &str, kind: &str, id: &str) -> NamedNode {
    let kind = match kind {
        "Work" => "work",
        "Evidence" => "evidence",
        _ => "entity",
    };
    resource(dataset, work, kind, id)
}

fn resource(dataset: &str, work: &str, kind: &str, id: &str) -> NamedNode {
    node(&resource_iri(dataset, work, kind, id))
}

fn node(iri: &str) -> NamedNode {
    NamedNode::new_unchecked(iri)
}

fn term(name: &str) -> NamedNode {
    node(&format!("{CT}{name}"))
}

fn put(
    graph: &GraphStore,
    subject: &NamedNode,
    predicate: &str,
    object: impl Into<Term>,
    name: &GraphName,
) -> Result<()> {
    graph
        .insert(&Quad::new(
            subject.clone(),
            term(predicate),
            object,
            name.clone(),
        ))
        .map_err(graph_error)
}

fn property(graph: &GraphStore, subject: &NamedNode, predicate: &str) -> Result<Option<Term>> {
    let predicate = term(predicate);
    let mut found = graph.quads_for_pattern(
        Some(subject.into()),
        Some(predicate.as_ref()),
        None,
        Some(oxigraph::model::GraphNameRef::DefaultGraph),
    );
    let value = found
        .next()
        .transpose()
        .map_err(graph_error)?
        .map(|quad| quad.object);
    if found.next().is_some() {
        return Err(invalid_graph());
    }
    Ok(value)
}

fn named(value: Term) -> Result<NamedNode> {
    match value {
        Term::NamedNode(node) => Ok(node),
        _ => Err(invalid_graph()),
    }
}

fn string(value: Term) -> Result<String> {
    match value {
        Term::Literal(literal) if literal.datatype() == xsd::STRING => Ok(literal.value().into()),
        _ => Err(invalid_graph()),
    }
}

fn integer(value: Term) -> Result<i64> {
    match value {
        Term::Literal(literal) if literal.datatype() == xsd::INTEGER => {
            literal.value().parse().map_err(graph_error)
        }
        _ => Err(invalid_graph()),
    }
}

fn invalid_graph() -> Error {
    Error::Invalid("invalid Contextist RDF dataset".into())
}

fn graph_error(_: impl std::error::Error) -> Error {
    invalid_graph()
}
