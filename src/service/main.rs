mod mcp;

use std::{error::Error, net::SocketAddr, path::PathBuf, sync::Arc};

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use clap::Parser;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;

#[derive(Clone)]
struct Backend {
    store: Arc<dyn contextist::ReadStore>,
    policy: PathBuf,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Query {
    ListWork {},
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
}

impl Backend {
    async fn read(&self, operation: Query) -> Result<Value, Value> {
        let backend = self.clone();
        tokio::task::spawn_blocking(move || {
            let request = serde_json::to_vec(&json!({ "protocol": 1, "operation": operation }))
                .expect("the fixed query schema is serializable");
            let (ok, mut reply) = contextist::agent_read_response(
                backend.store.as_ref(),
                &backend.policy,
                request.as_slice(),
            );
            if ok {
                Ok(reply["result"].take())
            } else {
                Err(reply["error"].take())
            }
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
#[command(about = "Read-only Contextist MCP service")]
struct Options {
    #[arg(long, conflicts_with = "rdf")]
    db: Option<PathBuf>,
    /// Load a Contextist N-Quads dataset into the embedded RDF graph store.
    #[arg(long)]
    rdf: Option<PathBuf>,
    #[arg(long, default_value = "/config/policy.json")]
    policy: PathBuf,
    #[arg(long, default_value = "/config/token")]
    token_file: PathBuf,
    #[arg(long, default_value = "127.0.0.1:8000")]
    bind: SocketAddr,
    /// Allowed HTTP hostname without a port. Defaults to localhost and 127.0.0.1.
    #[arg(long)]
    allow_host: Vec<String>,
}

#[derive(Clone)]
struct Access {
    token: Arc<[u8]>,
    hosts: Arc<[String]>,
}

async fn authenticate(State(access): State<Access>, request: Request, next: Next) -> Response {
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
    let authorized = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .is_some_and(|(scheme, token)| {
            scheme.eq_ignore_ascii_case("bearer")
                && bool::from(access.token.ct_eq(token.as_bytes()))
        });
    if !authorized {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            Json(json!({"error": "unauthorized"})),
        )
            .into_response();
    }
    if headers.contains_key(header::ORIGIN) {
        return (StatusCode::FORBIDDEN, "Origin is not allowed").into_response();
    }
    next.run(request).await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let options = Options::parse();
    let token = std::fs::read_to_string(options.token_file)?;
    let token = token.trim();
    if token.len() < 32 || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(
            "token file must contain at least 32 printable ASCII characters without spaces".into(),
        );
    }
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
    let store: Arc<dyn contextist::ReadStore> = match options.rdf {
        Some(path) => Arc::new(contextist::RdfReader::open(path)?),
        None => Arc::new(contextist::SqliteReader(
            options
                .db
                .unwrap_or_else(|| PathBuf::from("/data/contextist.db")),
        )),
    };
    let backend = Backend {
        store,
        policy: options.policy,
    };
    let app = Router::new()
        .route_service("/mcp", mcp::service(backend, &hosts))
        .layer(middleware::from_fn_with_state(
            Access {
                token: Arc::from(token.as_bytes()),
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
