use std::{path::Path, time::Duration};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::{Error, Release, Result, Snapshot, require};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Head {
    pub revision: i64,
    pub generation: i64,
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
    RecordObservation {
        id: String,
        text: String,
        category: String,
        evidence: Option<String>,
    },
    ActivateV2,
}

pub struct Store {
    connection: Connection,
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
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = FULL;")?;
        let version = |connection: &Connection| -> rusqlite::Result<i64> {
            connection.query_row("PRAGMA user_version", [], |row| row.get(0))
        };
        if version(&connection)? == 0 {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if version(&tx)? == 0 {
                tx.execute_batch(SCHEMA)?;
            }
            tx.commit()?;
        }
        require(version(&connection)? == 1, || {
            "unsupported Contextist database version".into()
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
        require(
            !request.command_id.trim().is_empty() && !request.actor.trim().is_empty(),
            || "actor and command ID are required".into(),
        )?;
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
            return Ok(head);
        }

        let (current, mut snapshot) = required_read(&tx, work, None)?;
        if current != request.expected {
            return Err(Error::Stale {
                expected: request.expected,
                current,
            });
        }
        match &request.change {
            Change::ActivateV2 => snapshot.migrate()?,
            Change::RecordObservation {
                id,
                text,
                category,
                evidence,
            } => {
                snapshot.add_observation(work, id, text, category, evidence.as_deref());
            }
        }
        let head = Head {
            revision: current
                .revision
                .checked_add(1)
                .ok_or_else(|| Error::Invalid("revision exhausted".into()))?,
            generation: if matches!(request.change, Change::ActivateV2) {
                current
                    .generation
                    .checked_add(1)
                    .ok_or_else(|| Error::Invalid("activation generation exhausted".into()))?
            } else {
                current.generation
            },
        };
        snapshot.parent = current.revision;
        snapshot.revision = head.revision;
        snapshot.validate_work(work)?;
        insert_revision(&tx, work, head, &snapshot)?;
        tx.execute(
            "UPDATE work_heads SET revision = ?1 WHERE work = ?2",
            params![head.revision, work],
        )?;
        tx.execute(
            "INSERT INTO receipts VALUES (?1, ?2, ?3, ?4)",
            params![work, request.command_id, request_json, head.revision],
        )?;
        tx.commit()?;
        Ok(head)
    }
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

fn required_read(
    connection: &Connection,
    work: &str,
    revision: Option<i64>,
) -> Result<(Head, Snapshot)> {
    read(connection, work, revision)?.ok_or_else(|| Error::NotFound {
        work: work.to_owned(),
        revision,
    })
}
