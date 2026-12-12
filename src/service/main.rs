mod auth;
mod mcp;

use std::{error::Error, net::SocketAddr, path::PathBuf, sync::Arc};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use clap::{Parser, Subcommand};
use contextist::{AgentOperation, AgentPolicy};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;

const MAX_REQUEST_BYTES: usize = 64 * 1024;

#[derive(Clone)]
struct Backend {
    store: Arc<dyn contextist::ReadStore>,
    writer: Option<PathBuf>,
}

#[derive(Clone)]
enum Identity {
    Legacy(Arc<PathBuf>),
    Principal(Arc<AgentPolicy>),
}

impl Backend {
    fn can_write(&self) -> bool {
        self.writer.is_some()
    }

    async fn execute(&self, identity: Identity, operation: AgentOperation) -> Result<Value, Value> {
        let backend = self.clone();
        tokio::task::spawn_blocking(move || match identity {
            Identity::Legacy(path) => {
                let policy = AgentPolicy::load(&path).map_err(|_| {
                    json!({
                        "code": "invalid_policy",
                        "message": "trusted policy could not be loaded",
                        "retryable": false,
                    })
                })?;
                contextist::agent_service_response(backend.store.as_ref(), None, &policy, operation)
            }
            Identity::Principal(policy) => contextist::agent_service_response(
                backend.store.as_ref(),
                backend.writer.as_deref(),
                &policy,
                operation,
            ),
        })
        .await
        .unwrap_or_else(|_| {
            Err(json!({
                "code": "internal",
                "message": "Contextist could not complete the request",
                "retryable": false,
            }))
        })
    }
}

#[derive(Parser)]
#[command(
    about = "Private Contextist MCP service",
    subcommand_negates_reqs = true
)]
struct Options {
    #[command(subcommand)]
    command: Option<Command>,
    #[arg(long, conflicts_with = "rdf")]
    db: Option<PathBuf>,
    /// Load a Contextist N-Quads dataset into the embedded RDF graph store.
    #[arg(long)]
    rdf: Option<PathBuf>,
    #[arg(long, default_value = "/config/policy.json")]
    policy: PathBuf,
    #[arg(long, default_value = "/config/token")]
    token_file: PathBuf,
    /// Read principal credentials and grants from a local authorization database.
    #[arg(long, conflicts_with_all = ["policy", "token_file"])]
    auth_db: Option<PathBuf>,
    /// Expose operational write tools on an explicitly provisioned SQLite database.
    #[arg(long, requires_all = ["db", "auth_db"])]
    write: bool,
    #[arg(long, default_value = "127.0.0.1:8000")]
    bind: SocketAddr,
    /// Allowed HTTP hostname without a port. Defaults to localhost and 127.0.0.1.
    #[arg(long)]
    allow_host: Vec<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Manage credentials and grants locally through filesystem access.
    Auth(auth::Admin),
}

#[derive(Clone)]
enum Credentials {
    Legacy {
        token: Arc<[u8]>,
        policy: Arc<PathBuf>,
    },
    Private(Arc<PathBuf>),
}

#[derive(Clone)]
struct Access {
    credentials: Credentials,
    hosts: Arc<[String]>,
}

async fn authenticate(State(access): State<Access>, mut request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<axum::http::uri::Authority>().ok());
    if !host.is_some_and(|host| {
        access
            .hosts
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(host.host()))
    }) {
        return (StatusCode::BAD_REQUEST, "Invalid Host").into_response();
    }
    let authorization = request.headers_mut().remove(header::AUTHORIZATION);
    let bearer = authorization
        .as_ref()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token);
    let identity = match (access.credentials, bearer) {
        (Credentials::Legacy { token, policy }, Some(bearer))
            if bool::from(token.ct_eq(bearer.as_bytes())) =>
        {
            Some(Identity::Legacy(policy))
        }
        (Credentials::Private(path), Some(bearer)) => {
            let bearer = bearer.to_owned();
            // Forward neither the credential nor the verification database to MCP.
            match tokio::task::spawn_blocking(move || auth::authenticate(&path, &bearer).ok()).await
            {
                Ok(Some(policy)) => policy.map(|value| Identity::Principal(Arc::new(value))),
                _ => {
                    return (
                        StatusCode::SERVICE_UNAVAILABLE,
                        "Authorization store unavailable",
                    )
                        .into_response();
                }
            }
        }
        _ => None,
    };
    let Some(identity) = identity else {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            Json(json!({"error": "unauthorized"})),
        )
            .into_response();
    };
    if request.headers().contains_key(header::ORIGIN) {
        return (StatusCode::FORBIDDEN, "Origin is not allowed").into_response();
    }
    if request.method() == Method::POST {
        let (parts, body) = request.into_parts();
        let Ok(body) = to_bytes(body, MAX_REQUEST_BYTES).await else {
            return StatusCode::PAYLOAD_TOO_LARGE.into_response();
        };
        // Reject embedded private tokens before MCP can echo an ID or parse an argument.
        if auth::contains_token(&String::from_utf8_lossy(&body))
            || (body.contains(&b'\\')
                && serde_json::from_slice::<Value>(&body)
                    .is_ok_and(|value| auth::contains_token(&value.to_string())))
        {
            return (
                StatusCode::BAD_REQUEST,
                "Credentials belong in the Authorization header",
            )
                .into_response();
        }
        request = Request::from_parts(parts, Body::from(body));
    }
    request.extensions_mut().insert(identity);
    next.run(request).await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let options = Options::parse();
    if let Some(Command::Auth(command)) = options.command {
        return command.run();
    }
    let credentials = if let Some(path) = options.auth_db {
        auth::verify_database(&path)?;
        Credentials::Private(Arc::new(path))
    } else {
        let token = std::fs::read_to_string(options.token_file)?;
        let token = token.trim();
        if token.len() < 32 || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(
                "token file must contain at least 32 printable ASCII characters without spaces"
                    .into(),
            );
        }
        Credentials::Legacy {
            token: Arc::from(token.as_bytes()),
            policy: Arc::new(options.policy),
        }
    };
    let hosts = if options.allow_host.is_empty() {
        vec!["127.0.0.1".into(), "localhost".into()]
    } else {
        options.allow_host
    };
    if hosts.iter().any(|host| {
        host.is_empty()
            || !host
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
    }) {
        return Err("use explicit host names or IPv4 addresses".into());
    }
    let mut writer = None;
    let store: Arc<dyn contextist::ReadStore> = match options.rdf {
        Some(path) => Arc::new(contextist::RdfReader::open(path)?),
        None => {
            let database = options
                .db
                .unwrap_or_else(|| PathBuf::from("/data/contextist.db"));
            if options.write {
                contextist::Store::open_current(&database)?;
                writer = Some(database.clone());
            }
            Arc::new(contextist::SqliteReader(database))
        }
    };
    let backend = Backend { store, writer };
    let app = Router::new()
        .route_service("/mcp", mcp::service(backend, &hosts))
        .layer(middleware::from_fn_with_state(
            Access {
                credentials,
                hosts: Arc::from(hosts),
            },
            authenticate,
        ));
    let listener = tokio::net::TcpListener::bind(options.bind).await?;
    eprintln!("Contextist listening on {}", listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        if let Ok(mut terminate) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = terminate.recv() => {},
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
