//! One tool call with its streaming and final result (upstream `components/tool-execution.ts`).
//! Built-in tools draw through their renderers; other known tools get a generic header and text
//! output; unknown tools show their name, JSON arguments, and output.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use pi_ai::ContentBlock;
use pi_tui::components::StyleFn;
use pi_tui::components::image::{ImageOptions, ImageTheme};
use pi_tui::line_chunks::{LineChunks, blank_line_chunk, chunks_len, flatten_chunks};
use pi_tui::terminal_image::get_capabilities;
use pi_tui::{
    BoxComponent, Component, ComponentRef, Container, Image, MouseRegion, MouseResponse, Text, Tui, TuiMouseButton,
    TuiMouseEvent, TuiMouseEventResult, TuiMouseEventType, component,
};
use serde_json::Value;

use super::expanded_result::ExpandedResult;
use super::fullscreen_chat::RowCache;
use crate::extensions::JsComponent;
use crate::interactive::renderers::{
    RendererState, ToolRenderContext, ToolRenderer, ToolResultExpander, ToolResultView, format_tool_call_with_args,
    get_text_output, more_lines_hint, text,
};
use crate::theme::{ThemeBg, ThemeColor, theme};

const FALLBACK_PREVIEW_LINES: usize = 10;

/// Display options from the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolExecutionOptions {
    pub show_images: bool,
    pub image_width_cells: usize,
    pub output_pad: usize,
}

impl Default for ToolExecutionOptions {
    fn default() -> Self {
        Self { show_images: true, image_width_cells: 60, output_pad: 1 }
    }
}

/// How a tool is drawn.
#[derive(Clone)]
pub enum ToolDisplay {
    /// A built-in renderer.
    Renderer(Rc<dyn ToolRenderer>),
    /// A registered tool without renderers: generic header and text output.
    Generic,
    /// A tool the session does not know.
    Unknown,
}

struct ImageEntry {
    data: String,
    mime_type: String,
    width_cells: usize,
    component: ComponentRef,
}

// Keep the fields read on every offscreen cache hit together.
#[derive(Default)]
struct ToolCache {
    /// Set by the render context's `invalidate`, consumed on the next render.
    dirty: Arc<AtomicBool>,
    row: RowCache,
    cacheable: bool,
    /// `update_args` ran since the last display update; the next render applies it.
    args_pending: bool,
}

static NEXT_RENDER_KEY: AtomicU64 = AtomicU64::new(1);

pub struct ToolExecutionComponent {
    pub(in crate::interactive) entry_id: Option<String>,
    pub(in crate::interactive) timestamp: Option<i64>,
    render_key: u64,
    pub(in crate::interactive) releases: Option<Rc<RefCell<Vec<u64>>>>,
    pub(in crate::interactive) tool_name: String,
    tool_call_id: String,
    pub(in crate::interactive) args: Value,
    options: ToolExecutionOptions,
    display: ToolDisplay,
    cwd: PathBuf,
    tui: Tui,
    pub(in crate::interactive) execution_started: bool,
    pub(in crate::interactive) args_complete: bool,
    pub(in crate::interactive) is_partial: bool,
    expanded: bool,
    pub(in crate::interactive) result: Option<ToolResultView>,
    state: RendererState,
    content_box: Rc<RefCell<BoxComponent>>,
    content_text: Rc<RefCell<Text>>,
    /// Holds the call and result of a renderer that draws its own frame (`renderShell: "self"`).
    self_container: Rc<RefCell<Container>>,
    self_height: Cell<usize>,
    images: Vec<ImageEntry>,
    cache: ToolCache,
    clicked: Rc<Cell<bool>>,
    has_result: Rc<Cell<bool>>,
    /// Draws the expanded body of a final result when an extension claims it.
    expander: Option<Rc<dyn ToolResultExpander>>,
    /// First line in view of the expanded body; back to 0 on collapse.
    expanded_offset: Rc<Cell<usize>>,
}

// Arbitrary JS components can change on a plain TUI redraw without invalidating the tool.
fn can_cache(component: &ComponentRef) -> bool {
    let component = component.borrow();
    let Some(js) = component.as_any().downcast_ref::<JsComponent>() else { return true };
    js.js()
        .blocking_get("__piInvalidatesTool")
        .is_ok_and(|value| value.as_json().and_then(Value::as_bool) == Some(true))
}

fn bg(token: ThemeBg) -> StyleFn {
    Rc::new(move |text: &str| theme().bg(token, text))
}

impl Drop for ToolExecutionComponent {
    fn drop(&mut self) {
        if let Some(releases) = &self.releases {
            releases.borrow_mut().push(self.render_key);
        }
    }
}

impl ToolExecutionComponent {
    pub fn new(
        tool_name: &str,
        tool_call_id: &str,
        args: Value,
        options: ToolExecutionOptions,
        display: ToolDisplay,
        tui: &Tui,
        cwd: PathBuf,
    ) -> Self {
        let cache = ToolCache::default();
        let redraw_dirty = Arc::downgrade(&cache.dirty);
        let waker = pi_tui::ui_loop::waker();
        let state = RendererState::live(move || {
            if let Some(dirty) = redraw_dirty.upgrade() {
                dirty.store(true, Ordering::Relaxed);
                waker.request_render();
            }
        });
        let mut component = Self {
            tool_name: tool_name.to_string(),
            tool_call_id: tool_call_id.to_string(),
            render_key: NEXT_RENDER_KEY.fetch_add(1, Ordering::Relaxed),
            releases: None,
            timestamp: None,
            entry_id: None,
            args,
            options,
            display,
            cwd,
            tui: tui.clone(),
            execution_started: false,
            args_complete: false,
            is_partial: true,
            expanded: false,
            result: None,
            state,
            content_box: component(BoxComponent::new(1, 1, Some(bg(ThemeBg::ToolPendingBg)))),
            content_text: component(Text::new("", 1, 1).with_custom_bg_fn(Some(bg(ThemeBg::ToolPendingBg)))),
            self_container: component(Container::new()),
            self_height: Cell::new(0),
            images: Vec::new(),
            cache,
            clicked: Rc::default(),
            has_result: Rc::default(),
            expander: None,
            expanded_offset: Rc::default(),
        };
        component.update_display();
        component
    }

    pub(in crate::interactive) fn extension_row(&self) -> Value {
        serde_json::json!({
            "kind": "tool", "renderKey": self.render_key, "toolName": self.tool_name, "toolCallId": self.tool_call_id,
            "args": self.args, "argsComplete": self.args_complete, "cwd": self.cwd,
            "executionStarted": self.execution_started, "isPartial": self.is_partial, "expanded": self.expanded,
            "result": self.result.as_ref().map(|r| serde_json::json!({
                "content": r.content, "details": r.details, "isError": r.is_error, "durationMs": r.duration_ms
            }))
        })
    }

    pub fn tool_call_id(&self) -> &str {
        &self.tool_call_id
    }

    /// Show new partial arguments. Applied at the next render, so a call streaming many argument
    /// deltas between two frames runs its renderer once per frame, not once per delta (upstream #9265).
    pub fn update_args(&mut self, args: Value) {
        self.args = args;
        self.cache.args_pending = true;
        self.tui.request_render(false);
    }

    pub fn mark_execution_started(&mut self) {
        self.execution_started = true;
        self.update_display();
        self.tui.request_render(false);
    }

    pub fn set_args_complete(&mut self) {
        self.args_complete = true;
        self.update_display();
        self.tui.request_render(false);
    }

    pub fn update_result(&mut self, result: ToolResultView, is_partial: bool) {
        self.result = Some(result);
        self.is_partial = is_partial;
        self.has_result.set(true);
        self.update_display();
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    pub fn set_expanded(&mut self, expanded: bool) {
        self.expanded = expanded;
        if !expanded {
            self.expanded_offset.set(0);
        }
        self.update_display();
    }

    pub(in crate::interactive) fn refresh_display(&mut self, resolve: impl FnOnce(&str) -> ToolDisplay) {
        self.display = resolve(&self.tool_name);
        self.self_container.borrow_mut().clear();
        self.content_box.borrow_mut().clear();
        self.update_display();
    }

    pub fn set_result_expander(&mut self, expander: Option<Rc<dyn ToolResultExpander>>) {
        self.expander = expander;
        self.update_display();
    }

    /// The extension's expanded body of a final result, height-limited, when one claims it.
    fn expanded_body(&self, state: &mut RendererState) -> Option<ComponentRef> {
        let expander = self.expander.clone().filter(|_| self.expanded && !self.is_partial)?;
        let result = self.result.clone()?;
        let (args, cwd) = (self.args.clone(), self.cwd.clone());
        let (body, max_height) = expander.expand(&self.tool_name, &result, &mut self.context(state, &args, &cwd))?;
        let wheel = self.tui.mode() == pi_tui::TuiMode::Fullscreen;
        Some(component(ExpandedResult::new(body, max_height, self.expanded_offset.clone(), wheel)))
    }

    pub fn set_output_pad(&mut self, padding: usize) {
        self.options.output_pad = padding;
        self.update_display();
    }

    pub fn set_show_images(&mut self, show: bool) {
        self.options.show_images = show;
        self.update_display();
    }

    pub fn set_image_width_cells(&mut self, width: usize) {
        self.options.image_width_cells = width.max(1);
        self.update_display();
    }

    fn region(&self, child: ComponentRef) -> ComponentRef {
        let (clicked, has_result) = (self.clicked.clone(), self.has_result.clone());
        component(MouseRegion::new(child, move |event| {
            if !has_result.get() || event.kind != TuiMouseEventType::Click || event.button != TuiMouseButton::Left {
                return None;
            }
            clicked.set(true);
            Some(TuiMouseEventResult::handled())
        }))
    }

    fn result_fallback(&self) -> Option<ComponentRef> {
        let output = get_text_output(self.result.as_ref()?, self.options.show_images);
        if output.is_empty() {
            return None;
        }
        let lines: Vec<&str> = output.split('\n').collect();
        let shown = if self.expanded { lines.len() } else { FALLBACK_PREVIEW_LINES.min(lines.len()) };
        let theme = theme();
        let mut content =
            lines[..shown].iter().map(|line| theme.fg(ThemeColor::ToolOutput, line)).collect::<Vec<_>>().join("\n");
        if lines.len() > shown {
            content.push_str(&more_lines_hint(lines.len() - shown, ""));
        }
        Some(text(&content))
    }

    fn format_unknown(&self) -> String {
        let theme = theme();
        let mut content = theme.fg(ThemeColor::ToolTitle, &theme.bold(&self.tool_name));
        if let Ok(args) = serde_json::to_string_pretty(&self.args) {
            content.push_str(&format!("\n\n{args}"));
        }
        if let Some(result) = &self.result {
            let output = get_text_output(result, self.options.show_images);
            if !output.is_empty() {
                content.push_str(&format!("\n{output}"));
            }
        }
        content
    }

    fn context<'a>(
        &'a self,
        state: &'a mut RendererState,
        args: &'a Value,
        cwd: &'a std::path::Path,
    ) -> ToolRenderContext<'a> {
        let dirty = Arc::downgrade(&self.cache.dirty);
        let tui = self.tui.downgrade();
        ToolRenderContext {
            args,
            tool_call_id: &self.tool_call_id,
            render_key: self.render_key,
            invalidate: Rc::new(move || {
                if let Some(dirty) = dirty.upgrade() {
                    dirty.store(true, Ordering::Relaxed);
                }
                if let Some(tui) = tui.upgrade() {
                    tui.request_render(false);
                }
            }),
            state,
            cwd,
            execution_started: self.execution_started,
            args_complete: self.args_complete,
            is_partial: self.is_partial,
            expanded: self.expanded,
            show_images: self.options.show_images,
            is_error: self.result.as_ref().is_some_and(|result| result.is_error),
            duration_ms: if self.is_partial { None } else { self.result.as_ref().and_then(|r| r.duration_ms) },
            output_pad: self.options.output_pad,
        }
    }

    pub(super) fn row_cache(&mut self) -> Option<&mut RowCache> {
        let cache = &mut self.cache;
        if !cache.cacheable || cache.args_pending || cache.dirty.load(Ordering::Relaxed) {
            return None;
        }
        Some(&mut cache.row)
    }

    fn update_display(&mut self) {
        self.cache.row.clear();
        self.cache.cacheable = !(self.is_partial || self.expanded && self.expander.is_some());
        self.cache.args_pending = false;
        let background = match &self.result {
            _ if self.is_partial => bg(ThemeBg::ToolPendingBg),
            Some(result) if result.is_error => bg(ThemeBg::ToolErrorBg),
            _ => bg(ThemeBg::ToolSuccessBg),
        };
        match self.display.clone() {
            ToolDisplay::Unknown => {
                let mut text = self.content_text.borrow_mut();
                text.set_custom_bg_fn(Some(background));
                text.set_padding_x(self.options.output_pad);
                text.set_text(&self.format_unknown());
            }
            ToolDisplay::Generic => {
                let call = self.region(text(&format_tool_call_with_args(&self.tool_name, &self.args, self.expanded)));
                let body = self.expanded_body(&mut RendererState::default());
                let result = body.or_else(|| self.result_fallback()).map(|result| self.region(result));
                self.fill_box(background, call, result);
            }
            ToolDisplay::Renderer(renderer) => {
                let (args, cwd) = (self.args.clone(), self.cwd.clone());
                let mut state = std::mem::take(&mut self.state);
                let mut call = renderer.render_call(&mut self.context(&mut state, &args, &cwd));
                let result = self.expanded_body(&mut state).or_else(|| {
                    let result = self.result.clone()?;
                    renderer.render_result(&result, &mut self.context(&mut state, &args, &cwd))
                });
                if self.result.is_some() && renderer.refresh_call_after_result() {
                    call = renderer.render_call(&mut self.context(&mut state, &args, &cwd));
                }
                self.state = state;
                self.cache.cacheable =
                    self.cache.cacheable && can_cache(&call) && result.as_ref().is_none_or(can_cache);
                let call = self.region(call);
                let result = result.map(|result| self.region(result));
                if renderer.self_shell() {
                    let mut container = self.self_container.borrow_mut();
                    container.clear();
                    container.add_child(call);
                    if let Some(result) = result {
                        container.add_child(result);
                    }
                } else {
                    self.fill_box(background, call, result);
                }
            }
        }
        self.update_images();
    }

    fn fill_box(&self, background: StyleFn, call: ComponentRef, result: Option<ComponentRef>) {
        let mut content = self.content_box.borrow_mut();
        content.set_bg_fn(Some(background));
        content.set_padding_x(self.options.output_pad);
        content.clear();
        content.add_child(call);
        if let Some(result) = result {
            content.add_child(result);
        }
    }

    fn update_images(&mut self) {
        let previous = std::mem::take(&mut self.images);
        let Some(result) = &self.result else { return };
        if get_capabilities().images.is_none() || !self.options.show_images {
            return;
        }
        let width_cells = self.options.image_width_cells;
        for block in &result.content {
            let ContentBlock::Image { data, mime_type } = block else { continue };
            let index = self.images.len();
            let reused = previous
                .get(index)
                .filter(|old| old.data == *data && old.mime_type == *mime_type && old.width_cells == width_cells)
                .map(|old| old.component.clone());
            let image = reused.unwrap_or_else(|| {
                let theme =
                    ImageTheme { fallback_color: Rc::new(|text: &str| theme().fg(ThemeColor::ToolOutput, text)) };
                let options = ImageOptions { max_width_cells: Some(width_cells), ..ImageOptions::default() };
                component(Image::new(data, mime_type, theme, options, None))
            });
            self.images.push(ImageEntry {
                data: data.clone(),
                mime_type: mime_type.clone(),
                width_cells,
                component: image,
            });
        }
    }
}

impl ToolExecutionComponent {
    fn is_self_shell(&self) -> bool {
        matches!(&self.display, ToolDisplay::Renderer(renderer) if renderer.self_shell())
    }

    /// The renderer's own lines after a blank line, then the images; nothing when both are empty.
    fn render_self_shell(&mut self, width: usize, out: &mut LineChunks) {
        let mut content = Vec::new();
        self.self_container.borrow_mut().render_chunks(width, &mut content);
        let content_len = chunks_len(&content);
        self.self_height.set(content_len);
        if content_len > 0 {
            out.push(blank_line_chunk());
            out.extend(content);
        }
        self.push_image_chunks(width, out);
    }

    fn push_image_chunks(&self, width: usize, out: &mut LineChunks) {
        for image in &self.images {
            out.push(blank_line_chunk());
            image.component.borrow_mut().render_chunks(width, out);
        }
    }
}

impl Component for ToolExecutionComponent {
    fn render(&mut self, width: usize) -> Vec<String> {
        let mut chunks = Vec::new();
        self.render_chunks(width, &mut chunks);
        flatten_chunks(chunks)
    }

    fn render_chunks(&mut self, width: usize, out: &mut LineChunks) {
        if self.cache.dirty.swap(false, Ordering::Relaxed) || self.cache.args_pending {
            self.update_display();
        }
        if self.is_self_shell() {
            return self.render_self_shell(width, out);
        }
        let content: ComponentRef = match self.display {
            ToolDisplay::Unknown => self.content_text.clone(),
            _ => self.content_box.clone(),
        };
        out.push(blank_line_chunk());
        let start = out.len();
        content.borrow_mut().render_chunks(width, out);
        self.self_height.set(chunks_len(&out[start..]));
        self.push_image_chunks(width, out);
    }

    fn handle_mouse(&mut self, event: &TuiMouseEvent) -> Option<MouseResponse> {
        self.cache.row.clear();
        let height = self.self_height.get() as i32;
        if event.y <= 0 || event.y > height {
            return None;
        }
        let inner = TuiMouseEvent { y: event.y - 1, height, ..event.clone() };
        let target: ComponentRef = if self.is_self_shell() {
            self.self_container.clone()
        } else {
            match self.display {
                ToolDisplay::Unknown => self.content_text.clone(),
                _ => self.content_box.clone(),
            }
        };
        let response = pi_tui::dispatch_mouse_event(&target, &inner).map(MouseResponse::Forwarded);
        if self.clicked.take() {
            self.set_expanded(!self.expanded);
        }
        response
    }

    fn invalidate(&mut self) {
        self.self_container.borrow_mut().invalidate();
        self.content_box.borrow_mut().invalidate();
        self.content_text.borrow_mut().invalidate();
        self.update_display();
    }
}

#[cfg(test)]
#[path = "tool_execution_tests.rs"]
mod tests;
