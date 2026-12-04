//! The same tools, served with a hook around every call: for the private
//! MCP instance the in-app assistant gives to a delegated agent (a vendor
//! CLI such as Claude Code or Codex, which runs its own loop and reaches
//! Clone Studio only through MCP).
//!
//! The hook does not change what a tool does or which tools exist (still
//! exactly [`crate::TOOL_NAMES`], through [`Tools::run`]); it lets the host
//! refuse a call outside a turn, cancel it with the turn, keep the speak-once
//! rule (wait for the assistant's own speech before `speak`, `listen`,
//! `stop_speaking`), and show the call in the conversation.

use async_trait::async_trait;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, JsonObject, ListToolsResult, PaginatedRequestParams,
    ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::tools::{ToolOutput, Tools};

/// A tool call about to run, as a future the hook may run, wrap or drop.
pub type ToolRun<'a> = Pin<Box<dyn Future<Output = ToolOutput> + Send + 'a>>;

/// Wraps every call of a [`HookedTools`] server.
#[async_trait]
pub trait ToolHook: Send + Sync {
    /// Runs (or refuses) the call `name` with `args`. `run` is the tool
    /// itself; not awaiting it means the tool does not run.
    async fn around(&self, name: &str, args: &JsonObject, run: ToolRun<'_>) -> ToolOutput;
}

/// An MCP handler: [`Tools`] with a [`ToolHook`] around each call.
#[derive(Clone)]
pub struct HookedTools {
    tools: Tools,
    hook: Arc<dyn ToolHook>,
}

impl HookedTools {
    pub fn new(tools: Tools, hook: Arc<dyn ToolHook>) -> Self {
        Self { tools, hook }
    }

    /// Runs `name` through the hook; for tests and the MCP handler.
    pub async fn call(&self, name: &str, args: Option<JsonObject>) -> ToolOutput {
        let args = args.unwrap_or_default();
        let tools = self.tools.clone();
        let owned = (name.to_string(), args.clone());
        let run: ToolRun<'_> = Box::pin(async move {
            let (name, args) = owned;
            match tools.run(&name, Some(args)).await {
                Ok(o) => o,
                Err(e) => ToolOutput {
                    is_error: true,
                    summary: format!("Error (invalid): {e}"),
                    structured: None,
                },
            }
        });
        self.hook.around(name, &args, run).await
    }
}

impl ServerHandler for HookedTools {
    fn get_info(&self) -> ServerConfig {
        self.tools.get_info()
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        self.tools.list_tools(request, context).await
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if !crate::TOOL_NAMES.contains(&request.name.as_ref()) {
            return Err(ErrorData::invalid_params(
                format!("Unknown tool: {:?}", request.name),
                None,
            ));
        }
        let out = self.call(&request.name, request.arguments).await;
        Ok(rmcp::model::CallToolResult::from(out).into())
    }
}
