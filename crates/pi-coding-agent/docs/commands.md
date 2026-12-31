# Interactive commands

In interactive mode, type `/` to list commands, such as `/login`, `/model`, `/settings`, `/tree`, `/fork`, `/compact`, `/export`, `/share`, `/mcp`, and `/hotkeys`.

Input you send while the agent works joins the queue as steering, which pi sends after the tool calls of the current turn. Follow-ups wait until the agent stops.

| Action | Key | Key on Windows |
| --- | --- | --- |
| Queue your input as a follow-up. | Alt+Enter | Ctrl+Q |
| Send the queued follow-ups now. | Alt+Down | Alt+S |
| Edit the queue. | Alt+Up | Alt+Q |

Alt+Down (Alt+S on Windows) moves the follow-ups to the steering queue without stopping the current turn. To rebind it, set `app.message.sendNow` in `keybindings.json`.

Ctrl+Enter stops the agent and sends your message at once, as Esc then Enter does:

1. pi stops the current turn or compaction, including a long-running tool call.
2. pi sends the queued messages and the editor text as one prompt, separated by blank lines.

A slash command or `!` command in the editor runs as with Enter and does not stop the agent. When the agent is idle, Ctrl+Enter acts as Enter.

To rebind it, set `app.message.interrupt` in `keybindings.json`. Terminals without the Kitty keyboard protocol or modifyOtherKeys send Ctrl+Enter as Enter, or as a new line in Windows Terminal; there, bind a different key. If your `keybindings.json` gives Ctrl+Enter to `tui.input.submit` or `tui.input.newLine`, Ctrl+Enter keeps that action, and `app.message.interrupt` has no key until you set one.

pi-rust adds these commands:

| Command | Effect |
| --- | --- |
| `/clear` | Clears the chat on the screen. The session and the model context do not change. |
| `/diff` | Shows the uncommitted git changes. |
| `/context` | Shows how much of the context window the conversation uses. |
| `/usage` | Shows the subscription limits of the providers that you are logged in to. |
| `/init` | Tells the agent to write an `AGENTS.md` file, or to improve the existing context file. |
| `/review` | Tells the agent to review the uncommitted changes. |
| `/undo` | Restores the files that the edit and write tools changed during the last prompt. |
| `/retry` | Runs the last prompt of the current branch again. |
| `/experimental` | Opens settings for alpha, beta, and experimental features. |
| `/extensions` | Opens a browser for the installed extensions and the marketplace. |
| `/widgets` | Shows all widgets in full, or changes how they collapse. |
| `/fast [on\|off\|status]` | Toggles fast mode, sets it, or checks it for the current provider and model. See [Fast mode](providers.md#fast-mode-pi-rust-extension). |

pi-rust also adds [prompt history](#prompt-history) and Markdown output for upstream pi's `/export`.

## /clear

`/clear` removes the messages from the screen. The session file and the context that the model gets do not change, so the next prompt continues the conversation. To start with an empty context, use `/new`.

- `/clear` runs only when pi is idle. While the agent works, it shows a warning and is not queued.
- In regular mode, `/clear` also erases the terminal scrollback.
- `/reload`, a compaction, and a change to the "Cache miss notices" setting show the conversation again, because pi redraws the chat from the session.
- Upstream pi has no `/clear`; packages such as `pi-clear` add one. An extension command named `clear` replaces this one.

## /diff

`/diff [--stat] [path]` shows the uncommitted git changes in the working directory:

- The `git diff HEAD` stat.
- The untracked files.
- The diff of the staged and unstaged changes.

`--stat` omits the diff. A path limits the output to changes to that path. Output stops at 500 lines, with a note giving the number of hidden lines.

## /context

`/context` shows how much of the current model's context window the conversation uses:

- The model and the window size.
- The tokens in use and their percentage.
- The point where auto-compaction starts.
- A bar of 10 braille cells that fills from left to right in steps of 5%. A cell is empty (`⠀`, U+2800), half (`⡇`), or full (`⣿`). Each part of the context has a different shade of the theme accent, and a cell has the shade of the part that fills its left half.
- A table with the estimated tokens for each part of the context, and the free space. Each row starts with a `⣿` in the shade of its part.

The parts of the context are the system prompt, built-in tools, extension tools, MCP tools, context files, skills, user messages, assistant messages, and tool results. Extension tools are the tools of extensions, packages, the SDK, and built-in extensions other than MCP. Extensions can read the same breakdown with `ctx.getContextBreakdown()`.

The count of tokens in use is the usage that the last response reported, plus estimates for newer messages. Before a response reports usage, the count is an estimate of the next request.

## /usage

`/usage` shows the subscription limits of each of these providers that you are logged in to:

- `anthropic`
- `openai-codex`
- `cursor`
- `xai` (SuperGrok, which includes Grok Build)
- `google-antigravity`

For each window, it shows a bar, the used percentage, and the time to the reset. `/usage <provider>` shows one provider. Each `/usage` fetches the limits again, except while a failed request waits for its `retry-after` time (5 minutes for an HTTP 429 without one) and the login is the same. A provider whose request fails shows the error.

The status line extension (`marketplace:statusline`) shows the limits of the current provider with its `usage` and `usageReset` segments. [Subscription usage limits](../../../docs/providers/usage.md) lists the endpoints.

## /export

`/export [file]` writes the session to an HTML file. If the file name ends in `.jsonl`, it writes JSONL. `pi --export <session.jsonl> [output]` exports a saved session file to HTML.

With either command, an output path ending in `.md` writes the current branch as Markdown:

- A title, the date, the models, the working directory, the tokens, and the cost.
- Each user turn and assistant turn.
- Thinking in collapsed `<details>` blocks.
- Tool calls with their JSON arguments.
- Tool results. Each result stops after 200 lines.

Images become placeholders.

## /init

`/init [instructions]` tells the agent to examine the project in the working directory and write an `AGENTS.md` there, based only on what it finds, with:

- An overview.
- The build, test, and lint commands.
- The code layout.
- The conventions.
- The known problems.

If the directory already has a context file that pi loads (`AGENTS.md`, `CLAUDE.md`, or `AGENTS.override.md`), the agent improves that file instead.

Text after `/init` goes into the prompt as extra instructions. The prompt is a normal message: it shows in the chat, uses the current model, and is saved in the session.

As with other built-in commands, `/init` takes priority over a prompt template or extension command named `init`. It works only in interactive mode.

## /review

`/review [instructions]` tells the agent to review the uncommitted changes in the working directory. The prompt tells the agent to:

1. Run `git status` and `git diff HEAD`.
2. Read the untracked files.
3. Report bugs, risky changes, and missing tests in order of severity, with `path:line` references.

The agent does not change files. Text after `/review` goes in as extra instructions, such as an area to examine or a base branch to compare against. Outside a git repository, `/review` shows an error and sends nothing. As with `/init`, the prompt is a normal message.

## /undo

`/undo` restores the files that the edit and write tools changed during the last prompt: it writes back their earlier content and deletes files the agent created. Run it again to go back one more prompt.

If a file changed after the agent wrote it, for example by you or a bash command, `/undo` skips it and lists it. `/undo` does not change the conversation; use `/tree` to move in it.

Limits:

- It records only edit and write tool changes, not bash commands.
- It keeps checkpoints in memory for the last 20 prompts of the current session.
- It skips files larger than 4 MB.
- It loses all checkpoints when pi stops or you switch sessions.

## /retry

`/retry` runs the last prompt of the current branch again:

1. It moves to the point before that prompt, as `/tree` does.
2. It sends the same text and images as a new prompt.

The new answer starts a new branch. To go back to the old answer, use `/tree`.

`/retry` skips custom messages and prompts from extensions, so it uses the last prompt you sent. pi can tell extension prompts apart only while the session that received them is open, not after a resume. While the agent works or compacts, or before the first prompt, `/retry` shows an error and sends nothing.

## /experimental

`/experimental` lists features marked **Alpha**, **Beta**, or **Experimental** in this build. It appears in command suggestions only when the menu has settings, but you can always type it. Esc returns to the editor.

Type to search and press Enter to change a value. Each setting appears in either `/experimental` or `/settings`; moving it between menus keeps your saved value.

The menu does not need `PI_EXPERIMENTAL=1`. That variable controls the separate `pi experimental` CLI commands.

## /extensions

`/extensions` opens a browser with two tabs:

- **Installed** shows the packages in the `packages` settings first, then the extensions that pi loads. The details of a package show its extensions. A filled dot (●) marks an enabled extension, an empty dot (○) a disabled one.
- **Marketplace** shows the extensions in the latest signed marketplace index. A check mark (✓) shows an installed extension. The [Marketplace](marketplace.md) page gives the index and verification rules.

A row can show the version, the source, `disabled`, and `update available`.

| Key | Action |
| --- | --- |
| Tab, Shift+Tab | Go to the other tab. |
| Typed text | Search the names, IDs, descriptions, sources, and tags. |
| Up, Down, Page Up, Page Down | Select a row. |
| Enter | Show the selected row's details and actions. Use the arrow keys to select an action and Enter to run it. Page Up and Page Down scroll long details. On the Marketplace tab, the details also show [who made the extension](marketplace.md#authors-and-parity). |
| Space | On the Installed tab, enable or disable the selected extension, or all extensions of a package. With text in the search box, Space types a space. |
| Ctrl+I | On the Marketplace tab, install the selected extension. |
| Ctrl+U | Update the selected package. On the Marketplace tab, this applies to an installed extension. A row with `update available` has a newer release. |
| Ctrl+D | Remove the selected package, or the selected installed extension on the Marketplace tab. Press `y` to remove it, or `n` or Esc to cancel. |
| Ctrl+R | Close the browser and reload, as `/reload` does. This key works after a change. |
| Esc | Close the details or clear the search. With an empty search, close the browser. |

Terminals without the Kitty keyboard protocol send Ctrl+I as Tab; there, press Enter and select **Install**.

Changes:

- Install adds `marketplace:<name>` to the `packages` user settings. The [Marketplace](marketplace.md) page gives the files that pi writes.
- Remove deletes the package and removes its source from the settings.
- Enable and disable write the same extension entries in the settings as `pi config`.
- Update moves a marketplace extension to the latest release. A source with a tag stays on its release. Other packages update as `pi update <source>` does.

After a change, the browser shows `Ctrl+R to reload.` Reload to apply the change. While a change runs, the browser shows `busy: changes disabled`, and you cannot start another change or close the browser.

If the marketplace index does not load, for example because the signature is wrong or `PI_OFFLINE=1` is set, the Marketplace tab shows `Marketplace unavailable:` and the error. The Installed tab keeps working.

If an install fails, for example on a wrong SHA-256 digest of the archive, the status line shows `Extension change failed:` and the error. pi installs nothing and leaves the settings unchanged.

## /widgets

Extensions show widgets above and below the editor, such as the todo list, background tasks, subagents, and goals. Together they get a third of the terminal rows. When they need more, each widget shows only its first line and the number of hidden lines. With more widgets than rows in the budget, the last row shows `+N more widgets · /widgets`.

- `/widgets` shows all widgets in full in the chat, each under its key.
- `/widgets collapse` shows one line for each widget.
- `/widgets expand` shows all lines.
- `/widgets auto` collapses the widgets only when they need more rows than the budget.
- Alt+W (`app.widgets.toggle`) changes between the collapsed and the expanded view. On macOS, Option+W sends Alt+W only when the terminal uses Option as Meta.

## /statusline and /terminal-setup

These commands come from marketplace extensions:

| Command | Extension | Install |
| --- | --- | --- |
| `/statusline` | `marketplace:statusline` | `pi install marketplace:statusline` |
| `/terminal-setup` | `marketplace:iterm2` | `pi install marketplace:iterm2` |

Without the extension, the command shows the install command. See [Status line](status-line.md) and [iTerm2 integration](terminal.md#iterm2-integration).

## Prompt history

The interactive editor keeps your prompts from all sessions and projects in `~/.pi/agent/prompt-history.jsonl`, one JSON string per line. On Unix, only you can read the file. A prompt that starts with a space stays out of the file. You can still recall it in the same session.

Up and Down move through the prompts, newest first.

To search the history:

1. Press Ctrl+R to start a reverse search.
2. Type to filter the prompts. The search ignores case.
3. Press Ctrl+R again for the next older match.
4. Press Enter to put the match in the editor without sending it.

Esc returns to your draft.

Settings:

- To turn off the history, set `"promptHistory": {"enabled": false}` in `settings.json`.
- To keep a different number of prompts, set `"maxEntries"`. The default is 1000.
- To use a different key for the search, set `tui.editor.historySearch` in `keybindings.json`.
