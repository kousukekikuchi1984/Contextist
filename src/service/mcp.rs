use std::sync::Arc;

use axum::http::request::Parts;
use contextist::AgentOperation;
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListToolsResult,
        PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
    },
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use serde_json::{Value, json};

use super::{Backend, Identity, MAX_REQUEST_BYTES};

#[derive(Clone)]
pub(super) struct Mcp {
    backend: Backend,
    tools: Arc<[Tool]>,
}

pub(super) fn service(
    backend: Backend,
    hosts: &[String],
) -> StreamableHttpService<Mcp, LocalSessionManager> {
    let work = json!({"type": "string", "minLength": 1});
    let revision = json!({"type": "integer", "minimum": 1, "maximum": i64::MAX});
    let mut tools = vec![
        tool(
            "list_work",
            "List initialized work visible to this connection.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "read",
            "Read the current or a saved work revision.",
            json!({
                "work": work, "revision": revision,
                "supplemental_limit": {"type": "integer", "minimum": 0, "maximum": 100},
            }),
            &["work"],
            true,
        ),
        tool(
            "read_evidence",
            "Resolve a saved evidence reference by ID.",
            json!({
                "work": work, "id": {"type": "string", "minLength": 1}, "revision": revision,
            }),
            &["work", "id"],
            true,
        ),
    ];
    if backend.can_write() {
        tools.extend(write_tools());
    }
    let server = Mcp {
        backend,
        tools: Arc::from(tools),
    };
    StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default()
            .with_allowed_hosts(hosts.iter().cloned())
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_max_request_body_bytes(MAX_REQUEST_BYTES),
    )
}

fn tool(
    name: &'static str,
    description: &'static str,
    properties: Value,
    required: &[&str],
    read_only: bool,
) -> Tool {
    let mut schema = json!({
        "type": "object", "properties": properties, "required": required,
        "additionalProperties": false,
    });
    Tool::new(name, description, schema.as_object_mut().unwrap().clone()).with_annotations(
        ToolAnnotations::new()
            .read_only(read_only)
            .open_world(false),
    )
}

fn write_tools() -> Vec<Tool> {
    let text = json!({"type":"string","minLength":1});
    let mut tools = vec![tool(
        "create_work",
        "Initialize an authorized work ID. Add its objectives and constraints with separate writes.",
        json!({"work": text, "title": text, "command_id": text}),
        &["work", "title", "command_id"],
        false,
    )];
    let head = json!({
        "type":"object", "additionalProperties":false, "required":["revision","generation"],
        "properties":{"revision":{"type":"integer","minimum":1},"generation":{"type":"integer","minimum":1}}
    });
    for (name, description, fields, extra_required) in [
        (
            "register_objective",
            "Record an objective for this work.",
            json!({"text":text}),
            &["text"][..],
        ),
        (
            "register_constraint",
            "Record an applicable constraint for this work.",
            json!({"text":text}),
            &["text"][..],
        ),
        (
            "register_evidence",
            "Register a reference to supporting evidence for this work.",
            json!({"source":text}),
            &["source"][..],
        ),
        (
            "record_observation",
            "Record a fact and optionally link evidence already registered in this work.",
            json!({
                "text":text, "category":text, "evidence":{"type":["string","null"],"minLength":1}
            }),
            &["text", "category"][..],
        ),
        (
            "save_checkpoint",
            "Save the recovery point and next action for a replacement agent.",
            json!({"next_step":text}),
            &["next_step"][..],
        ),
        (
            "register_question",
            "Record a question that must be resolved for this work.",
            json!({"text":text}),
            &["text"][..],
        ),
        (
            "resolve_question",
            "Mark an existing question in this work as resolved.",
            json!({}),
            &[][..],
        ),
    ] {
        let mut properties = json!({"work":text, "expected":head, "command_id":text, "id":text});
        properties
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        let mut required = vec!["work", "expected", "command_id", "id"];
        required.extend_from_slice(extra_required);
        tools.push(tool(name, description, properties, &required, false));
    }
    tools
}

fn parse_operation(
    name: &str,
    mut arguments: serde_json::Map<String, Value>,
) -> Result<AgentOperation, ErrorData> {
    let invalid = || ErrorData::invalid_params("Invalid Contextist arguments", None);
    if arguments.contains_key("op") || arguments.contains_key("type") {
        return Err(invalid());
    }
    let value = match name {
        "list_work" | "read" | "read_evidence" | "create_work" => {
            arguments.insert(
                "op".into(),
                json!(if name == "create_work" {
                    "initialize"
                } else {
                    name
                }),
            );
            Value::Object(arguments)
        }
        _ => {
            let work = arguments.remove("work");
            let expected = arguments.remove("expected");
            let command_id = arguments.remove("command_id");
            arguments.insert("type".into(), json!(name));
            json!({"op":"commit", "work":work, "expected":expected, "command_id":command_id, "change":arguments})
        }
    };
    serde_json::from_value(value).map_err(|_| invalid())
}

impl ServerHandler for Mcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("contextist", env!("CARGO_PKG_VERSION")))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tools.iter().find(|tool| tool.name == name).cloned()
    }

    async fn list_tools(
        &self,
        _page: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools.to_vec()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if self.get_tool(&request.name).is_none() {
            return Err(ErrorData::invalid_params(
                "Unknown tool or unexpected arguments",
                None,
            ));
        }
        let identity = context
            .extensions
            .get::<Parts>()
            .and_then(|parts| parts.extensions.get::<Identity>())
            .cloned()
            .ok_or_else(|| ErrorData::internal_error("Missing authenticated request", None))?;
        let operation = parse_operation(&request.name, request.arguments.unwrap_or_default())?;
        let result = match self.backend.execute(identity, operation).await {
            Ok(result) => CallToolResult::structured(result),
            Err(error) => CallToolResult::structured_error(json!({ "error": error })),
        };
        Ok(result.into())
    }
}
