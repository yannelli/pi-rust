//! [`Markdown`]: renders Markdown (GFM tables, task lists, code blocks, links, block quotes, and
//! LaTeX math) as styled terminal lines. Parsing follows `marked` 18 like upstream.

mod block;
mod code_blocks;
mod inline;
mod latex_ext;
mod lexer;
mod list;
mod render;
mod rules;
mod table;
mod token;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

use regex::Regex;

use crate::component::Component;
use crate::components::scroll_view::StyleFn;
use crate::line_chunks::{LineChunks, chunks_len, flatten_chunks};
use crate::terminal_image::is_image_line;
use crate::utils::{apply_background_to_line, flatten_lines, js_trim, visible_width, wrap_text_with_ansi};
use token::Token;

pub use code_blocks::{CodeBlockCache, MarkdownCodeBlock, top_level_code_blocks};

/// Syntax highlighting hook: code and optional language to styled lines.
pub type HighlightCodeFn = Rc<dyn Fn(&str, Option<&str>) -> Vec<String>>;

/// Source transform hook: Markdown and the exact width available for content to new Markdown.
pub type MarkdownTransformFn = Rc<dyn Fn(&str, usize) -> String>;

/// Link hook: a link href to the URL a terminal can open, or `None` when the link points nowhere.
pub type ResolveLinkFn = Rc<dyn Fn(&str) -> Option<String>>;

/// The href when a terminal can open it (http, https, mailto and file URLs). Relative paths and
/// placeholders need a resolver that knows the base.
pub fn default_link_url(href: &str) -> Option<String> {
    let scheme = href.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase());
    matches!(scheme.as_deref(), Some("http" | "https" | "mailto" | "file")).then(|| href.to_string())
}

/// Styling of Markdown elements. Each function wraps text in ANSI codes.
#[derive(Clone)]
pub struct MarkdownTheme {
    pub heading: StyleFn,
    pub link: StyleFn,
    pub link_url: StyleFn,
    pub code: StyleFn,
    pub code_block: StyleFn,
    pub code_block_border: StyleFn,
    pub quote: StyleFn,
    pub quote_border: StyleFn,
    pub hr: StyleFn,
    pub list_bullet: StyleFn,
    pub bold: StyleFn,
    pub italic: StyleFn,
    pub strikethrough: StyleFn,
    pub underline: StyleFn,
    /// Highlights code blocks. Without it, each line is styled with `code_block`. A [`Markdown`]
    /// reuses the result for the same code until `invalidate`.
    pub highlight_code: Option<HighlightCodeFn>,
    /// Prefix of each rendered code block line (default two spaces).
    pub code_block_indent: Option<String>,
    /// URL a terminal can open for a link href; links it maps to `None` render as plain text
    /// (default [`default_link_url`]).
    pub resolve_link: Option<ResolveLinkFn>,
    /// Print link targets after the link text also when the terminal makes links clickable.
    pub show_link_urls: bool,
}

/// Text styling applied to all Markdown content unless formatting overrides it.
#[derive(Clone, Default)]
pub struct DefaultTextStyle {
    pub color: Option<StyleFn>,
    /// Background of whole lines, applied after padding.
    pub bg_color: Option<StyleFn>,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub underline: bool,
}

/// Options of [`Markdown`].
#[derive(Clone)]
pub struct MarkdownOptions {
    /// Keep source list markers instead of normalizing them.
    pub preserve_ordered_list_markers: bool,
    /// Keep source backslash escapes instead of normalizing escaped punctuation.
    pub preserve_backslash_escapes: bool,
    /// Transforms the source before parsing, for extension Markdown transformers.
    pub transform: Option<MarkdownTransformFn>,
    /// Render supported LaTeX math as Unicode text (default true).
    pub render_latex: bool,
}

impl Default for MarkdownOptions {
    fn default() -> Self {
        Self {
            preserve_ordered_list_markers: false,
            preserve_backslash_escapes: false,
            transform: None,
            render_latex: true,
        }
    }
}

/// Markdown text with padding (upstream `Markdown`).
pub struct Markdown {
    text: String,
    padding_x: usize,
    padding_y: usize,
    default_text_style: Option<DefaultTextStyle>,
    theme: MarkdownTheme,
    options: MarkdownOptions,
    default_style_prefix: Option<String>,
    /// Rendered chunks and their width. `set_text` and `invalidate` clear it.
    cache: Option<(usize, LineChunks)>,
    /// Tokens depend only on the source, so they survive theme and width invalidation.
    cached_tokens: Option<CachedTokens>,
    /// The last render's top-level blocks by source. While a message streams only its last block
    /// changes, so a render styles and wraps only that block. Each render keeps only the blocks it
    /// used, which drops a streamed block's earlier versions. The rendered chunks share the lines.
    blocks: HashMap<String, RenderedBlock>,
    /// Highlighted code of the block being rendered, only set while `render_block` runs.
    block_highlighted_code: Option<HashMap<(String, String), Vec<String>>>,
}

struct CachedTokens {
    source: String,
    tokens: Rc<Vec<Token>>,
    blocks_share_context: bool,
}

/// A top-level block of the last render, reused by the next render (upstream `RenderedBlock`).
#[derive(Default)]
struct RenderedBlock {
    /// Width and kind of the following block (which decides the spacing) the lines were rendered for.
    width: Option<usize>,
    next_kind: Option<&'static str>,
    lines: Rc<Vec<String>>,
    /// Highlighted lines of the block's code by language and source; they survive a resize or new spacing.
    highlighted_code: HashMap<(String, String), Vec<String>>,
}

/// Trims a streamed partial closing fence so code blocks do not shrink when it completes.
fn trim_partial_closing_fences(tokens: &mut [Token]) {
    match tokens.last_mut() {
        Some(Token::List(list)) => {
            if let Some(item) = list.items.last_mut() {
                trim_partial_closing_fences(&mut item.tokens);
            }
        }
        Some(Token::Blockquote { tokens, .. }) => trim_partial_closing_fences(tokens),
        Some(Token::Code { raw, text, .. }) => {
            let marker_char = match raw.chars().next() {
                Some(c @ ('`' | '~')) => c,
                _ => return,
            };
            let marker_len = raw.chars().take_while(|c| *c == marker_char).count();
            let last_line = raw.rsplit('\n').next().unwrap_or("");
            if marker_len < 3
                || last_line.is_empty()
                || last_line.len() >= marker_len
                || last_line.chars().any(|c| c != marker_char)
            {
                return;
            }
            let kept = text.len().saturating_sub(last_line.len());
            let kept = &text[..block::floor_boundary(text, kept)];
            *text = kept.strip_suffix('\n').unwrap_or(kept).to_string();
        }
        _ => {}
    }
}

// An unclosed comment runs to the end of an HTML block, as in CommonMark, so streamed comments stay hidden.
static HTML_COMMENT_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<!--.*?(?:-->|$)").expect("regex"));

fn strip_html_comments(html: &str) -> std::borrow::Cow<'_, str> {
    HTML_COMMENT_REGEX.replace_all(html, "")
}

/// Removes block HTML tokens that hold only comments, so they render no line. A removed comment between two
/// blank lines, or at the start or end, also drops a blank line, so it leaves no extra gap.
/// See https://github.com/earendil-works/pi/issues/11710.
fn remove_html_comment_blocks(tokens: &mut Vec<Token>) {
    let mut i = tokens.len();
    while i > 0 {
        i -= 1;
        match &mut tokens[i] {
            Token::List(list) => {
                for item in &mut list.items {
                    remove_html_comment_blocks(&mut item.tokens);
                }
            }
            Token::Blockquote { tokens: children, .. } => remove_html_comment_blocks(children),
            Token::Html { raw } if js_trim(&strip_html_comments(raw)).is_empty() => {
                tokens.remove(i);
                let is_space = |token: Option<&Token>| matches!(token, Some(Token::Space { .. }));
                if is_space(tokens.get(i)) && (i == 0 || is_space(tokens.get(i - 1))) {
                    tokens.remove(i);
                } else if i == tokens.len() && i > 0 && is_space(tokens.get(i - 1)) {
                    i -= 1;
                    tokens.remove(i);
                }
            }
            _ => {}
        }
    }
}

impl Markdown {
    pub fn new(
        text: &str,
        padding_x: usize,
        padding_y: usize,
        theme: MarkdownTheme,
        default_text_style: Option<DefaultTextStyle>,
        options: MarkdownOptions,
    ) -> Self {
        Self {
            text: text.to_string(),
            padding_x,
            padding_y,
            default_text_style,
            theme,
            options,
            default_style_prefix: None,
            cache: None,
            cached_tokens: None,
            blocks: HashMap::new(),
            block_highlighted_code: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Change the space around the Markdown without reparsing its source.
    pub fn set_padding(&mut self, horizontal: usize, vertical: usize) {
        self.padding_x = horizontal;
        self.padding_y = vertical;
        self.cache = None;
        // Block lines include the horizontal margins.
        self.blocks.clear();
    }

    pub fn set_text(&mut self, text: &str) {
        self.text = text.to_string();
        self.cache = None;
    }

    /// The tokens of `source` and whether its blocks share lexer context (see `Lexed`).
    fn tokens(&mut self, source: &str) -> (Rc<Vec<Token>>, bool) {
        if let Some(cached) = &self.cached_tokens
            && cached.source == source
        {
            return (cached.tokens.clone(), cached.blocks_share_context);
        }
        let lexer::Lexed { mut tokens, blocks_share_context } = lexer::lex(source);
        trim_partial_closing_fences(&mut tokens);
        remove_html_comment_blocks(&mut tokens);
        let tokens = Rc::new(tokens);
        self.cached_tokens =
            Some(CachedTokens { source: source.to_string(), tokens: tokens.clone(), blocks_share_context });
        (tokens, blocks_share_context)
    }

    /// The highlighted lines of a code block, reused from the block's last render.
    pub(super) fn highlighted_code(
        &mut self,
        highlight: &HighlightCodeFn,
        code: &str,
        lang: Option<&str>,
    ) -> Vec<String> {
        let key = (lang.unwrap_or_default().to_string(), code.to_string());
        if let Some(lines) = self.block_highlighted_code.as_ref().and_then(|cache| cache.get(&key)) {
            return lines.clone();
        }
        let lines = highlight(code, lang);
        if let Some(cache) = &mut self.block_highlighted_code {
            cache.insert(key, lines.clone());
        }
        lines
    }

    /// Renders one top-level block to output lines: wrapped, with margins, and padded or
    /// backgrounded to the width.
    fn render_block(
        &mut self,
        block: &mut RenderedBlock,
        token: &Token,
        next_kind: Option<&'static str>,
        width: usize,
        content_width: usize,
    ) {
        self.block_highlighted_code = Some(std::mem::take(&mut block.highlighted_code));
        let margin = " ".repeat(self.padding_x);
        let mut lines = Vec::new();
        for line in self.render_token(token, content_width, next_kind, None) {
            if is_image_line(&line) {
                lines.push(line);
                continue;
            }
            for wrapped in wrap_text_with_ansi(&line, content_width) {
                lines.push(self.pad_line(&format!("{margin}{wrapped}{margin}"), width));
            }
        }
        block.highlighted_code = self.block_highlighted_code.take().unwrap_or_default();
        flatten_lines(&mut lines);
        block.lines = Rc::new(lines);
        block.width = Some(width);
        block.next_kind = next_kind;
    }

    fn pad_line(&self, line: &str, width: usize) -> String {
        match self.default_text_style.as_ref().and_then(|style| style.bg_color.as_ref()) {
            Some(bg) => apply_background_to_line(line, width, bg.as_ref()),
            None => format!("{line}{}", " ".repeat(width.saturating_sub(visible_width(line)))),
        }
    }
}

impl Component for Markdown {
    fn render(&mut self, width: usize) -> Vec<String> {
        flatten_chunks(self.render_shared(width))
    }

    fn render_chunks(&mut self, width: usize, out: &mut LineChunks) {
        out.extend(self.render_shared(width));
    }

    fn invalidate(&mut self) {
        self.cache = None;
        // The theme may have changed, which changes every styled line and the default style's prefix.
        self.blocks.clear();
        self.default_style_prefix = None;
    }
}

impl Markdown {
    /// The rendered chunks, shared with the cache: top padding, one chunk per block, bottom padding.
    fn render_shared(&mut self, width: usize) -> LineChunks {
        if let Some((cached_width, chunks)) = &self.cache
            && *cached_width == width
        {
            return chunks.clone();
        }

        let content_width = width.saturating_sub(self.padding_x * 2).max(1);
        let text = match &self.options.transform {
            Some(transform) => transform(&self.text, content_width),
            None => self.text.clone(),
        };
        if js_trim(&text).is_empty() {
            self.blocks.clear();
            self.cache = Some((width, Vec::new()));
            return Vec::new();
        }

        let normalized = text.replace('\t', "   ");
        let (tokens, blocks_share_context) = self.tokens(&normalized);
        // Blocks with the same source can render differently when they share lexer context, for
        // example a reference link defined elsewhere. Such texts are rare and render without reuse.
        let reuse_blocks = !blocks_share_context;
        let mut previous = std::mem::take(&mut self.blocks);
        let mut blocks = HashMap::new();
        let mut content = Vec::with_capacity(tokens.len());
        for (index, token) in tokens.iter().enumerate() {
            let next_kind = tokens.get(index + 1).map(Token::kind);
            let reused =
                if reuse_blocks { blocks.remove(token.raw()).or_else(|| previous.remove(token.raw())) } else { None };
            let mut block = reused.unwrap_or_default();
            if block.width != Some(width) || block.next_kind != next_kind {
                self.render_block(&mut block, token, next_kind, width, content_width);
            }
            if !block.lines.is_empty() {
                content.push(block.lines.clone());
            }
            if reuse_blocks {
                blocks.insert(token.raw().to_string(), block);
            }
        }
        self.blocks = blocks;

        let mut chunks = Vec::with_capacity(content.len() + 2);
        if self.padding_y > 0 {
            let empty_line = self.pad_line(&" ".repeat(width), width);
            let mut padding = vec![empty_line; self.padding_y];
            flatten_lines(&mut padding);
            let padding = Rc::new(padding);
            chunks.push(padding.clone());
            chunks.extend(content);
            chunks.push(padding);
        } else {
            chunks = content;
        }
        self.cache = Some((width, chunks.clone()));
        if chunks_len(&chunks) == 0 { vec![Rc::new(vec![String::new()])] } else { chunks }
    }
}
