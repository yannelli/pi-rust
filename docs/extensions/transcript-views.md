# Transcript views

A transcript view folds chat rows under a summary. Open it to restore the rows and controls. Session history, model input, tools, exports and shared HTML stay unchanged.

Only the interactive TUI requests plans. Print, JSON, RPC, SDK and ACP modes accept registrations but ignore transcript UI calls.

## Group tool calls

Copy [tool-groups.js](examples/tool-groups.js) to `.pi/extensions/` and run `/reload`. It groups adjacent tool calls with their assistant rows, keeps `edit` and `write` separate and folds the steps before the final answer when a turn settles.

- **Ctrl+Shift+G** toggles the newest group in this example.
- In fullscreen mode, click a group's first line to toggle it.
- **Ctrl+O** (`app.tools.expand`) opens all groups in either mode. Press it again to restore the defaults.

[sentence-groups.js](examples/sentence-groups.js) summarizes each run of tools in one sentence. It breaks groups at thinking rows and leaves edits, writes and patches visible. Use one example at a time. Folding requires the transcript view API and does not work with unmodified pi-tidy.

## Register a view

```js
export default function (pi) {
  if (typeof pi.registerTranscriptView !== "function") return;
  const remove = pi.registerTranscriptView({
    plan({ turns }) {
      const plans = {};
      for (const turn of turns) {
        const tool = turn.rows.find(row => row.kind === "tool" && row.status === "done");
        if (!tool) continue;
        plans[turn.id] = [{
          id: "call:" + tool.toolCallId, from: tool.id, to: tool.id,
          lines: ["[show] " + tool.toolName], openLines: ["Hide " + tool.toolName],
          regions: [{ line: 0, from: 0, to: 6, action: "inspect" }],
        }];
      }
      return plans;
    },
    onAction(event, { ui }) {
      if (event.action === "inspect") ui.setTranscriptBlock(event.blockId, true);
    },
  });
  pi.registerCommand("remove-view", { handler: () => remove() });
}
```

`pi.registerTranscriptView({ plan, onAction? })` returns an unregister function. Both callbacks take the extension context as their second argument and can return a promise.

`plan` receives `{ width, thinkingHidden, turns }`. `width` counts terminal cells. `thinkingHidden` follows Ctrl+T. Return an object keyed by the supplied turn IDs. Views run concurrently on separate copies of the request. For each turn, pi uses the first plan in extension order.

- Omit an ID or set it to `null` or `undefined` to defer to the next view. Returning `undefined` from `plan` declines all turns.
- Use `[]` to keep the original rows and ignore later plans for that turn.
- Use a list of blocks to group row ranges. Other rows stay visible. Hidden rows do not render.

## Turn and row facts

A turn is `{ id, state, outcome?, rows }`. A prompt or skill starts a turn. A prompt immediately after a skill shares its turn. Rows before the first prompt or skill form a separate turn.

`state` is `running` or `settled`. In a settled turn with assistant rows, the last one determines `outcome`: `completed`, `aborted`, `error` or `length`.

Turn IDs (`"<epoch>.<index>"`) and numeric row IDs expire on chat rebuild. Each row has `kind`, `id` and, when available, a message `timestamp` in milliseconds. Only replayed rows can have a session `entryId`. Spacers have no ID and stay with the next row.

| `kind` | Other fields |
| --- | --- |
| `user` | `skill?` (name) |
| `assistant` | `text` (true for non-whitespace text), `thinking` (number of nonempty runs of consecutive thinking blocks), `toolCalls` (count), `streaming` (boolean), `stopReason` (`stop`, `length`, `toolUse`, `error`, `aborted`, `pending` or `deferred`) |
| `tool` | `toolName`, `toolCallId`, `status` (`pending`, `running`, `done` or `error`), `expanded`, `durationMs?`, `argsPreview?`, `outputLines?`, `images?` |
| `bash` | `status` (`running`, `done`, `error` or `cancelled`), `excluded` |
| `custom`, `entry` | `customType` |
| `summary` | `summary` (`compaction` or `branch`) |
| `notice` | `level?` (`error`, `warning` or `status`); notices can differ on replay |
| `other` | No additional fields |

A call stays `pending` until execution starts, including a replayed call without a result. Partial results count as `running`. `outputLines` counts newlines in the final text. `images` counts result images.

`argsPreview` holds up to four top-level scalar fields (string, number, boolean or null) in at most 512 bytes of JSON. For strings over 120 bytes, pi keeps up to 120 bytes on a character boundary and appends `…`.

Planning requests include only previews of tool arguments. They omit message bodies, tool output and image data. For details, match `tool_call` and `tool_result` events by `toolCallId` or read the resumed branch through `ctx.sessionManager`.

## Blocks

| Field | Meaning |
| --- | --- |
| `id` | 1–64 bytes, unique in the turn. `all` and `last` are reserved. Stable IDs such as `group:` plus the first tool call ID preserve open state across chat rebuilds. |
| `from`, `to` | Inclusive row IDs in order within this turn. Ranges can nest or be disjoint but cannot cross or include a prompt or skill. |
| `lines` | 1–16 lines shown when closed. At least one must have visible width. |
| `openLines?` | Up to 16 header lines above the original rows when open. |
| `open?` | Default open state, `false` when omitted. |
| `indent?` | Prefix of 1–8 cells on each line inside an open block. Nested prefixes add up. Children render at the remaining width. |
| `grow?` | Array containing `"tool"`, `"assistant"` or both. Only the last top-level block in a running turn may grow. |
| `regions?` | Up to 32 clickable ranges on the closed lines or open header. |

Spacers stay above the summary or header. Limit each line and indent to 1 KiB with no carriage returns or newlines. pi clips lines without splitting graphemes, keeps SGR styles and OSC 8 links and strips other controls and escape sequences.

Each turn allows up to 256 blocks and 64 KiB of `lines` and `openLines` combined. When plan text exceeds 8 MiB, pi drops plans for the oldest turns first. Their original rows reappear. Scrolling back can trigger a new request.

`grow` applies only when the block ends at the last row in the requested turn. Matching new rows join until the next plan or the first nonmatching row. An assistant row matches only while it has no text. If it gains text, it and all later rows leave the group. `grow` never adds previously skipped rows. Use the next plan to separate tools by name, such as `edit`.

### Clicks and keyboard

A region is `{ on?, line, from, to, action }`. `on` selects `lines` (default) or `openLines`. `line` indexes that list from zero. Columns count terminal cells after any outer indent (`0 ≤ from < to ≤ 1024`, `to` excluded). `action` is 1–64 bytes. pi handles `toggle`, `open` and `close`. Other actions go to the view's `onAction`:

```js
{ turnId, blockId, action, on, line, col, button, clickCount, shift, alt, ctrl }
```

`button` is `left`, `middle` or `right`. Outside a region, a left click on the first summary or header line toggles the block. Clicking to expand stops auto-scroll and keeps the header in place. Dragging selects text without clicking. The wheel and overlays keep their usual controls. Regular mode does not track the mouse.

`ctx.ui.setTranscriptBlock(id, open)` overrides the plan's open state:

- `id`: a block ID, `"last"` (the last top-level block in the newest turn with blocks) or `"all"`.
- `open`: `true` to open, `false` to close, `"toggle"` to switch or `null` to clear the override.
- `"all"` clears individual overrides. `"all", "toggle"` sets every block to the opposite of the last block's state.
- Priority: individual overrides (including clicks), `"all"`, Ctrl+O expansion, then the plan default. pi keeps up to 4,096 individual IDs and drops the oldest first. Ctrl+O clears both kinds of override.

Use `ctx.ui.refreshTranscript(turnIds?)` for settings changes. Pass turn IDs to refresh specific turns or omit them to refresh the view. Transcript changes trigger updates automatically.

### Updates and errors

pi requests plans asynchronously for changed turns, one batch at a time. Each batch holds up to 64 turns, 2,000 rows and 256 KiB including request overhead. pi skips turns too large for one batch.

On replay, pi queues the newest 512 turns. Fullscreen prioritizes visible and nearby turns and adds older ones as you scroll. Regular mode prioritizes the newest 64 and combines replay updates for up to 300 ms.

Requests for a running turn are at least 100 ms apart, or 500 ms above 500 rows. Settling, registration, a chat rebuild, Ctrl+T or an explicit refresh can trigger an earlier request. Resizing clips lines immediately and refreshes visible turns after 150 ms. Theme changes refresh planned turns. Switching screen modes preserves plans and open states.

Reply within 2 seconds. pi discards late replies. A thrown error, timeout, invalid result type or invalid turn plan counts as one failed cycle. In JS, `plan` must return a turn map or `undefined`, not `null` or an array. pi keeps the last valid plan where it still applies and shows the original rows elsewhere.

pi reports the first error per view after each chat rebuild. After three consecutive failures, pi warns once and disables that view until reload or re-registration. Other views can then plan its turns.

## Composing with other renderers

Editors reading `tui.children` see the grouped chat. Blocks and indented rows appear as native rows. Forward rendering and mouse events through the chat container to preserve click targets.

- To summarize one tool, nest a block with `from` and `to` set to the tool row ID.
- A tool renderer's `ctx.state` belongs to one row. Rebuilding it resets the state even if `toolCallId` stays the same.
- For a custom message or entry button, return a component with `handleMouse` from the renderer. No transcript view is required.
- If a patched message renderer returns `[]`, pi shows the original row.
- Read the live theme through `ctx.ui.theme`. Assigning to either global symbol (`@earendil-works/pi-coding-agent:theme` or `@mariozechner/pi-coding-agent:theme`) does not change the Rust theme.

## Native extensions

Check `initialize.features` for `transcriptView`. Return `"transcriptView": { "actions": true }` to receive planning requests and click notifications. If rows 41–43 precede the final answer in turn `1.4`, reply to `render.transcript` with:

```json
{"plans":{"1.4":[{"id":"run:c1","from":41,"to":43,"lines":["[log] 2 tools · 1 failed"],"regions":[{"line":0,"from":0,"to":5,"action":"log"}]}]}}
```

Clicking `[log]` sends `transcript.action` with `blockId: "run:c1"` and `action: "log"`. Send `ui.transcript.set` with `{ "id": "run:c1", "open": true }` to reveal the rows. For row buttons outside a view, check for `render.actions` and return `renderActions: true`. See the [native protocol](native-protocol.md#renderers).
