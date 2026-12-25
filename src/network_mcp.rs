//! Official SDK stdio transport; the caller may select scope but never the endpoint.
use crate::network::{Readout, Scope, read};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
        Tool, ToolAnnotations,
    },
    service::RequestContext,
};
use std::num::NonZeroU16;

const TOOL: &str = "network_readout";
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Request {
    scope: Scope,
}

pub struct NetworkServer(pub NonZeroU16);

impl ServerHandler for NetworkServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(
            Implementation::new("ordivon-network-readout", env!("CARGO_PKG_VERSION")),
        )
    }
    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tool=Tool::new(TOOL,"Read aggregate Windows or WSL probe observations from the fixed local primary; this does not establish route readiness or complete discovery.",JsonObject::new())
            .with_input_schema::<Request>().with_output_schema::<Readout>().with_annotations(ToolAnnotations::new().read_only(true).destructive(false).idempotent(true).open_world(false));
        Ok(ListToolsResult::with_all_items(vec![tool]))
    }
    async fn call_tool(
        &self,
        params: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let rejected =
            |reason: &'static str| CallToolResult::error(vec![ContentBlock::text(reason)]).into();
        if params.name != TOOL {
            return Ok(rejected("UNKNOWN_TOOL"));
        }
        let Ok(Request { scope }) = serde_json::from_value(serde_json::Value::Object(
            params.arguments.unwrap_or_default(),
        )) else {
            return Ok(rejected("INVALID_ARGUMENTS"));
        };
        let port = self.0;
        let value = tokio::task::spawn_blocking(move || read(scope, port))
            .await
            .unwrap_or_else(|_| Readout::unavailable(scope));
        let mut result =
            CallToolResult::structured(serde_json::to_value(value).expect("finite observation"));
        result.content.clear();
        Ok(result.into())
    }
}
