//! Built-in tool components drawn by a JavaScript renderer's next() or HTML export.

use std::path::Path;
use std::rc::Rc;

use pi_js::{HostValue, JsError};
use serde_json::json;

use super::ops::{Args, error};
use super::tui_hooks::ToolRenderRequest;
use crate::interactive::renderers::{RendererState, ToolRenderContext, ToolRenderer, ToolResultView, builtin_renderer};

pub(super) fn render(args: &Args) -> Result<HostValue, JsError> {
    let renderer = builtin_renderer(&args.str(0)?);
    let Some(input) = args.json_ref(1) else {
        return Ok(json!(renderer.is_some()).into());
    };
    let renderer = renderer.ok_or_else(|| error("Unknown built-in tool renderer"))?;
    let request: ToolRenderRequest = serde_json::from_value(input.clone()).map_err(error)?;
    let result: Option<ToolResultView> = serde_json::from_value(args.json(2)).map_err(error)?;
    let width = args.u64(3) as usize;
    let lines = request.render_lines(renderer.as_ref(), &mut RendererState::default(), result.as_ref(), width);
    Ok(json!(lines.unwrap_or_default()).into())
}

impl ToolRenderRequest {
    pub(crate) fn render_lines(
        &self,
        renderer: &dyn ToolRenderer,
        state: &mut RendererState,
        result: Option<&ToolResultView>,
        width: usize,
    ) -> Option<Vec<String>> {
        let mut context = ToolRenderContext {
            args: &self.args,
            render_key: self.render_key,
            tool_call_id: &self.tool_call_id,
            invalidate: Rc::new(|| {}),
            state,
            cwd: Path::new(&self.cwd),
            execution_started: self.execution_started,
            args_complete: self.args_complete,
            is_partial: self.is_partial,
            expanded: self.expanded,
            show_images: self.show_images,
            is_error: self.is_error,
            duration_ms: self.duration_ms,
            output_pad: self.output_pad,
        };
        let component = match result {
            None => renderer.render_call(&mut context),
            Some(result) => renderer.render_result(result, &mut context)?,
        };
        Some(component.borrow_mut().render(width))
    }
}
