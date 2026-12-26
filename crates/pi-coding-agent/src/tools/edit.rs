//! `edit` tool: exact text replacement with uniqueness checks and a diff in `details`.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{anyhow, bail};
use async_trait::async_trait;
use pi_agent::{AgentTool, AgentToolResult, ToolUpdateCallback};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::edit_diff::{
    AppliedEditsResult, Edit, EditDiff, apply_edits_to_normalized_content, apply_replacements_to_original,
    normalize_to_lf, spawn_edit_diff,
};
use super::file_changes::{SharedFileChangeRecorder, write_recorded};
use super::mutation_queue::with_file_mutation_queues;
use super::operations::{EditOperations, EditToolOptions, describe_error};
use super::path_utils::{PathLookup, Probed, find_existing, local_entry, read_candidates};
use super::{check_aborted, parse_args};

const BOM: char = '\u{FEFF}';

pub struct EditTool {
    cwd: PathBuf,
    operations: Arc<dyn EditOperations>,
    /// Whether `operations` are custom ones, asked about each spelling instead of the local file system.
    custom: bool,
    recorder: Option<SharedFileChangeRecorder>,
}

#[derive(Deserialize)]
struct EditArgs {
    path: String,
    #[serde(default)]
    edits: Vec<Edit>,
}

impl EditTool {
    pub fn new(cwd: PathBuf) -> Self {
        Self::with_options(cwd, EditToolOptions::default())
    }

    pub fn with_options(cwd: PathBuf, options: EditToolOptions) -> Self {
        Self { cwd, operations: options.resolve(), custom: options.operations.is_some(), recorder: options.recorder }
    }
}

fn is_single_edit(value: &Value) -> bool {
    value.get("oldText").is_some_and(Value::is_string) && value.get("newText").is_some_and(Value::is_string)
}

/// Accept edits sent as a JSON string, a single edit object, or legacy top-level oldText/newText.
fn prepare_edit_arguments(mut args: Value) -> Value {
    let Some(obj) = args.as_object_mut() else {
        return args;
    };
    match obj.get("edits") {
        Some(Value::String(raw)) => {
            if let Ok(parsed) = serde_json::from_str::<Value>(raw) {
                if parsed.is_array() {
                    obj.insert("edits".into(), parsed);
                } else if is_single_edit(&parsed) {
                    obj.insert("edits".into(), Value::Array(vec![parsed]));
                }
            }
        }
        Some(single) if is_single_edit(single) => {
            let single = single.clone();
            obj.insert("edits".into(), Value::Array(vec![single]));
        }
        _ => {}
    }
    let legacy = Value::Object(obj.clone());
    if is_single_edit(&legacy) {
        let mut edits = obj.get("edits").and_then(Value::as_array).cloned().unwrap_or_default();
        edits.push(json!({ "oldText": legacy["oldText"], "newText": legacy["newText"] }));
        obj.remove("oldText");
        obj.remove("newText");
        obj.insert("edits".into(), Value::Array(edits));
    }
    args
}

#[async_trait]
impl AgentTool for EditTool {
    fn name(&self) -> &str {
        "edit"
    }

    fn description(&self) -> &str {
        "Edit a single file using exact text replacement. Every edits[].oldText must match a unique, non-overlapping region of the original file. If two changes affect the same block or nearby lines, merge them into one edit instead of emitting overlapping edits. Do not include large unchanged regions just to connect distant changes."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Path to the file to edit (relative or absolute)" },
                "edits": {
                    "type": "array",
                    "description": "One or more targeted replacements. Each edit is matched against the original file, not incrementally. Do not include overlapping or nested edits. If two changes touch the same block or nearby lines, merge them into one edit instead.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "oldText": {
                                "type": "string",
                                "description": "Exact text for one targeted replacement. It must be unique in the original file and must not overlap with any other edits[].oldText in the same call."
                            },
                            "newText": { "type": "string", "description": "Replacement text for this targeted edit." }
                        },
                        "required": ["oldText", "newText"]
                    }
                }
            },
            "required": ["path", "edits"]
        })
    }

    fn prompt_snippet(&self) -> Option<&str> {
        super::builtin_snippet("edit")
    }

    fn prompt_guidelines(&self) -> Vec<String> {
        super::builtin_guidelines("edit")
    }

    fn constrained_sampling(&self) -> Option<Value> {
        Some(super::prefer_json_schema())
    }

    fn prepare_arguments(&self, args: Value) -> anyhow::Result<Value> {
        Ok(prepare_edit_arguments(args))
    }

    async fn execute(
        &self,
        _tool_call_id: &str,
        args: Value,
        cancel: CancellationToken,
        _on_update: ToolUpdateCallback,
    ) -> anyhow::Result<AgentToolResult> {
        let args: EditArgs = parse_args("edit", prepare_edit_arguments(args))?;
        if args.edits.is_empty() {
            bail!("Edit tool input is invalid. edits must contain at least one replacement.");
        }
        let path = args.path.as_str();
        let candidates = read_candidates(path, &self.cwd);
        let places: Vec<PathBuf> = candidates.iter().map(|candidate| candidate.absolute_path.clone()).collect();

        // Queued on every place the path may name, in request order: the lookup runs inside, so an edit and a
        // later write of one file never swap, and other files' mutations don't wait for it.
        with_file_mutation_queues(&places, || async {
            check_aborted(&cancel)?;
            let ops = &self.operations;

            // Find the file, then check it exists and is writable (unless the lookup's probe was that check).
            // Messages and the patch name the spelling found.
            let mut absolute = candidates[0].absolute_path.clone();
            let mut shown = path.to_string();
            let checked: anyhow::Result<()> = async {
                let lookup = if self.custom {
                    let probe = |candidate: PathBuf| async move {
                        ops.access(&candidate).await.map(|()| Some(Probed::Accessible))
                    };
                    find_existing(&candidates, probe, &cancel).await?
                } else {
                    let probe =
                        |candidate| async { local_entry(candidate).await.map(|entry| entry.map(|_| Probed::Entry)) };
                    find_existing(&candidates, probe, &cancel).await?
                };
                absolute = lookup.candidate().absolute_path.clone();
                shown = lookup.candidate().spelling.clone();
                match lookup {
                    PathLookup::Missing { absence: Some(absence), .. } => Err(absence),
                    PathLookup::Found { answer: Probed::Accessible, .. } => Ok(()),
                    _ => ops.access(&absolute).await,
                }
            }
            .await;
            if let Err(error) = checked {
                check_aborted(&cancel)?;
                bail!("Could not edit file: {shown}. {}.", describe_error(&error));
            }
            check_aborted(&cancel)?;
            let buffer = ops
                .read_file(&absolute)
                .await
                .map_err(|e| anyhow!("Could not edit file: {shown}. {}.", describe_error(&e)))?;
            check_aborted(&cancel)?;

            let raw = String::from_utf8_lossy(&buffer);
            let (bom, content) = match raw.strip_prefix(BOM) {
                Some(rest) => (BOM.to_string(), rest),
                None => (String::new(), raw.as_ref()),
            };
            let normalized = normalize_to_lf(content);
            let AppliedEditsResult { base_content, new_content, replacements } =
                apply_edits_to_normalized_content(&normalized, &args.edits, &shown)?;
            // Splice into the original text, so untouched lines keep their line endings. Without any CR
            // the original is the normalized text, and the normalized result is already final.
            let final_content = match content == normalized {
                true => format!("{bom}{new_content}"),
                false => format!("{bom}{}", apply_replacements_to_original(content, &replacements)),
            };
            // Diff before writing, so diff computation cannot fail after the write.
            let EditDiff { diff, first_changed_line, patch } =
                spawn_edit_diff(shown.clone(), base_content, new_content, replacements).await;
            check_aborted(&cancel)?;

            let write = || ops.write_file(&absolute, &final_content);
            write_recorded(self.recorder.as_ref(), &absolute, Some(&buffer), &final_content, write)
                .await
                .map_err(|e| anyhow!("Could not write file: {shown}. {e}"))?;
            check_aborted(&cancel)?;

            let mut details = json!({ "diff": diff, "patch": patch });
            if let Some(line) = first_changed_line {
                details["firstChangedLine"] = json!(line);
            }
            let text = format!("Successfully replaced {} block(s) in {shown}.", args.edits.len());
            Ok(AgentToolResult::text(text).with_details(details))
        })
        .await
    }
}
