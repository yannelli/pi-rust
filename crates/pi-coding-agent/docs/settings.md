# Settings

Settings load from `<agent dir>/settings.json` (normally `~/.pi/agent/settings.json`). A trusted project's `.pi/settings.json` overrides global values. In a git worktree, see [Git worktrees](#git-worktrees).

Add `"$schema": "https://pi-rust.com/schemas/settings.schema.json"` to `settings.json` for validation and completion in your editor. The schema lists every upstream and pi-rust key.

## List overflow

`listOverflow` (pi-rust) sets how selectable TUI lists show long items. Set it in `settings.json`, or change **List overflow** in `/settings`. Menu changes save globally and apply at once; a trusted project's value wins.

```json
{
  "listOverflow": "wrap"
}
```

| Value | Behavior |
| --- | --- |
| `"truncate"` (default) | Keep one line per item and show `…` when text does not fit. |
| `"wrap"` | Continue long items on following lines, aligned under the item's text. The viewport keeps the selected item together. Mouse clicks on continuation lines select that item. |
| `"scroll"` | Truncate other items. Pause for one second, scroll the selected item's overflowing text horizontally, pause at the end, return to the start, and repeat. |

`PI_REDUCED_MOTION=1` makes `"scroll"` behave as `"truncate"`. The scroll timer runs while an overflowing selected row is rendered and stops when it fits or the list closes.

It applies to:

- Command and extension selection menus.
- Settings and config resources.
- Sessions, the session tree, and user messages.
- Model and provider selectors.
- The extensions browser.

Native extensions can read the same key with `host.settings::<String>("listOverflow")` and fit their own lists.

## Provider identity

`providerIdentity` (pi-rust) sets how requests to model providers identify the client. Set it in `settings.json`, or change **Provider identity** in `/settings`. A trusted project's value overrides the global one.

```json
{
  "providerIdentity": "pi-rust"
}
```

| Value | `User-Agent` | Attribution |
| --- | --- | --- |
| `"pi"` (default) | `pi/<upstream version> (<platform>; rust; <arch>)`. The version is the upstream pi release that pi-rust has parity with (`syncedVersion` in [`docs/parity/upstream.json`](../../../docs/parity/upstream.json)). | pi, `https://pi.dev` |
| `"pi-rust"` | `pi-rust/<pi-rust version> (<platform>; rust; <arch>)` | pi-rust, `https://pi-rust.com` |

Attribution headers, such as OpenRouter's `HTTP-Referer` and `X-OpenRouter-Title`, are sent only while install telemetry is on (`enableInstallTelemetry` or `PI_TELEMETRY=1`). Requests that pi-rust makes to its own services, such as the version check, always send the pi-rust version.

## Release channel

`releaseChannel` (pi-rust) picks the releases pi updates to: `"stable"` (default), `"nightly"`, or `"dev"`. Set it in the global `settings.json`, or change **Release channel** in `/settings`. Project settings cannot change it, and `PI_RELEASE_CHANNEL` overrides it. See [Release channels](install.md#release-channels).

## Session sharing

`/share` uploads the current session. By default it works as in upstream pi: Radius when you are signed in to it, else a secret GitHub gist viewed on pi.dev. The first `/share` in interactive mode asks where to send sessions:

- **pi.dev** (the default) sets `sessionShareDestination` to `"auto"` and `sessionShareViewer` to `"pi.dev"`.
- **pi-rust.com** sets `sessionShareDestination` to `"pi-rust"` and `sessionShareViewer` to `"pi-rust"`.

pi asks until either setting is set. Esc cancels that share and saves nothing, so the next `/share` asks again. pi never asks at startup; print, JSON, and RPC modes use the pi.dev default.

`sessionShareDestination` sets where shares go. Set it in `settings.json`, or change **Session share destination** in `/settings`.

| Value | Behavior |
| --- | --- |
| `"auto"` (default) | Radius when the `radius` provider has a credential, else a secret GitHub gist, as upstream pi. With `sessionShareViewer` set to `"pi-rust"`, your pi-rust.com account comes first when you are signed in. |
| `"pi-rust"` | Your pi-rust.com account. If you are not signed in, `/share` signs you in first. |
| `"radius"` | A Radius artifact. Run `/login radius` first. |
| `"gist"` | A secret GitHub gist, created with the `gh` CLI. |

A pi-rust.com share uploads the same HTML export as a gist share, up to 25 MiB, and shows `Share URL: <url>`. The share title is the session name, or `Pi session`.

To sign in, `/share` shows a code and a sign-in URL. Press Enter to open the page and copy the code, then approve the code on pi-rust.com. Esc cancels. The code expires after the time the service sets. pi saves the token in `<agent dir>/pi-rust-account.json`, readable only by you, and not in `auth.json`. If pi-rust.com rejects the token, pi deletes the file, and the next `/share` signs you in again. To sign out, run `/logout` and choose **pi-rust.com**. pi revokes the token on pi-rust.com and deletes the file.

Two pi-rust settings apply to shares on your pi-rust.com account:

| Setting | Values | Effect |
| --- | --- | --- |
| `sessionShareExpiry` | `"never"` (default), `"1h"`, `"1d"`, `"7d"`, `"30d"` | pi-rust.com deletes the share after this time. |
| `sessionShareVisibility` | `"link"` (default), `"private"` | `"link"`: anyone with the link can open it. `"private"`: only you, signed in to pi-rust.com. |

After a share, pi shows the expiry and visibility under the URL when they are not the defaults. At [pi-rust.com/account](https://pi-rust.com/account/) you can change both later, and rename, download, and delete shares. Search engines do not index shares.

`sessionShareViewer` sets the page that gist links open:

| Value | Link |
| --- | --- |
| `"pi.dev"` (default) | `https://pi.dev/session/#<gist id>`, as upstream pi |
| `"pi-rust"` | `https://pi-rust.com/session/#<gist id>` |

Environment variables:

- `PI_SHARE_URL` replaces the share service origin `https://pi-rust.com` for sign-in and uploads.
- `PI_SHARE_VIEWER_URL` replaces the gist viewer base URL, whatever `sessionShareViewer` says.

## Git worktrees

In a linked git worktree (`git worktree add`), pi reads each project entry from the worktree. It uses the main checkout's copy at the same path only when the worktree does not have the entry. So untracked project settings, such as a git-ignored `.pi/settings.json` or `.pi/mcp.json`, apply in every worktree of the repository.

- Files: `.pi/settings.json`, `.pi/mcp.json`, `.pi/SYSTEM.md`, and `.pi/APPEND_SYSTEM.md`.
- Folders: `.pi/skills`, `.pi/prompts`, `.pi/extensions`, and `.pi/themes`. A folder in the worktree replaces the main checkout's folder of the same name.
- Relative package and resource entries, `pi config` overrides, and project package installs resolve from the folder of the `settings.json` that applies. A change to project settings in a worktree without its own file updates the main checkout's file.
- A saved trust decision for a folder in the worktree wins. Otherwise the decision for the main checkout (or its closest parent) applies, then the decisions for the parents of the worktree folder.
- Native extensions read `.pi/ext/<name>.json` with the same fallback.
