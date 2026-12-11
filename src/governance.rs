use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::ir::verify_artifact;
use crate::store::{required_read, successor};
use crate::{Binding, Error, Head, Release, Result, Snapshot, Store, require};

pub(crate) const GOVERNANCE_SCHEMA: &str = "
CREATE TABLE ontology_releases (
    id TEXT PRIMARY KEY,
    digest TEXT NOT NULL,
    artifact BLOB NOT NULL,
    UNIQUE(id, digest)
) STRICT;
CREATE TRIGGER immutable_release_update BEFORE UPDATE ON ontology_releases
BEGIN SELECT RAISE(ABORT, 'published ontology releases are immutable'); END;
CREATE TRIGGER immutable_release_delete BEFORE DELETE ON ontology_releases
BEGIN SELECT RAISE(ABORT, 'published ontology releases are immutable'); END;
CREATE TABLE activation_approvals (
    id INTEGER PRIMARY KEY,
    work TEXT NOT NULL REFERENCES work_heads(work),
    principal TEXT NOT NULL,
    release_id TEXT NOT NULL,
    release_digest TEXT NOT NULL,
    revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0, 1)),
    FOREIGN KEY(release_id, release_digest) REFERENCES ontology_releases(id, digest)
) STRICT;
CREATE UNIQUE INDEX one_live_approval
ON activation_approvals(work, principal, release_id, release_digest) WHERE revoked = 0;
CREATE TABLE prepared_migrations (
    id INTEGER PRIMARY KEY,
    approval INTEGER NOT NULL REFERENCES activation_approvals(id),
    base_revision INTEGER NOT NULL,
    base_generation INTEGER NOT NULL,
    snapshot TEXT NOT NULL,
    UNIQUE(approval, base_revision, base_generation)
) STRICT;
PRAGMA user_version = 2;
";

impl Store {
    /// Called by the trusted control plane. An identical publish is idempotent.
    pub fn publish(&mut self, release: &Binding, artifact: &[u8]) -> Result<()> {
        verify_artifact(release, artifact)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let existing = tx
            .query_row(
                "SELECT digest, artifact FROM ontology_releases WHERE id = ?1",
                [&release.id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?)),
            )
            .optional()?;
        if let Some((digest, bytes)) = existing {
            if digest != release.digest || bytes != artifact {
                return Err(Error::ReleaseConflict(release.id.clone()));
            }
        } else {
            let native = [Release::V1, Release::V2]
                .into_iter()
                .map(Release::binding)
                .find(|known| known.id == release.id);
            require(
                native.is_none_or(|known| known.digest == release.digest),
                || "cannot publish a different digest under a native release ID".into(),
            )?;
            tx.execute(
                "INSERT INTO ontology_releases VALUES (?1, ?2, ?3)",
                params![release.id, release.digest, artifact],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Called by the trusted control plane with the grantee's principal.
    pub fn approve_activation(
        &mut self,
        work: &str,
        principal: &str,
        release: &Binding,
    ) -> Result<i64> {
        require(!principal.trim().is_empty(), || {
            "principal is required".into()
        })?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let published: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM ontology_releases WHERE id = ?1 AND digest = ?2)",
            params![release.id, release.digest],
            |row| row.get(0),
        )?;
        if !published {
            return Err(Error::Unpublished(release.id.clone()));
        }
        required_read(&tx, work, None)?;
        tx.execute(
            "INSERT INTO activation_approvals(work, principal, release_id, release_digest)
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
            params![work, principal, release.id, release.digest],
        )?;
        let id = tx.query_row(
            "SELECT id FROM activation_approvals
             WHERE work = ?1 AND principal = ?2 AND release_id = ?3 AND release_digest = ?4 AND revoked = 0",
            params![work, principal, release.id, release.digest], |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Revocation is permanent for this approval ID. A later grant gets a new ID.
    pub fn revoke_activation(&mut self, approval: i64) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE activation_approvals SET revoked = 1 WHERE id = ?1",
            [approval],
        )?;
        require(changed == 1, || {
            format!("unknown activation approval {approval}")
        })
    }

    pub fn prepare_activation(
        &mut self,
        work: &str,
        principal: &str,
        approval: i64,
        expected: Head,
    ) -> Result<i64> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let target = live_approval(&tx, work, principal, approval)?;
        require(target == Release::V2.binding(), || {
            "no native migration for this release".into()
        })?;
        let (current, mut snapshot) = required_read(&tx, work, None)?;
        if current != expected {
            return Err(Error::Stale { expected, current });
        }
        snapshot.migrate()?;
        snapshot.parent = current.revision;
        snapshot.revision = successor(current, true)?.revision;
        snapshot.validate_work(work)?;
        tx.execute(
            "INSERT INTO prepared_migrations(approval, base_revision, base_generation, snapshot)
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
            params![
                approval,
                expected.revision,
                expected.generation,
                serde_json::to_string(&snapshot)?
            ],
        )?;
        let id = tx.query_row(
            "SELECT id FROM prepared_migrations
             WHERE approval = ?1 AND base_revision = ?2 AND base_generation = ?3",
            params![approval, expected.revision, expected.generation],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(id)
    }
}

fn live_approval(connection: &Connection, work: &str, principal: &str, id: i64) -> Result<Binding> {
    connection
        .query_row(
            "SELECT release_id, release_digest FROM activation_approvals
         WHERE id = ?1 AND work = ?2 AND principal = ?3 AND revoked = 0",
            params![id, work, principal],
            |row| {
                Ok(Binding {
                    id: row.get(0)?,
                    digest: row.get(1)?,
                })
            },
        )
        .optional()?
        .ok_or(Error::Unauthorized(
            "no live approval for this work and principal",
        ))
}

pub(crate) fn authorized_snapshot(
    connection: &Connection,
    work: &str,
    principal: &str,
    id: i64,
    current: Head,
) -> Result<Snapshot> {
    let (approval, expected, json) = connection.query_row(
        "SELECT approval, base_revision, base_generation, snapshot FROM prepared_migrations WHERE id = ?1",
        [id], |row| Ok((row.get(0)?, Head { revision: row.get(1)?, generation: row.get(2)? }, row.get::<_, String>(3)?)),
    ).optional()?.ok_or(Error::Unauthorized("unknown staged migration"))?;
    let target = live_approval(connection, work, principal, approval)?;
    if expected != current {
        return Err(Error::Stale { expected, current });
    }
    let snapshot: Snapshot = serde_json::from_str(&json)?;
    require(
        snapshot.release == target
            && snapshot.parent == current.revision
            && snapshot.revision == successor(current, true)?.revision,
        || "inconsistent staged migration".into(),
    )?;
    Ok(snapshot)
}
