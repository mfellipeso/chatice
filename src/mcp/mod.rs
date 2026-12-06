//! MCP adapter: exposes the registry as MCP tools over streamable HTTP.
//! Tool names, input schemas and structured outputs are exactly the registry's.

use crate::store::Db;
use crate::tools;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{Value, json};
use std::sync::Arc;

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub struct Mcp {
    db: Db,
}

impl ServerHandler for Mcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("chatice", env!("CARGO_PKG_VERSION")))
            .with_instructions(tools::GUIDE)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = tools::specs()
            .into_iter()
            .map(|s| {
                Tool::new(
                    s.name,
                    s.description,
                    Arc::new(s.schema.as_object().cloned().unwrap_or_default()),
                )
            })
            .collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        req: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let args = Value::Object(req.arguments.unwrap_or_default());
        let result = match tools::call(&self.db, &req.name, args) {
            Ok(v) => CallToolResult::structured(v),
            Err(e) => CallToolResult::structured_error(json!({"error": e})),
        };
        Ok(result.into())
    }
}

/// Stateless JSON transport: every tool is a plain request/response, no sessions needed.
/// DNS-rebinding guard: only loopback and the host of `public_url` are accepted.
pub fn service(db: Db, public_url: &str) -> StreamableHttpService<Mcp, LocalSessionManager> {
    let authority = public_url.split_once("://").map_or(public_url, |(_, r)| r);
    let authority = authority.split('/').next().unwrap_or("");
    let host = authority.rsplit_once(':').map_or(authority, |(h, _)| h);
    StreamableHttpService::new(
        move || Ok(Mcp { db: db.clone() }),
        Arc::default(),
        StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_allowed_hosts(["localhost", "127.0.0.1", "::1", host]),
    )
}
