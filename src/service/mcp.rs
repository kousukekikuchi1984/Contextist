use std::sync::Arc;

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

use super::{Backend, Query};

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
    let tools = [
        read_tool(
            "list_work",
            "List initialized work visible to this connection.",
            json!({}),
            &[],
        ),
        read_tool(
            "read",
            "Read the current or a saved work revision.",
            json!({
                "work": work, "revision": revision,
                "supplemental_limit": {"type": "integer", "minimum": 0, "maximum": 100},
            }),
            &["work"],
        ),
        read_tool(
            "read_evidence",
            "Resolve a saved evidence reference by ID.",
            json!({
                "work": work, "id": {"type": "string", "minLength": 1}, "revision": revision,
            }),
            &["work", "id"],
        ),
    ];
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
            .with_max_request_body_bytes(64 * 1024),
    )
}

fn read_tool(
    name: &'static str,
    description: &'static str,
    properties: Value,
    required: &[&str],
) -> Tool {
    let mut schema = json!({
        "type": "object", "properties": properties, "required": required,
        "additionalProperties": false,
    });
    Tool::new(name, description, schema.as_object_mut().unwrap().clone())
        .with_annotations(ToolAnnotations::new().read_only(true).open_world(false))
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
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let mut arguments = request.arguments.unwrap_or_default();
        if self.get_tool(&request.name).is_none() || arguments.contains_key("op") {
            return Err(ErrorData::invalid_params(
                "Unknown tool or unexpected arguments",
                None,
            ));
        }
        arguments.insert("op".into(), Value::String(request.name.into_owned()));
        let query: Query = serde_json::from_value(Value::Object(arguments))
            .map_err(|_| ErrorData::invalid_params("Invalid Contextist arguments", None))?;
        let result = match self.backend.read(query).await {
            Ok(result) => CallToolResult::structured(result),
            Err(error) => CallToolResult::structured_error(json!({ "error": error })),
        };
        Ok(result.into())
    }
}
