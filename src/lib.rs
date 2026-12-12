mod agent;
mod governance;
mod ir;
mod model;
mod provenance;
mod query;
mod rationale;
#[cfg(feature = "graph")]
mod rdf_store;
mod store;

pub use agent::{
    AgentOperation, AgentPolicy, Capability, ReadStore, SqliteReader, agent_read_response,
    agent_response, agent_service_response,
};
pub use ir::handoff_from_ir;
pub use model::{Binding, Release, Snapshot};
pub use provenance::{export_provenance, export_rationale};
pub use query::handoff;
pub use rationale::{Outcome, OutcomeStatus, OutcomeUpdate, RationaleSnapshot};
#[cfg(feature = "graph")]
pub use rdf_store::{RdfReader, export_rdf};
pub use store::{Change, Head, Request, Store};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("work {0} already exists")]
    AlreadyExists(String),
    #[error("work {work} has no saved revision {revision:?}")]
    NotFound { work: String, revision: Option<i64> },
    #[error("stale write: expected {expected:?}, current {current:?}")]
    Stale { expected: Head, current: Head },
    #[error("command ID {0} was already used for a different request")]
    CommandReuse(String),
    #[error("release {0} is already published with different bytes")]
    ReleaseConflict(String),
    #[error("release {0} with the requested digest is not published")]
    Unpublished(String),
    #[error("activation authorization denied: {0}")]
    Unauthorized(&'static str),
    #[error("rationale authorization denied: {0}")]
    RationaleUnauthorized(&'static str),
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

fn require(condition: bool, message: impl FnOnce() -> String) -> Result<()> {
    if !condition {
        return Err(Error::Invalid(message()));
    }
    Ok(())
}
