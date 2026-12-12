use std::{path::Path, time::Duration};

use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::governance::{GOVERNANCE_SCHEMA, authorized_snapshot};
use crate::rationale::{RATIONALE_SCHEMA, authorize_outcome, insert_outcome};
use crate::{Error, OutcomeUpdate, Release, Result, Snapshot, require};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Head {
    pub revision: i64,
    pub generation: i64,
}

impl Head {
    pub(crate) const UNINITIALIZED: Self = Self {
        revision: 0,
        generation: 0,
    };
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub expected: Head,
    pub command_id: String,
    pub actor: String,
    pub change: Change,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", tag = "type", deny_unknown_fields)]
pub enum Change {
    InitializeWork {
        title: String,
    },
    RegisterObjective {
        id: String,
        text: String,
    },
    RegisterConstraint {
        id: String,
        text: String,
    },
    RegisterEvidence {
        id: String,
        source: String,
    },
    RecordObservation {
        id: String,
        text: String,
        category: String,
        evidence: Option<String>,
    },
    RecordOutcome {
        outcome: OutcomeUpdate,
    },
    SaveCheckpoint {
        id: String,
        next_step: String,
    },
    RegisterQuestion {
        id: String,
        text: String,
    },
    ResolveQuestion {
        id: String,
    },
    ConfirmDecision {
        id: String,
        text: String,
        objective: String,
        evidence: String,
    },
    /// Retained for exact replay of receipts written by database version 1.
    ActivateV2,
    Activate {
        preparation: i64,
    },
}

pub struct Store {
    pub(crate) connection: Connection,
}

pub(crate) struct CommitReceipt {
    pub head: Head,
    pub replayed: bool,
}

pub(crate) const DATABASE_VERSION: i64 = 3;

pub(crate) fn database_version(connection: &Connection) -> Result<i64> {
    Ok(connection.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

pub(crate) fn readable_database_version(connection: &Connection) -> Result<i64> {
    let version = database_version(connection)?;
    require((1..=DATABASE_VERSION).contains(&version), || {
        "unsupported Contextist database version for read-only access".into()
    })?;
    Ok(version)
}

const SCHEMA: &str = "
CREATE TABLE revisions (
    work TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK(revision > 0),
    generation INTEGER NOT NULL CHECK(generation > 0),
    snapshot TEXT NOT NULL,
    PRIMARY KEY(work, revision)
) STRICT;
CREATE TABLE work_heads (
    work TEXT PRIMARY KEY,
    revision INTEGER NOT NULL,
    FOREIGN KEY(work, revision) REFERENCES revisions(work, revision)
) STRICT;
CREATE TABLE receipts (
    work TEXT NOT NULL,
    command_id TEXT NOT NULL,
    request TEXT NOT NULL,
    revision INTEGER NOT NULL,
    PRIMARY KEY(work, command_id),
    FOREIGN KEY(work, revision) REFERENCES revisions(work, revision)
) STRICT;
PRAGMA user_version = 1;
";

impl Store {
    pub(crate) fn open_read_only(path: &Path) -> Result<Self> {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        readable_database_version(&connection)?;
        Ok(Self { connection })
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = FULL;")?;
        if database_version(&connection)? < DATABASE_VERSION {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let current = database_version(&tx)?;
            if current == 0 {
                tx.execute_batch(SCHEMA)?;
            }
            if current < 2 {
                tx.execute_batch(GOVERNANCE_SCHEMA)?;
            }
            if current < 3 {
                tx.execute_batch(RATIONALE_SCHEMA)?;
            }
            tx.commit()?;
        }
        require(database_version(&connection)? == DATABASE_VERSION, || {
            "unsupported Contextist database version".into()
        })?;
        Ok(Self { connection })
    }

    /// Open a provisioned writer without creating or migrating a database.
    pub fn open_current(path: &Path) -> Result<Self> {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = FULL;")?;
        require(database_version(&connection)? == DATABASE_VERSION, || {
            "provision the current Contextist database with the operator CLI".into()
        })?;
        Ok(Self { connection })
    }

    pub fn import(&mut self, work: &str, snapshot: Snapshot) -> Result<Head> {
        let snapshot = snapshot.select(work)?;
        require(snapshot.validate_work(work)? == Release::V1, || {
            "the initial import requires V1".into()
        })?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if read(&tx, work, None)?.is_some() {
            return Err(Error::AlreadyExists(work.into()));
        }
        let head = Head {
            revision: snapshot.revision,
            generation: 1,
        };
        insert_revision(&tx, work, head, &snapshot)?;
        tx.execute(
            "INSERT INTO work_heads VALUES (?1, ?2)",
            params![work, head.revision],
        )?;
        tx.commit()?;
        Ok(head)
    }

    pub fn read(&self, work: &str, revision: Option<i64>) -> Result<(Head, Snapshot)> {
        required_read(&self.connection, work, revision)
    }

    pub fn commit(&mut self, work: &str, request: &Request) -> Result<Head> {
        match request.change {
            Change::RecordObservation { .. } => self.commit_as(work, &request.actor, request),
            Change::RecordOutcome { .. } => {
                Err(Error::RationaleUnauthorized("use commit_as for rationale"))
            }
            Change::ActivateV2 | Change::Activate { .. } => {
                Err(Error::Unauthorized("use commit_as for activation"))
            }
            _ => Err(Error::Unauthorized(
                "use the operational interface or trusted commit-as",
            )),
        }
    }

    /// The caller supplies the principal established at its trust boundary.
    pub fn commit_as(&mut self, work: &str, principal: &str, request: &Request) -> Result<Head> {
        Ok(self.commit_with_receipt(work, principal, request)?.head)
    }

    pub(crate) fn commit_with_receipt(
        &mut self,
        work: &str,
        principal: &str,
        request: &Request,
    ) -> Result<CommitReceipt> {
        require(
            !request.command_id.trim().is_empty() && !request.actor.trim().is_empty(),
            || "actor and command ID are required".into(),
        )?;
        if principal != request.actor {
            return Err(Error::Unauthorized(
                "request actor does not match the caller",
            ));
        }
        let request_json = serde_json::to_string(request)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let receipt = tx
            .query_row(
                "SELECT receipts.request, revisions.revision, revisions.generation
             FROM receipts JOIN revisions USING(work, revision)
             WHERE work = ?1 AND command_id = ?2",
                params![work, request.command_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        Head {
                            revision: row.get(1)?,
                            generation: row.get(2)?,
                        },
                    ))
                },
            )
            .optional()?;
        if let Some((recorded, head)) = receipt {
            if request_json != recorded {
                return Err(Error::CommandReuse(request.command_id.clone()));
            }
            return Ok(CommitReceipt {
                head,
                replayed: true,
            });
        }

        if let Change::InitializeWork { title } = &request.change {
            require(request.expected == Head::UNINITIALIZED, || {
                "initialization requires revision and generation zero".into()
            })?;
            if read(&tx, work, None)?.is_some() {
                return Err(Error::AlreadyExists(work.to_owned()));
            }
            let head = Head {
                revision: 1,
                generation: 1,
            };
            let snapshot = Snapshot::new_work(work, title)?;
            insert_revision(&tx, work, head, &snapshot)?;
            tx.execute(
                "INSERT INTO work_heads VALUES (?1, ?2)",
                params![work, head.revision],
            )?;
            insert_receipt(&tx, work, request, &request_json, head)?;
            tx.commit()?;
            return Ok(CommitReceipt {
                head,
                replayed: false,
            });
        }

        let (current, mut snapshot) = required_read(&tx, work, None)?;
        if current != request.expected {
            return Err(Error::Stale {
                expected: request.expected,
                current,
            });
        }
        let head = match &request.change {
            Change::ActivateV2 => {
                return Err(Error::Unauthorized("a staged migration is required"));
            }
            Change::Activate { preparation } => {
                snapshot = authorized_snapshot(&tx, work, principal, *preparation, current)?;
                successor(current, true)?
            }
            Change::RecordObservation {
                id,
                text,
                category,
                evidence,
            } => {
                snapshot.add_observation(work, id, text, category, evidence.as_deref());
                successor(current, false)?
            }
            Change::RecordOutcome { outcome } => {
                authorize_outcome(&tx, work, principal, current, &snapshot, outcome)?;
                successor(current, false)?
            }
            change => {
                let next = successor(current, false)?;
                snapshot.apply_operation(work, principal, next.revision, change)?;
                next
            }
        };
        snapshot.parent = current.revision;
        snapshot.revision = head.revision;
        snapshot.validate_work(work)?;
        insert_revision(&tx, work, head, &snapshot)?;
        if let Change::RecordOutcome { outcome } = &request.change {
            insert_outcome(&tx, work, principal, head.revision, outcome)?;
        }
        tx.execute(
            "UPDATE work_heads SET revision = ?1 WHERE work = ?2",
            params![head.revision, work],
        )?;
        insert_receipt(&tx, work, request, &request_json, head)?;
        tx.commit()?;
        Ok(CommitReceipt {
            head,
            replayed: false,
        })
    }
}

fn insert_receipt(
    connection: &Connection,
    work: &str,
    request: &Request,
    request_json: &str,
    head: Head,
) -> Result<()> {
    connection.execute(
        "INSERT INTO receipts VALUES (?1, ?2, ?3, ?4)",
        params![work, request.command_id, request_json, head.revision],
    )?;
    Ok(())
}

pub(crate) fn successor(current: Head, activation: bool) -> Result<Head> {
    Ok(Head {
        revision: current
            .revision
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("revision exhausted".into()))?,
        generation: current
            .generation
            .checked_add(i64::from(activation))
            .ok_or_else(|| Error::Invalid("activation generation exhausted".into()))?,
    })
}

fn insert_revision(
    connection: &Connection,
    work: &str,
    head: Head,
    snapshot: &Snapshot,
) -> Result<()> {
    connection.execute(
        "INSERT INTO revisions VALUES (?1, ?2, ?3, ?4)",
        params![
            work,
            head.revision,
            head.generation,
            serde_json::to_string(snapshot)?
        ],
    )?;
    Ok(())
}

fn read(
    connection: &Connection,
    work: &str,
    revision: Option<i64>,
) -> Result<Option<(Head, Snapshot)>> {
    let row = connection
        .query_row(
            "SELECT revisions.revision, generation, snapshot FROM revisions
         JOIN work_heads USING(work)
         WHERE revisions.work = ?1 AND revisions.revision = coalesce(?2, work_heads.revision)",
            params![work, revision],
            |row| {
                Ok((
                    Head {
                        revision: row.get(0)?,
                        generation: row.get(1)?,
                    },
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    row.map(|(head, json)| {
        let snapshot: Snapshot = serde_json::from_str(&json)?;
        let release = snapshot.validate_work(work)?;
        require(
            snapshot.revision == head.revision
                && match release {
                    Release::V1 => head.generation == 1,
                    Release::V2 => head.generation == 2,
                },
            || "inconsistent revision or release binding in database".into(),
        )?;
        Ok((head, snapshot))
    })
    .transpose()
}

pub(crate) fn required_read(
    connection: &Connection,
    work: &str,
    revision: Option<i64>,
) -> Result<(Head, Snapshot)> {
    read(connection, work, revision)?.ok_or_else(|| Error::NotFound {
        work: work.to_owned(),
        revision,
    })
}

pub(crate) struct ObservationCommit {
    pub parent: Snapshot,
    pub actor: String,
    pub id: String,
    pub evidence: Option<String>,
}

pub(crate) fn observation_commit(
    connection: &Connection,
    work: &str,
    head: Head,
    snapshot: &Snapshot,
) -> Result<Option<ObservationCommit>> {
    let request = {
        let mut query = connection
            .prepare("SELECT request FROM receipts WHERE work = ?1 AND revision = ?2 LIMIT 2")?;
        let mut rows = query.query(params![work, head.revision])?;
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
    let Some(Request {
        expected,
        actor,
        change: Change::RecordObservation { id, evidence, .. },
        ..
    }) = request
    else {
        return Ok(None);
    };
    require(
        expected.revision == snapshot.parent
            && expected.generation == head.generation
            && snapshot.has_recorded_observation(&id, evidence.as_deref()),
        || "observation receipt does not match saved revision".into(),
    )?;
    let (parent_head, parent) = required_read(connection, work, Some(expected.revision))?;
    require(parent_head == expected, || {
        "observation receipt does not match parent head".into()
    })?;
    Ok(Some(ObservationCommit {
        parent,
        actor,
        id,
        evidence,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrades_version_one_and_preserves_the_old_activation_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(SCHEMA).unwrap();
        let source: Snapshot = serde_json::from_str(include_str!(
            "../poc/open-ontology/fixtures/context-v1.json"
        ))
        .unwrap();
        let mut snapshot = source.select("catalog").unwrap();
        let before = Head {
            revision: snapshot.revision,
            generation: 1,
        };
        insert_revision(&old, "catalog", before, &snapshot).unwrap();
        let after = successor(before, true).unwrap();
        snapshot.migrate().unwrap();
        snapshot.revision = after.revision;
        snapshot.parent = before.revision;
        insert_revision(&old, "catalog", after, &snapshot).unwrap();
        old.execute(
            "INSERT INTO work_heads VALUES ('catalog', ?1)",
            [after.revision],
        )
        .unwrap();
        let mut request = Request {
            expected: before,
            command_id: "activate-legacy".into(),
            actor: "operator".into(),
            change: Change::ActivateV2,
        };
        old.execute(
            "INSERT INTO receipts VALUES ('catalog', ?1, ?2, ?3)",
            params![
                request.command_id,
                serde_json::to_string(&request).unwrap(),
                after.revision
            ],
        )
        .unwrap();
        drop(old);

        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.read("catalog", None).unwrap().0, after);
        assert_eq!(
            store
                .read("catalog", Some(before.revision))
                .unwrap()
                .1
                .release,
            Release::V1.binding()
        );
        assert_eq!(
            store.commit_as("catalog", "operator", &request).unwrap(),
            after
        );
        request.expected = after;
        request.command_id = "new-legacy-request".into();
        assert!(matches!(
            store.commit_as("catalog", "operator", &request),
            Err(Error::Unauthorized(_))
        ));
    }
}
