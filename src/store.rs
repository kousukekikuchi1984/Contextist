use std::{path::Path, time::Duration};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::governance::{GOVERNANCE_SCHEMA, authorized_snapshot};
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
    /// Retained for exact replay of receipts written by database version 1.
    ActivateV2,
    Activate {
        preparation: i64,
    },
}

pub struct Store {
    pub(crate) connection: Connection,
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
        if version(&connection)? < 2 {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let current = version(&tx)?;
            if current == 0 {
                tx.execute_batch(SCHEMA)?;
            }
            if current < 2 {
                tx.execute_batch(GOVERNANCE_SCHEMA)?;
            }
            tx.commit()?;
        }
        require(version(&connection)? == 2, || {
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
        if !matches!(request.change, Change::RecordObservation { .. }) {
            return Err(Error::Unauthorized("use commit_as for activation"));
        }
        self.commit_as(work, &request.actor, request)
    }

    /// The caller supplies the principal established at its trust boundary.
    pub fn commit_as(&mut self, work: &str, principal: &str, request: &Request) -> Result<Head> {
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
            return Ok(head);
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
