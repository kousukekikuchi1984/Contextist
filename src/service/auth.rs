use std::{
    error::Error,
    fmt::Write as _,
    fs::{DirBuilder, OpenOptions},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use clap::{Args, Subcommand};
use contextist::{AgentPolicy, Capability};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const AUTH_DB_ID: i64 = 0x4354_5841;
const PREFIX: &str = "ctx_live_";
const TOKEN_BYTES: usize = 32;

#[derive(Args)]
pub(super) struct Admin {
    #[command(subcommand)]
    command: AdminCommand,
}

#[derive(Subcommand)]
enum AdminCommand {
    /// Create a private directory containing auth.db. Administration relies on OS file access.
    Init {
        directory: PathBuf,
    },
    CreatePrincipal {
        db: PathBuf,
        principal: String,
    },
    /// Replace one work's grants with the supplied permissions.
    Grant {
        db: PathBuf,
        principal: String,
        work: String,
        #[arg(required = true, value_parser = parse_permission)]
        permissions: Vec<Capability>,
    },
    RemoveGrant {
        db: PathBuf,
        principal: String,
        work: String,
    },
    Permissions {
        db: PathBuf,
        principal: String,
    },
    /// Print the new token once on stdout. Treat stdout as secret.
    Issue {
        db: PathBuf,
        principal: String,
        #[arg(long, value_parser = expiration_parser())]
        ttl_seconds: Option<i64>,
    },
    Tokens {
        db: PathBuf,
        principal: String,
    },
    Revoke {
        db: PathBuf,
        id: i64,
    },
    /// Atomically revoke the old token and print its replacement once.
    Rotate {
        db: PathBuf,
        id: i64,
        #[arg(long, value_parser = expiration_parser())]
        ttl_seconds: Option<i64>,
    },
}

fn expiration_parser() -> clap::builder::RangedI64ValueParser<i64> {
    clap::value_parser!(i64).range(1..)
}

fn parse_permission(input: &str) -> std::result::Result<Capability, String> {
    serde_json::from_value(json!(input)).map_err(|_| "use read, initialize, plan or update".into())
}

impl Admin {
    pub(super) fn run(self) -> Result<()> {
        match self.command {
            AdminCommand::Init { directory } => bootstrap(&directory),
            AdminCommand::CreatePrincipal { db, principal } => {
                require_id(&principal)?;
                connect(&db, false)?
                    .execute("INSERT INTO principals(id) VALUES (?1)", [&principal])?;
                Ok(())
            }
            AdminCommand::Grant {
                db,
                principal,
                work,
                permissions,
            } => {
                require_id(&work)?;
                if !permissions.contains(&Capability::Read) {
                    return Err("a work grant requires read permission".into());
                }
                change_grant(&db, &principal, work, Some(permissions))
            }
            AdminCommand::RemoveGrant {
                db,
                principal,
                work,
            } => change_grant(&db, &principal, work, None),
            AdminCommand::Permissions { db, principal } => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&policy(&connect(&db, true)?, &principal)?)?
                );
                Ok(())
            }
            AdminCommand::Tokens { db, principal } => {
                let connection = connect(&db, true)?;
                policy(&connection, &principal)?;
                let mut query = connection.prepare(
                    "SELECT id, issued_at, expires_at, revoked_at FROM credentials
                     WHERE principal = ?1 ORDER BY id",
                )?;
                let rows = query.query_map([&principal], |row| {
                    Ok(json!({
                        "id": row.get::<_, i64>(0)?,
                        "issued_at": row.get::<_, i64>(1)?,
                        "expires_at": row.get::<_, Option<i64>>(2)?,
                        "revoked_at": row.get::<_, Option<i64>>(3)?,
                    }))
                })?;
                let metadata = rows.collect::<rusqlite::Result<Vec<Value>>>()?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "principal": principal,
                        "tokens": metadata,
                    }))?
                );
                Ok(())
            }
            AdminCommand::Issue {
                db,
                principal,
                ttl_seconds,
            } => {
                let now = unix_time()?;
                let token = issue(
                    &connect(&db, false)?,
                    &principal,
                    now,
                    expiry(now, ttl_seconds)?,
                )?;
                println!("{token}");
                Ok(())
            }
            AdminCommand::Revoke { db, id } => {
                let changed = connect(&db, false)?.execute(
                    "UPDATE credentials SET revoked_at = ?1 WHERE id = ?2 AND revoked_at IS NULL",
                    params![unix_time()?, id],
                )?;
                if changed != 1 {
                    return Err("unknown or already revoked credential".into());
                }
                Ok(())
            }
            AdminCommand::Rotate {
                db,
                id,
                ttl_seconds,
            } => {
                let mut connection = connect(&db, false)?;
                let transaction =
                    connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let now = unix_time()?;
                let (principal, old_expiry): (String, Option<i64>) = transaction.query_row(
                    "UPDATE credentials SET revoked_at = ?1
                     WHERE id = ?2 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > ?1)
                     RETURNING principal, expires_at",
                    params![now, id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                ).optional()?.ok_or("unknown, expired or revoked credential")?;
                let expires_at = expiry(now, ttl_seconds)?.or(old_expiry);
                let token = issue(&transaction, &principal, now, expires_at)?;
                transaction.commit()?;
                println!("{token}");
                Ok(())
            }
        }
    }
}

pub(super) fn verify_database(path: &Path) -> Result<()> {
    connect(path, true)?;
    Ok(())
}

pub(super) fn authenticate(db: &Path, token: &str) -> Result<Option<AgentPolicy>> {
    if !is_token(token) {
        return Ok(None);
    }
    let digest = Sha256::digest(token.as_bytes());
    let now = unix_time()?;
    let connection = connect(db, true)?;
    let result: Option<(String, String)> = connection
        .query_row(
            "SELECT principals.id, principals.grants
         FROM credentials JOIN principals ON principals.id = credentials.principal
         WHERE digest = ?1 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > ?2)",
            params![digest.as_slice(), now],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    result
        .map(|(principal, grants)| {
            Ok(AgentPolicy {
                principal,
                work: serde_json::from_str(&grants)?,
            })
        })
        .transpose()
}

fn bootstrap(directory: &Path) -> Result<()> {
    let mut builder = DirBuilder::new();
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        builder.mode(0o700);
        options.mode(0o600);
    }
    builder.create(directory)?;
    let path = directory.join("auth.db");
    options.create_new(true).write(true).open(&path)?;
    let connection = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    connection.execute_batch(&format!(
        "PRAGMA synchronous = FULL;
         BEGIN IMMEDIATE;
         CREATE TABLE principals(
             id TEXT PRIMARY KEY,
             grants TEXT NOT NULL DEFAULT '{{}}'
         ) STRICT;
         CREATE TABLE credentials(
             id INTEGER PRIMARY KEY,
             principal TEXT NOT NULL REFERENCES principals(id),
             digest BLOB UNIQUE NOT NULL CHECK(length(digest) = 32),
             issued_at INTEGER NOT NULL,
             expires_at INTEGER,
             revoked_at INTEGER
         ) STRICT;
         PRAGMA application_id = {AUTH_DB_ID};
         COMMIT;"
    ))?;
    Ok(())
}

fn connect(path: &Path, read_only: bool) -> Result<Connection> {
    let flags = if read_only {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    let id: i64 = connection.query_row("PRAGMA application_id", [], |row| row.get(0))?;
    if id != AUTH_DB_ID {
        return Err("expected an authorization database initialized by the auth command".into());
    }
    if !read_only {
        connection.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = FULL;")?;
    }
    Ok(connection)
}

fn require_id(id: &str) -> Result<()> {
    let mut bytes = id.bytes();
    if !bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
        || !bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err("use a canonical ID starting with a lowercase letter and containing only lowercase letters, digits and hyphens".into());
    }
    Ok(())
}

fn policy(connection: &Connection, principal: &str) -> Result<AgentPolicy> {
    let grants: String = connection
        .query_row(
            "SELECT grants FROM principals WHERE id = ?1",
            [principal],
            |row| row.get(0),
        )
        .optional()?
        .ok_or("unknown principal")?;
    Ok(AgentPolicy {
        principal: principal.into(),
        work: serde_json::from_str(&grants)?,
    })
}

fn change_grant(
    db: &Path,
    principal: &str,
    work: String,
    permissions: Option<Vec<Capability>>,
) -> Result<()> {
    let mut connection = connect(db, false)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut policy = policy(&transaction, principal)?;
    if let Some(permissions) = permissions {
        policy.work.insert(work, permissions);
    } else {
        policy.work.remove(&work);
    }
    transaction.execute(
        "UPDATE principals SET grants = ?1 WHERE id = ?2",
        params![serde_json::to_string(&policy.work)?, principal],
    )?;
    transaction.commit()?;
    Ok(())
}

fn unix_time() -> Result<i64> {
    Ok(i64::try_from(
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
    )?)
}

fn expiry(now: i64, ttl: Option<i64>) -> Result<Option<i64>> {
    ttl.map(|seconds| {
        now.checked_add(seconds)
            .ok_or_else(|| "expiration out of range".into())
    })
    .transpose()
}

fn issue(
    connection: &Connection,
    principal: &str,
    now: i64,
    expires_at: Option<i64>,
) -> Result<String> {
    let mut bytes = [0; TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| "OS random source unavailable")?;
    let mut token = String::from(PREFIX);
    for byte in bytes {
        write!(token, "{byte:02x}")?;
    }
    let digest = Sha256::digest(token.as_bytes());
    connection.execute(
        "INSERT INTO credentials(principal, digest, issued_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
        params![principal, digest.as_slice(), now, expires_at],
    )?;
    Ok(token)
}

fn is_token(token: &str) -> bool {
    token.strip_prefix(PREFIX).is_some_and(|suffix| {
        suffix.len() == 2 * TOKEN_BYTES && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

pub(super) fn contains_token(text: &str) -> bool {
    text.match_indices(PREFIX).any(|(index, _)| {
        text.get(index..index + PREFIX.len() + 2 * TOKEN_BYTES)
            .is_some_and(is_token)
    })
}
