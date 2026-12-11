use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::model::valid_id;
use crate::store::{observation_commit, readable_database_version, required_read};
use crate::{Binding, Error, Head, Result, Snapshot, Store, require};

pub(crate) const RATIONALE_SCHEMA: &str = "
CREATE TABLE rationale_reasons (
    work TEXT NOT NULL REFERENCES work_heads(work),
    issue TEXT NOT NULL,
    position TEXT NOT NULL,
    reason TEXT NOT NULL,
    explanation TEXT NOT NULL,
    PRIMARY KEY(work, issue, position, reason)
) STRICT;
CREATE TRIGGER immutable_rationale_reason_update BEFORE UPDATE ON rationale_reasons
BEGIN SELECT RAISE(ABORT, 'rationale reasons are immutable'); END;
CREATE TRIGGER immutable_rationale_reason_delete BEFORE DELETE ON rationale_reasons
BEGIN SELECT RAISE(ABORT, 'rationale reasons are immutable'); END;
CREATE TABLE rationale_grants (
    id INTEGER PRIMARY KEY,
    work TEXT NOT NULL REFERENCES work_heads(work),
    issue TEXT NOT NULL,
    principal TEXT NOT NULL,
    revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0, 1)),
    UNIQUE(id, work, issue, principal)
) STRICT;
CREATE UNIQUE INDEX one_live_rationale_grant
ON rationale_grants(work, issue, principal) WHERE revoked = 0;
CREATE TABLE rationale_outcomes (
    work TEXT NOT NULL,
    issue TEXT NOT NULL,
    position TEXT NOT NULL,
    revision INTEGER NOT NULL,
    accepted INTEGER NOT NULL CHECK(accepted IN (0, 1)),
    reason TEXT NOT NULL,
    evidence TEXT NOT NULL,
    source_revision INTEGER NOT NULL CHECK(source_revision < revision),
    principal TEXT NOT NULL,
    grant_id INTEGER NOT NULL,
    PRIMARY KEY(work, issue, position, revision),
    FOREIGN KEY(work, issue, position, reason)
        REFERENCES rationale_reasons(work, issue, position, reason),
    FOREIGN KEY(work, revision) REFERENCES revisions(work, revision),
    FOREIGN KEY(work, source_revision) REFERENCES revisions(work, revision),
    FOREIGN KEY(grant_id, work, issue, principal)
        REFERENCES rationale_grants(id, work, issue, principal)
) STRICT;
CREATE TRIGGER immutable_rationale_outcome_update BEFORE UPDATE ON rationale_outcomes
BEGIN SELECT RAISE(ABORT, 'rationale outcomes are append-only'); END;
CREATE TRIGGER immutable_rationale_outcome_delete BEFORE DELETE ON rationale_outcomes
BEGIN SELECT RAISE(ABORT, 'rationale outcomes are append-only'); END;
PRAGMA user_version = 3;
";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeStatus {
    Accepted,
    Rejected,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeUpdate {
    pub issue: String,
    pub position: String,
    pub status: OutcomeStatus,
    pub reason: String,
    pub evidence: String,
    pub source_revision: i64,
    pub grant: i64,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Outcome {
    pub issue: String,
    pub position: String,
    pub status: OutcomeStatus,
    pub reason: String,
    pub explanation: String,
    pub evidence: String,
    pub source_revision: i64,
    pub revision: i64,
    pub principal: String,
    pub grant: i64,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct RationaleSnapshot {
    pub head: Head,
    pub release: Binding,
    pub outcomes: Vec<Outcome>,
}

impl Store {
    /// Called by the trusted control plane. A reason ID retains its original explanation.
    pub fn register_rationale_reason(
        &mut self,
        work: &str,
        issue: &str,
        position: &str,
        reason: &str,
        explanation: &str,
    ) -> Result<()> {
        require(valid_id(reason) && !explanation.trim().is_empty(), || {
            "a valid rationale reason ID and explanation are required".into()
        })?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (_, snapshot) = required_read(&tx, work, None)?;
        snapshot.validate_rationale_pair(issue, position)?;
        tx.execute(
            "INSERT INTO rationale_reasons VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(work, issue, position, reason) DO NOTHING",
            params![work, issue, position, reason, explanation],
        )?;
        let recorded: String = tx.query_row(
            "SELECT explanation FROM rationale_reasons
             WHERE work = ?1 AND issue = ?2 AND position = ?3 AND reason = ?4",
            params![work, issue, position, reason],
            |row| row.get(0),
        )?;
        require(recorded == explanation, || {
            "rationale reason already has a different explanation".into()
        })?;
        tx.commit()?;
        Ok(())
    }

    /// Called by the trusted control plane with the grantee's principal.
    pub fn grant_rationale(&mut self, work: &str, issue: &str, principal: &str) -> Result<i64> {
        require(!principal.trim().is_empty(), || {
            "principal is required".into()
        })?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (_, snapshot) = required_read(&tx, work, None)?;
        require(snapshot.has_issue(issue), || {
            format!("unknown rationale issue {issue}")
        })?;
        tx.execute(
            "INSERT INTO rationale_grants(work, issue, principal) VALUES (?1, ?2, ?3)
             ON CONFLICT(work, issue, principal) WHERE revoked = 0 DO NOTHING",
            params![work, issue, principal],
        )?;
        let grant = tx.query_row(
            "SELECT id FROM rationale_grants
             WHERE work = ?1 AND issue = ?2 AND principal = ?3 AND revoked = 0",
            params![work, issue, principal],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(grant)
    }

    /// Called by the trusted control plane. A later grant gets a new ID.
    pub fn revoke_rationale(&mut self, grant: i64) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE rationale_grants SET revoked = 1 WHERE id = ?1",
            [grant],
        )?;
        require(changed == 1, || format!("unknown rationale grant {grant}"))
    }

    pub fn read_rationale(&mut self, work: &str, revision: i64) -> Result<RationaleSnapshot> {
        let tx = self.connection.transaction()?;
        let rationale = rationale_at(&tx, work, revision)?;
        tx.commit()?;
        Ok(rationale)
    }
}

pub(crate) fn authorize_outcome(
    connection: &Connection,
    work: &str,
    principal: &str,
    current: Head,
    snapshot: &Snapshot,
    outcome: &OutcomeUpdate,
) -> Result<()> {
    snapshot.validate_rationale_pair(&outcome.issue, &outcome.position)?;
    let authorized: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM rationale_grants
         WHERE id = ?1 AND work = ?2 AND issue = ?3 AND principal = ?4 AND revoked = 0)",
        params![outcome.grant, work, outcome.issue, principal],
        |row| row.get(0),
    )?;
    if !authorized {
        return Err(Error::RationaleUnauthorized(
            "grant is not active for this work, issue, and principal",
        ));
    }
    let known_reason = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM rationale_reasons
         WHERE work = ?1 AND issue = ?2 AND position = ?3 AND reason = ?4)",
        params![work, outcome.issue, outcome.position, outcome.reason],
        |row| row.get(0),
    )?;
    require(known_reason, || {
        "rationale reason does not belong to this issue and position".into()
    })?;
    require(
        (1..=current.revision).contains(&outcome.source_revision),
        || "evidence revision must be in the committed work history".into(),
    )?;
    let (source_head, source) = required_read(connection, work, Some(outcome.source_revision))?;
    let cited = observation_commit(connection, work, source_head, &source)?
        .and_then(|observation| observation.evidence);
    require(cited.as_deref() == Some(&outcome.evidence), || {
        "evidence must come from the observation committed at that revision of this work".into()
    })
}

pub(crate) fn insert_outcome(
    connection: &Connection,
    work: &str,
    principal: &str,
    revision: i64,
    outcome: &OutcomeUpdate,
) -> Result<()> {
    connection.execute(
        "INSERT INTO rationale_outcomes
         (work, issue, position, revision, accepted, reason, evidence, source_revision, principal, grant_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            work,
            outcome.issue,
            outcome.position,
            revision,
            outcome.status == OutcomeStatus::Accepted,
            outcome.reason,
            outcome.evidence,
            outcome.source_revision,
            principal,
            outcome.grant,
        ],
    )?;
    Ok(())
}

pub(crate) fn rationale_at(
    connection: &Connection,
    work: &str,
    revision: i64,
) -> Result<RationaleSnapshot> {
    let version = readable_database_version(connection)?;
    let (head, snapshot) = required_read(connection, work, Some(revision))?;
    let mut outcomes = Vec::new();
    // Legacy read-only databases have no outcome records.
    if version >= 3 {
        let mut query = connection.prepare(
            "SELECT o.issue, o.position, o.accepted, o.reason, r.explanation,
                    o.evidence, o.source_revision, o.revision, o.principal, o.grant_id
             FROM rationale_outcomes o
             JOIN rationale_reasons r USING(work, issue, position, reason)
             JOIN (
                 SELECT issue, position, MAX(revision) AS revision
                 FROM rationale_outcomes WHERE work = ?1 AND revision <= ?2
                 GROUP BY issue, position
             ) latest USING(issue, position, revision)
             WHERE o.work = ?1 ORDER BY o.issue, o.position",
        )?;
        let rows = query.query_map(params![work, revision], |row| {
            Ok(Outcome {
                issue: row.get(0)?,
                position: row.get(1)?,
                status: if row.get(2)? {
                    OutcomeStatus::Accepted
                } else {
                    OutcomeStatus::Rejected
                },
                reason: row.get(3)?,
                explanation: row.get(4)?,
                evidence: row.get(5)?,
                source_revision: row.get(6)?,
                revision: row.get(7)?,
                principal: row.get(8)?,
                grant: row.get(9)?,
            })
        })?;
        outcomes = rows.collect::<rusqlite::Result<_>>()?;
    }
    Ok(RationaleSnapshot {
        head,
        release: snapshot.release,
        outcomes,
    })
}
