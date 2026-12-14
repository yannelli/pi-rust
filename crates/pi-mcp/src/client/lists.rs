//! Typed requests: tools, resources, and paginated lists.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value, json};

use super::{McpClient, RequestOptions, validate};
use crate::content::CallToolResult;
use crate::error::McpError;
use crate::http_headers::{ToolHeaderBindings, tool_header_bindings, tool_param_headers};
use crate::stateless::HEADER_MISMATCH_ERROR_CODE;
use crate::types::{
    ListResourceTemplatesResult, ListResourcesResult, ReadResourceResult, Resource, ResourceTemplate, Tool,
};

const MAX_LIST_PAGES: usize = 1_000;

impl McpClient {
    /// Check that the server answers: `ping`, or `server/discover` on the stateless revision, which has
    /// no `ping`.
    pub async fn ping(&self, options: RequestOptions) -> Result<(), McpError> {
        let method = if self.is_stateless() { "server/discover" } else { "ping" };
        self.request(method, None, options).await.map(|_| ())
    }

    /// Every tool, following `nextCursor` through all pages. On the stateless revision over HTTP, tools
    /// whose `x-mcp-header` annotations are invalid are left out and reported through `on_error`.
    pub async fn list_tools(&self, options: RequestOptions) -> Result<Vec<Tool>, McpError> {
        let tools = validate::tools(self.list_all("tools/list", "tools", validate::is_tool, &options).await?)?;
        let sends_headers = {
            let shared = self.inner.shared();
            shared.stateless && shared.transport.as_ref().is_some_and(|transport| transport.sends_headers())
        };
        if !sends_headers {
            return Ok(tools);
        }
        let mut kept = Vec::new();
        let mut headers = HashMap::new();
        for tool in tools {
            match tool_header_bindings(&tool.input_schema) {
                ToolHeaderBindings::Invalid(reason) => {
                    self.inner.emit_error(&McpError::other(format!("Excluded MCP tool \"{}\": {reason}", tool.name)));
                    continue;
                }
                ToolHeaderBindings::Valid(bindings) if !bindings.is_empty() => {
                    headers.insert(tool.name.clone(), bindings);
                }
                ToolHeaderBindings::Valid(_) => {}
            }
            kept.push(tool);
        }
        self.inner.shared().tool_headers = headers;
        Ok(kept)
    }

    /// Every resource, following `nextCursor` through all pages.
    pub async fn list_resources(&self, options: RequestOptions) -> Result<Vec<Resource>, McpError> {
        validate::resources(self.list_all("resources/list", "resources", validate::is_resource, &options).await?)
    }

    /// One page of resources, starting at `cursor`.
    pub async fn list_resources_page(
        &self,
        cursor: Option<&str>,
        options: RequestOptions,
    ) -> Result<ListResourcesResult, McpError> {
        let page = self.list_page("resources/list", "resources", validate::is_resource, cursor, &options).await?;
        Ok(ListResourcesResult { resources: validate::resources(page.items)?, next_cursor: page.next_cursor })
    }

    /// Every resource template, following `nextCursor` through all pages.
    pub async fn list_resource_templates(&self, options: RequestOptions) -> Result<Vec<ResourceTemplate>, McpError> {
        let items = self
            .list_all("resources/templates/list", "resourceTemplates", validate::is_resource_template, &options)
            .await?;
        validate::resource_templates(items)
    }

    /// One page of resource templates, starting at `cursor`.
    pub async fn list_resource_templates_page(
        &self,
        cursor: Option<&str>,
        options: RequestOptions,
    ) -> Result<ListResourceTemplatesResult, McpError> {
        let page = self
            .list_page(
                "resources/templates/list",
                "resourceTemplates",
                validate::is_resource_template,
                cursor,
                &options,
            )
            .await?;
        let resource_templates = validate::resource_templates(page.items)?;
        Ok(ListResourceTemplatesResult { resource_templates, next_cursor: page.next_cursor })
    }

    pub async fn read_resource(&self, uri: &str, options: RequestOptions) -> Result<ReadResourceResult, McpError> {
        validate::read_resource_result(self.request("resources/read", Some(json!({ "uri": uri })), options).await?)
    }

    /// Call a tool. On the stateless revision, arguments the tool marks with `x-mcp-header` go into
    /// `Mcp-Param-*` headers too; when the server reports that they do not match, the tools are listed
    /// again for their current annotations and the call is sent once more.
    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Option<Value>,
        options: RequestOptions,
    ) -> Result<CallToolResult, McpError> {
        let mut params = Map::new();
        params.insert("name".into(), json!(name));
        let headers = || {
            let bindings = self.inner.shared().tool_headers.get(name).cloned();
            bindings.map(|bindings| tool_param_headers(&bindings, arguments.as_ref())).unwrap_or_default()
        };
        if let Some(arguments) = &arguments {
            params.insert("arguments".into(), arguments.clone());
        }
        let params = Value::Object(params);
        let call = |headers| self.request_connected("tools/call", Some(params.clone()), options.clone(), headers);
        match call(headers()).await {
            Err(McpError::Rpc { code, .. }) if code == HEADER_MISMATCH_ERROR_CODE && self.is_stateless() => {
                self.list_tools(RequestOptions { cancel: options.cancel.clone(), ..RequestOptions::default() }).await?;
                validate::call_tool_result(call(headers()).await?)
            }
            result => validate::call_tool_result(result?),
        }
    }

    async fn list_page(
        &self,
        method: &str,
        key: &str,
        is_item: fn(&Value) -> bool,
        cursor: Option<&str>,
        options: &RequestOptions,
    ) -> Result<validate::Page, McpError> {
        let params = cursor.map(|cursor| json!({ "cursor": cursor }));
        validate::list_page(method, key, self.request(method, params, options.clone()).await?, is_item)
    }

    /// Every item of a paginated list method.
    async fn list_all(
        &self,
        method: &str,
        key: &str,
        is_item: fn(&Value) -> bool,
        options: &RequestOptions,
    ) -> Result<Vec<Value>, McpError> {
        let mut items = Vec::new();
        let mut cursors = HashSet::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_LIST_PAGES {
            let page = self.list_page(method, key, is_item, cursor.as_deref(), options).await?;
            items.extend(page.items);
            let Some(next) = page.next_cursor else { return Ok(items) };
            if !cursors.insert(next.clone()) {
                return Err(McpError::other(format!("MCP {method} returned duplicate cursor: {next}")));
            }
            cursor = Some(next);
        }
        Err(McpError::other(format!("MCP {method} exceeded {MAX_LIST_PAGES} pages")))
    }
}
