//! Extension components for the TUI: factories registered through `ctx.ui` (custom dialogs,
//! widgets, header, footer, editor, autocomplete) and renderers, and the components they build.
//! Components render in JavaScript; [`JsComponent`] makes one a `pi_tui::Component`.

use std::sync::{Arc, Weak};

use pi_js::{HostValue, JsError, JsRef};
use pi_tui::{Component, ComponentRef, MouseResponse, TuiMouseEvent};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::runner::ExtensionRunner;

/// What a factory builds; the factory's arguments follow upstream for each kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentKind {
    /// `(tui, theme, keybindings, done)`.
    Custom,
    /// `(tui, theme)`.
    Widget,
    /// `(tui, theme, footerData)`.
    Footer,
    /// `(tui, theme)`.
    Header,
    /// `(tui, editorTheme, keybindings)`; the result is an editor component.
    Editor,
    /// `(tui, theme)` — placed to the right of the transcript in fullscreen mode.
    SidePanel,
    /// `(tui, theme)` — placed below the transcript/status area in fullscreen mode.
    BottomBar,
}

/// A component factory an extension handed to the UI. Building runs JavaScript.
#[derive(Clone)]
pub struct ComponentFactory {
    runner: Weak<ExtensionRunner>,
    id: u64,
    target: u64,
    kind: ComponentKind,
}

impl std::fmt::Debug for ComponentFactory {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("ComponentFactory").field("id", &self.id).field("kind", &self.kind).finish()
    }
}

impl ComponentFactory {
    pub(crate) fn new(runner: &Arc<ExtensionRunner>, id: u64, target: u64, kind: ComponentKind) -> Self {
        Self { runner: Arc::downgrade(runner), id, target, kind }
    }

    pub fn kind(&self) -> ComponentKind {
        self.kind
    }

    /// The factory id; a `custom()` overlay is addressed by it.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Call the JavaScript callback `key` with `arg`, such as the `onHandle` of `custom()`.
    pub async fn invoke_callback(&self, key: u64, arg: Value) -> Result<Value, String> {
        let runner = self.runner.upgrade().ok_or("The extension host has shut down")?;
        runner.call_json("invokeCallback", vec![json!(key), arg]).await.map_err(|error| error.message)
    }

    fn args(&self) -> Vec<HostValue> {
        vec![json!(self.id).into(), json!(self.target).into(), Value::Null.into()]
    }

    /// The session target the factory's components belong to.
    pub fn target(&self) -> u64 {
        self.target
    }

    pub(crate) fn runner(&self) -> Weak<ExtensionRunner> {
        self.runner.clone()
    }

    pub(crate) fn host(&self) -> Result<JsRef, String> {
        let runner = self.runner.upgrade().ok_or("The extension host has shut down")?;
        Ok(runner.host().clone())
    }

    /// Build the component, waiting for the JavaScript thread. Call it off that thread, such as
    /// from the TUI; async factories are awaited.
    pub fn create(&self) -> Result<JsComponent, String> {
        let component = self.host()?.blocking_call_method_opt_ref("createComponent", self.args());
        wrap(component, self.kind)
    }

    pub async fn create_async(&self) -> Result<JsComponent, String> {
        let component = self.host()?.call_method_opt_ref("createComponent", self.args()).await;
        wrap(component, self.kind)
    }
}

fn wrap(component: Result<Option<JsRef>, JsError>, kind: ComponentKind) -> Result<JsComponent, String> {
    match component {
        Ok(Some(component)) => Ok(JsComponent::new(component)),
        Ok(None) => Err(format!("The {kind:?} factory returned no component")),
        Err(error) => Err(error.message),
    }
}

/// A `ctx.ui.custom()` call: show the component until its `done` callback delivers a result.
pub struct CustomRequest {
    pub factory: ComponentFactory,
    /// Show it as an overlay above the editor instead of replacing the editor.
    pub overlay: bool,
    /// Upstream `OverlayOptions`, as given.
    pub overlay_options: Option<Value>,
    /// Resolves with the value passed to `done`.
    pub done: oneshot::Receiver<Value>,
    /// The `onHandle` callback, called with the overlay id once the overlay is shown.
    pub handle_key: Option<u64>,
    /// Report pi as blocked on user input: an inline component while it is visible, an overlay
    /// until `done`.
    pub blocked: Option<(pi_tui::program_status::BlockedKind, String)>,
    /// pi-rust `signal`: when cancelled, nothing mounts, or the shown component closes, and the
    /// call resolves without a value.
    pub cancel: CancellationToken,
}

/// A JavaScript component (`render`, optional `handleInput`, `invalidate`, `dispose`). Calls
/// block on the JavaScript thread; a failing call renders nothing.
pub struct JsComponent {
    component: JsRef,
    handles_input: bool,
    handles_mouse: bool,
    wants_key_release: bool,
    focusable: bool,
}

impl JsComponent {
    pub fn new(component: JsRef) -> Self {
        let has = |name: &str| component.blocking_get(name).is_ok_and(|value| !value.is_undefined());
        Self {
            handles_input: has("handleInput"),
            handles_mouse: has("handleMouse"),
            wants_key_release: has("wantsKeyRelease"),
            focusable: has("focused"),
            component,
        }
    }

    /// The JavaScript object, for calling other methods.
    pub fn js(&self) -> &JsRef {
        &self.component
    }

    fn call(&self, method: &str, args: Vec<HostValue>) -> Option<Value> {
        self.component.blocking_call_method(method, args).ok().map(HostValue::into_json)
    }

    /// Call `dispose()` when the component has one.
    pub fn dispose(&self) {
        let _ = self.component.blocking_call_optional_method("dispose", Vec::new());
    }

    /// Call `setExpanded(expanded)` when the component has one (upstream `isExpandable`).
    pub fn set_expanded(&self, expanded: bool) {
        let _ = self.component.blocking_call_optional_method("setExpanded", vec![json!(expanded).into()]);
    }
}

/// Calling a method only when the object has it.
trait OptionalMethod {
    fn blocking_call_optional_method(&self, method: &str, args: Vec<HostValue>) -> Result<(), JsError>;
}

impl OptionalMethod for JsRef {
    fn blocking_call_optional_method(&self, method: &str, args: Vec<HostValue>) -> Result<(), JsError> {
        if let HostValue::Ref(_) = self.blocking_get(method)? {
            self.blocking_call_method(method, args)?;
        }
        Ok(())
    }
}

impl Component for JsComponent {
    fn render(&mut self, width: usize) -> Vec<String> {
        match self.call("render", vec![json!(width).into()]) {
            Some(Value::Array(lines)) => {
                lines.iter().map(|line| line.as_str().unwrap_or_default().to_string()).collect()
            }
            _ => Vec::new(),
        }
    }

    fn handle_input(&mut self, data: &str) {
        if self.handles_input {
            self.call("handleInput", vec![json!(data).into()]);
        }
    }

    fn handle_mouse(&mut self, event: &TuiMouseEvent) -> Option<MouseResponse> {
        if !self.handles_mouse {
            return None;
        }
        let result = self.call("handleMouse", vec![json!(event).into()])?;
        serde_json::from_value(result).ok().map(MouseResponse::Handled)
    }

    fn handles_input(&self) -> bool {
        self.handles_input
    }

    fn wants_key_release(&self) -> bool {
        self.wants_key_release
    }

    fn captures_viewport_input(&self) -> bool {
        self.component
            .blocking_get("capturesViewportInput")
            .is_ok_and(|value| value.as_json().and_then(Value::as_bool) == Some(true))
    }

    fn invalidate(&mut self) {
        let _ = self.component.blocking_call_optional_method("invalidate", Vec::new());
    }

    fn is_focusable(&self) -> bool {
        self.focusable
    }

    fn set_focused(&mut self, focused: bool) {
        let _ = self.component.blocking_set("focused", json!(focused).into());
    }

    fn container_children(&self) -> Option<Vec<ComponentRef>> {
        None
    }
}
