//! Serve callbacks while a control RPC is in flight. Agents can call back before session/new returns.
use super::connection::{Incoming, RpcError};
use super::session::Runtime;
use super::{client, host, updates};
use serde_json::Value;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

impl Runtime {
    pub async fn exchange(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, RpcError> {
        let connection = self.connection.clone();
        let mut incoming = connection.incoming.lock().await;
        let restoring = matches!(method, "session/load" | "session/resume");
        let request = connection.request(method, params, timeout);
        tokio::pin!(request);
        let cancel = CancellationToken::new();
        let _end = cancel.clone().drop_guard();
        loop {
            tokio::select! {
                Some(event)=incoming.recv()=>self.control(event,&cancel,restoring),
                reply=&mut request=>{
                    while let Ok(event)=incoming.try_recv(){ self.control(event,&cancel,restoring); }
                    return reply;
                }
            }
        }
    }

    fn control(&mut self, event: Incoming, cancel: &CancellationToken, restoring: bool) {
        if event.id.is_some() {
            return self.callback(event, cancel);
        }
        if self.notification(&event, restoring) {
            let update = &event.params["update"];
            updates::apply(self, update);
        }
    }

    pub fn callback(&self, event: Incoming, cancel: &CancellationToken) {
        if let Some(id) = event.params["sessionId"].as_str()
            && !self.session_id.is_empty()
            && id != self.session_id
            && !self.activity.is_child(id)
        {
            if let Some(request) = event.id {
                self.connection.respond_error(request, -32002, "Unknown ACP session");
            }
            return;
        }
        if event.method == "mcp/message" {
            if let Some(proxy) = &self.proxy {
                proxy.handle(&self.connection, event);
            } else if let Some(request) = event.id {
                self.connection.respond_error(request, -32002, "Unknown MCP server");
            }
        } else {
            client::handle(&self.connection, &self.client, event, cancel.clone());
        }
    }

    pub fn notice(&self, text: &str) {
        if !self.client.read_only
            && let Some(host) = host::host()
        {
            host.notice(&self.client.pi_session, text);
        }
    }

    /// Only root transcript updates reach the assistant stream.
    pub fn notification(&mut self, event: &Incoming, restoring: bool) -> bool {
        if event.method == "$/cancel_request" {
            if let Some(proxy) = &self.proxy {
                proxy.cancel(&event.params);
            }
            return false;
        }
        let id = event.params["sessionId"].as_str().unwrap_or(&self.session_id);
        let root = (self.session_id.is_empty() && !self.activity.is_child(id)) || id == self.session_id;
        if !root && !self.activity.is_child(id) {
            return false;
        }
        if event.method != "session/update" {
            if root && !self.client.read_only {
                self.vendor_event(&event.method, &event.params);
            }
            return false;
        }
        let update = &event.params["update"];
        let plan = matches!(update["sessionUpdate"].as_str(), Some("plan" | "plan_update" | "plan_removed"));
        // Maintain plans without surfacing one-shot or historical events as live activity.
        if self.client.read_only || restoring || update["_meta"]["kiro"]["replay"] == true {
            if root && plan {
                self.activity.apply(id, update);
            }
            return root;
        }
        if self.activity.apply(id, update) {
            if let Some(host) = host::host() {
                host.activity(&self.client.pi_session, &self.activity.status());
                if plan {
                    host.plan(&self.client.pi_session, &self.activity.plan);
                }
            }
            for notice in self.activity.take_notices() {
                self.notice(&notice);
            }
        }
        if root && update["sessionUpdate"] == "session_info_update" {
            self.session_update(update);
        }
        root
    }
}
