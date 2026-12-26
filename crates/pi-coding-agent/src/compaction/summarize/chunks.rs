//! Fold oversized conversations into one checkpoint without persisting intermediate summaries.

use pi_ai::{Model, StopReason, Usage, is_context_overflow};

use super::{
    SUMMARIZATION_SYSTEM_PROMPT, SummarizationOptions, checked_text, combine_usage, complete_summarization,
    request_options, summarization_context,
};

// Leave room for dense text and the response. A provider can still count more tokens than estimated.
fn prompt_budget(model: &Model) -> usize {
    match model.context_window {
        0 => usize::MAX,
        window => usize::try_from(window.saturating_mul(2)).unwrap_or(usize::MAX),
    }
}

fn chunk_end(text: &str, limit: usize) -> usize {
    if text.len() <= limit {
        return text.len();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    // Prefer a message boundary unless a single message takes most of the chunk.
    text[..end].rfind("\n\n[").filter(|&index| index >= end / 2).map_or(end, |index| index + 2)
}

pub(super) async fn summarize_in_parts(
    mut conversation: &str,
    previous: Option<&str>,
    model: &Model,
    options: &SummarizationOptions,
    label: &str,
    prompt: impl Fn(&str, Option<&str>) -> String,
) -> anyhow::Result<(String, Usage)> {
    let mut checkpoint = previous.map(str::to_owned);
    let mut total = None;
    let mut limit = usize::MAX;
    let mut reductions = 0;
    loop {
        anyhow::ensure!(!options.cancel.is_cancelled(), "Compaction cancelled");
        let overhead = SUMMARIZATION_SYSTEM_PROMPT.len() + prompt("", checkpoint.as_deref()).len();
        let available = prompt_budget(model).saturating_sub(overhead).min(limit);
        let end = chunk_end(conversation, available);
        anyhow::ensure!(
            end > 0 || conversation.is_empty(),
            "{label} failed: no room for conversation in the context window"
        );
        let (part, rest) = conversation.split_at(end);
        let context = summarization_context(prompt(part, checkpoint.as_deref()));
        let response = complete_summarization(
            model,
            &context,
            request_options(model, options),
            options.stream_fn.as_ref(),
            options.retry.as_ref(),
            options.on_retry.as_ref(),
        )
        .await;
        anyhow::ensure!(
            response.stop_reason != StopReason::Aborted && !options.cancel.is_cancelled(),
            "Compaction cancelled"
        );
        if is_context_overflow(&response, None) && reductions < 3 && end > 1 {
            limit = end.div_ceil(2);
            reductions += 1;
            continue;
        }
        let (summary, usage) = checked_text(&response, label)?;
        let combined = total.as_ref().map_or(usage, |prior| combine_usage(prior, &usage));
        if rest.is_empty() {
            return Ok((summary, combined));
        }
        total = Some(combined);
        checkpoint = Some(summary);
        conversation = rest;
    }
}
