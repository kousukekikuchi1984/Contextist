use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

use rusqlite::ErrorCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Change, Error, Head, Request, Store, handoff};

const PROTOCOL: u32 = 1;
const DEFAULT_ROWS: usize = 20;
const MAX_ROWS: usize = 100;
const MAX_ROW_BYTES: usize = 32 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Read,
    Initialize,
    Plan,
    Update,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentPolicy {
    pub principal: String,
    pub work: BTreeMap<String, Vec<Capability>>,
}

impl AgentPolicy {
    pub fn load(path: &Path) -> crate::Result<Self> {
        let policy: Self = serde_json::from_reader(File::open(path)?)?;
        crate::require(!policy.principal.trim().is_empty(), || {
            "a policy principal is required".into()
        })?;
        Ok(policy)
    }

    fn authorize(&self, work: &str, capability: Capability) -> AgentResult<()> {
        if self.work.get(work).is_some_and(|permissions| {
            permissions.contains(&Capability::Read) && permissions.contains(&capability)
        }) {
            return Ok(());
        }
        Err(AgentError::Forbidden)
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentOperation {
    ListWork,
    Initialize {
        work: String,
        title: String,
        command_id: String,
    },
    Read {
        work: String,
        revision: Option<i64>,
        supplemental_limit: Option<usize>,
    },
    ReadEvidence {
        work: String,
        id: String,
        revision: Option<i64>,
    },
    Commit {
        work: String,
        expected: Head,
        command_id: String,
        change: Change,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    protocol: u32,
    operation: AgentOperation,
}

enum AgentError {
    InvalidRequest,
    InvalidPolicy,
    Forbidden,
    EvidenceNotFound,
    Core(Error),
}

type AgentResult<T> = std::result::Result<T, AgentError>;

impl From<Error> for AgentError {
    fn from(error: Error) -> Self {
        Self::Core(error)
    }
}

impl From<serde_json::Error> for AgentError {
    fn from(error: serde_json::Error) -> Self {
        Self::Core(Error::Json(error))
    }
}

/// Serve one request. The deployment supplies a fixed, trusted database and policy path.
pub fn agent_response(database: &Path, policy: &Path, input: impl Read) -> (bool, Value) {
    respond(policy, input, Access::Operational(database))
}

/// A backend must keep reads work-scoped and honor explicit revisions without fallback.
pub trait ReadStore: Send + Sync {
    fn read(&self, work: &str, revision: Option<i64>) -> crate::Result<(Head, crate::Snapshot)>;
}

pub struct SqliteReader(pub std::path::PathBuf);

impl ReadStore for SqliteReader {
    fn read(&self, work: &str, revision: Option<i64>) -> crate::Result<(Head, crate::Snapshot)> {
        Store::open_read_only(&self.0)?.read(work, revision)
    }
}

/// Serve one scoped read without changing the backing store.
pub fn agent_read_response(
    store: &dyn ReadStore,
    policy: &Path,
    input: impl Read,
) -> (bool, Value) {
    respond(policy, input, Access::ReadOnly(store))
}

/// Execute a typed request with a policy established by an authenticated transport.
pub fn agent_service_response(
    store: &dyn ReadStore,
    database: Option<&Path>,
    policy: &AgentPolicy,
    operation: AgentOperation,
) -> std::result::Result<Value, Value> {
    execute_operation(policy, operation, Access::Service { store, database })
        .map_err(AgentError::details)
}

enum Access<'a> {
    Operational(&'a Path),
    ReadOnly(&'a dyn ReadStore),
    Service {
        store: &'a dyn ReadStore,
        database: Option<&'a Path>,
    },
}

impl Access<'_> {
    fn writer(&self) -> AgentResult<&Path> {
        match self {
            Self::Operational(path)
            | Self::Service {
                database: Some(path),
                ..
            } => Ok(path),
            _ => Err(AgentError::Forbidden),
        }
    }

    fn read(&self, work: &str, revision: Option<i64>) -> crate::Result<(Head, crate::Snapshot)> {
        match self {
            Self::Operational(path) => Store::open(path)?.read(work, revision),
            Self::ReadOnly(store) | Self::Service { store, .. } => store.read(work, revision),
        }
    }

    fn commit(
        &self,
        policy: &AgentPolicy,
        work: String,
        expected: Head,
        command_id: String,
        change: Change,
    ) -> AgentResult<Value> {
        let request = Request {
            expected,
            command_id,
            actor: policy.principal.clone(),
            change,
        };
        let path = self.writer()?;
        if matches!(self, Self::Service { .. }) {
            let record = match &request.change {
                Change::InitializeWork { .. } => work.as_str(),
                Change::RegisterObjective { id, .. }
                | Change::RegisterConstraint { id, .. }
                | Change::RecordObservation { id, .. }
                | Change::RegisterEvidence { id, .. }
                | Change::SaveCheckpoint { id, .. }
                | Change::RegisterQuestion { id, .. }
                | Change::ResolveQuestion { id, .. } => id.as_str(),
                _ => return Err(AgentError::Forbidden),
            };
            let receipt = Store::open_current(path)?.commit_with_receipt(
                &work,
                &policy.principal,
                &request,
            )?;
            return Ok(json!({
                "work": work,
                "id": record,
                "head": receipt.head,
                "status": if receipt.replayed { "replayed" } else { "committed" },
            }));
        }
        let head = Store::open(path)?.commit_as(&work, &policy.principal, &request)?;
        Ok(json!({ "work": work, "head": head }))
    }
}

fn respond(policy: &Path, input: impl Read, access: Access<'_>) -> (bool, Value) {
    match execute(policy, input, access) {
        Ok(result) => (
            true,
            json!({ "protocol": PROTOCOL, "ok": true, "result": result }),
        ),
        Err(error) => (
            false,
            json!({ "protocol": PROTOCOL, "ok": false, "error": error.details() }),
        ),
    }
}

fn execute(policy: &Path, input: impl Read, access: Access<'_>) -> AgentResult<Value> {
    let request: Message =
        serde_json::from_reader(input).map_err(|_| AgentError::InvalidRequest)?;
    if request.protocol != PROTOCOL {
        return Err(AgentError::InvalidRequest);
    }
    let policy = AgentPolicy::load(policy).map_err(|_| AgentError::InvalidPolicy)?;
    execute_operation(&policy, request.operation, access)
}

fn execute_operation(
    policy: &AgentPolicy,
    operation: AgentOperation,
    access: Access<'_>,
) -> AgentResult<Value> {
    match operation {
        AgentOperation::ListWork => {
            let operational = match access {
                Access::Operational(path) => Some(Store::open(path)?),
                Access::ReadOnly(_) | Access::Service { .. } => None,
            };
            let mut works = Vec::new();
            for work in policy.work.keys() {
                if policy.authorize(work, Capability::Read).is_err() {
                    continue;
                }
                let saved = match &operational {
                    Some(store) => store.read(work, None),
                    None => access.read(work, None),
                };
                match saved {
                    Ok((head, snapshot)) => works.push(json!({
                        "work": work, "title": snapshot.work_title(work), "head": head
                    })),
                    Err(Error::NotFound { .. }) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            Ok(json!({ "works": works }))
        }
        AgentOperation::Initialize {
            work,
            title,
            command_id,
        } => {
            policy.authorize(&work, Capability::Initialize)?;
            access.commit(
                policy,
                work,
                Head::UNINITIALIZED,
                command_id,
                Change::InitializeWork { title },
            )
        }
        AgentOperation::Read {
            work,
            revision,
            supplemental_limit,
        } => {
            policy.authorize(&work, Capability::Read)?;
            let limit = supplemental_limit.unwrap_or(DEFAULT_ROWS);
            if limit > MAX_ROWS || revision.is_some_and(|revision| revision <= 0) {
                return Err(AgentError::InvalidRequest);
            }
            let (head, snapshot) = access.read(&work, revision)?;
            context(head, &snapshot, &work, limit)
        }
        AgentOperation::ReadEvidence { work, id, revision } => {
            policy.authorize(&work, Capability::Read)?;
            if revision.is_some_and(|revision| revision <= 0) {
                return Err(AgentError::InvalidRequest);
            }
            let (head, snapshot) = access.read(&work, revision)?;
            let evidence = snapshot
                .evidence_reference(&id)
                .ok_or(AgentError::EvidenceNotFound)?;
            Ok(json!({ "work": work, "head": head, "evidence": evidence }))
        }
        AgentOperation::Commit {
            work,
            expected,
            command_id,
            change,
        } => {
            let capability = match &change {
                Change::RegisterObjective { .. } | Change::RegisterConstraint { .. } => {
                    Capability::Plan
                }
                Change::RecordObservation { .. }
                | Change::RegisterEvidence { .. }
                | Change::SaveCheckpoint { .. }
                | Change::RegisterQuestion { .. }
                | Change::ResolveQuestion { .. } => Capability::Update,
                _ => return Err(AgentError::Forbidden),
            };
            policy.authorize(&work, capability)?;
            access.commit(policy, work, expected, command_id, change)
        }
    }
}

fn context(head: Head, snapshot: &crate::Snapshot, work: &str, limit: usize) -> AgentResult<Value> {
    let mut full = handoff(snapshot, work)?;
    let optional = full["optional"]
        .as_object_mut()
        .expect("handoff optional sections");
    optional.insert(
        "evidenceReferences".into(),
        json!(snapshot.evidence_references()),
    );
    let mut supplemental = BTreeMap::new();
    let mut omissions = BTreeMap::new();
    let mut rows_left = limit;
    let mut bytes_left = MAX_ROW_BYTES;
    for kind in [
        "observations",
        "evidenceReferences",
        "proposals",
        "deliveryRisks",
    ] {
        let Some(value) = optional.remove(kind) else {
            continue;
        };
        let rows = value.as_array().expect("handoff supplemental rows");
        let mut included = Vec::new();
        for row in rows {
            if rows_left == 0 {
                break;
            }
            let mut row = row.clone();
            if let Some(id) = row["?observation"].as_str() {
                row["evidenceIds"] = json!(snapshot.observation_evidence(id));
            }
            let bytes = serde_json::to_vec(&row)?.len();
            if bytes <= bytes_left {
                bytes_left -= bytes;
                rows_left -= 1;
                included.push(row);
            }
        }
        omissions.insert(kind, rows.len() - included.len());
        supplemental.insert(kind, included);
    }
    Ok(json!({
        "work": work, "title": snapshot.work_title(work), "head": head,
        "release": full["release"], "mandatory": full["mandatory"],
        "supplemental": supplemental,
        "omissions": { "supplemental": omissions, "row_limit": limit, "row_byte_limit": MAX_ROW_BYTES }
    }))
}

impl AgentError {
    fn details(self) -> Value {
        let (code, message, retryable) = match self {
            Self::InvalidRequest => (
                "invalid_request",
                "expected a valid protocol 1 request".into(),
                false,
            ),
            Self::InvalidPolicy => (
                "invalid_policy",
                "trusted policy could not be loaded".into(),
                false,
            ),
            Self::Forbidden => (
                "forbidden",
                "operation is outside the agent policy".into(),
                false,
            ),
            Self::EvidenceNotFound => (
                "not_found",
                "evidence is absent from the selected revision".into(),
                false,
            ),
            Self::Core(error) => {
                let code = match &error {
                    Error::Stale { expected, current } => {
                        return json!({
                            "code": "stale", "message": error.to_string(), "retryable": false,
                            "expected": expected, "current": current,
                        });
                    }
                    Error::AlreadyExists(_) => "already_exists",
                    Error::NotFound { .. } => "not_found",
                    Error::CommandReuse(_) => "command_conflict",
                    Error::Invalid(_) => "invalid_change",
                    Error::Unauthorized(_) | Error::RationaleUnauthorized(_) => "forbidden",
                    Error::Sql(rusqlite::Error::SqliteFailure(sql, _))
                        if matches!(
                            sql.code,
                            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked
                        ) =>
                    {
                        return json!({ "code": "busy", "message": "database is busy", "retryable": true });
                    }
                    _ => {
                        return json!({
                            "code": "internal", "message": "trusted store could not complete the request",
                            "retryable": false
                        });
                    }
                };
                (code, error.to_string(), false)
            }
        };
        json!({ "code": code, "message": message, "retryable": retryable })
    }
}
