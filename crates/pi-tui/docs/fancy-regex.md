# fancy-regex in the markdown lexer

Created: 2026-11-21. Last updated: 2026-11-21.

The markdown lexer in `crates/pi-tui/src/components/markdown/` uses `fancy-regex` 0.19 for the marked rules that need lookaround or backreferences. The crate behavior below was read from the 0.19.2 code (`src/lib.rs`, `src/vm.rs`) and measured.

## Rules for markdown code

- Do not call `replace`, `replace_all`, or `replacen` on a fancy rule. They call `try_replacen(...).unwrap()` and panic on an engine error. Use `rules::replace_all`, which returns the text unchanged on an error.
- For single matches use the `rules.rs` helpers `captures`, `is_match`, and `captures_anywhere`. They treat an engine error as no match.
- A tokenizer that returns `None` stops the inline loop, which drops the rest of the source. A rule that matches all input, such as `INLINE_TEXT`, needs a fallback for an engine error. `inline_text` falls back to a word-aligned prefix of at most 64 KB (`TEXT_CHUNK_BYTES`).
- The rules use the default backtrack limit of 1M. Do not use the `seek` builder option: the crate marks it experimental, and its docs say it can skip matches.

## How the backtrack limit works

- The limit applies to one search call. The VM counts backtracks for the full unanchored scan and does not reset the count at each start position.
- On plain prose the marked rules use fewer than 4 backtracks per byte, so `BLOCK_SKIP`, `REFLINK_SEARCH`, and `INLINE_TEXT` fail at about 300 KB of text with no code span, link, or tag. Each match starts a new search, so text with many code spans gets farther.
- `find_iter` and `captures_iter` stop after the first `Err`, so loops that use `.flatten()` or `break` on an error end.

## What a long paragraph does

| Input of about 420 KB | Rules that fail | Result |
| --- | --- | --- |
| One line of prose | `BLOCK_SKIP`, `INLINE_TEXT` | All text renders |
| 11,700 lines of prose, no blank line | `BLOCK_SKIP`, `INLINE_TEXT` | All text renders |

`PARAGRAPH` and `LHEADING` did not fail on these inputs. When `BLOCK_SKIP` fails, the lexer does not mask code spans, links, and tags in that paragraph, so an emphasis delimiter inside a code span can pair with one outside it.

## How the chunk split was checked

The `INLINE_TEXT` lookaheads (`http`, `www.`, email, and two spaces before a newline) cannot cross whitespace, so a prefix that ends at the start of a word gives the same tokens. With every text run forced through 16-byte chunks, all 63 markdown and LaTeX tests passed.
