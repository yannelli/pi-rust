# Terminal

## Themes

Pick a theme under **Theme** in `/settings`: `system`, `dark`, `light`, or one of these dark palettes:

| Theme | Based on |
| --- | --- |
| `ghostty` | The Ghostty default colors |
| `darcula-islands` | JetBrains Darcula and Islands |
| `nord` | Nord |
| `catppuccin` | Catppuccin Mocha |

## Appearance

`<agent dir>/appearance.json` (normally `~/.pi/agent/appearance.json`) sets the logo, wordmark, and built-in startup header. Updates do not touch the file. A missing or empty file gives the built-in look. Interface colors come from themes, not this file.

```json
{
  "logo": {
    "pixels": ["ttt.", "l.t.", "ll.r", "l..r"],
    "colors": {
      "t": "#DE5E28",
      "l": "#A33B1A",
      "r": "#E6984F"
    }
  },
  "wordmark": {
    "text": "Pi",
    "colors": ["#DE5E28", "#E6984F"]
  },
  "header": {
    "showLogo": true,
    "showVersion": true,
    "showHints": true
  }
}
```

Every field is optional; omitted fields keep their defaults. The example above is the default look.

- `logo.pixels`: rows of one-cell pixels, 1 to 8 rows and 1 to 16 columns of equal width. `.` and whitespace are transparent; any other character takes its color from `logo.colors`. Rows are drawn in pairs with half blocks, so an odd row count pads the last terminal line with transparent pixels. In the built-in logo, `t` is the top bar, `l` the left leg, and `r` the right leg.
- `logo.colors`: maps each pixel character in `logo.pixels` to a color. Each key must be one character other than `.` or whitespace; a partial map merges with the default `t`, `l`, and `r` colors. Colors use the theme forms: `#rgb`, `#rrggbb`, `oklch(...)`, `okhsl(...)`, or an ANSI palette index from 0 to 255.
- `wordmark.text` and `wordmark.colors`: the text fallback for Apple Terminal and for first-time setup when the pixel logo is unsupported. `wordmark.text` has 1 to 32 characters; control characters such as newlines and tabs are rejected. `wordmark.colors` has one color for the whole text or two: the first character uses the first color and the rest use the second. Without `wordmark.colors`, the wordmark follows `logo.colors` `t` and `r`.
- `header.showLogo`, `header.showVersion`, and `header.showHints`: turn the built-in startup header's logo (or wordmark), version, and key hints on or off. All default to `true`.

Unknown fields make `appearance.json` invalid. `$schema` is allowed: set it to `https://pi-rust.com/schemas/appearance.schema.json` for validation and completion in your editor.

For example, a grayscale logo:

```json
{
  "logo": {
    "colors": {
      "t": "#F8F8F8",
      "l": "#C8C8C8",
      "r": "#989898"
    }
  }
}
```

The logo pixels and colors also apply to the first-time setup screen and the 3D logo easter egg. `/reload` reloads `appearance.json`; an invalid file reports a warning and keeps the last valid appearance. An extension that calls `ctx.ui.setHeader` replaces the built-in header, including its appearance settings.

## Notifications

In interactive mode, a run that takes 10 seconds or more ends with a terminal notification titled "pi". The text is "Done" or the error.

| Terminal | Sequence |
| --- | --- |
| Ghostty, WezTerm, foot, and rxvt | OSC 777 |
| kitty | OSC 99 |
| iTerm2 and Windows Terminal | OSC 9 |
| Other terminals, for example tmux and screen | BEL |

In fullscreen mode, pi skips the notification while the terminal reports focus.

Settings:

- `terminal.notifyOnFinish`: `"auto"` (the default), `"osc"`, `"bell"`, or `"off"`.
- `terminal.notifyMinSeconds`: the minimum run time for a notification, in seconds. The default is 10.

## Program resume

pi tells the terminal how to bring the session back after the terminal restarts, with the [Program Resume Protocol (OSC 7577)](https://www.superlogical.com/rex/docs/build/program-resume). Terminals that support it set `OSC7577_TOKEN` in the environment. pi reports only when it is set.

The command is the one pi prints when you quit, such as `pi --session <id>`, run in the session's directory. pi updates it when you start, resume, or fork a session, and once a new session has its first message. A new session has nothing to resume until then, so pi removes the command. Quitting with `Ctrl+D`, `Ctrl+C` twice, or `/quit` removes it too. When the terminal itself closes or restarts, pi keeps it.

pi removes `OSC7577_TOKEN` from the environment of every process it starts, so shells, editors, and extension processes cannot replace its command or register their own. Whether and when the terminal resumes a command is up to the terminal.

## iTerm2 integration

The iTerm2 integration is the `marketplace:iterm2` extension; earlier pi-rust versions had it built in. It:

- Sets the tab color from the agent state.
- Shows a badge with the session name.
- Sets user variables.
- Requests attention when a run finishes.
- Adds `/terminal-setup`.

To install it:

```bash
pi install marketplace:iterm2
```

The extension reads `terminal.iterm2` in `~/.pi/agent/settings.json`, so an existing setting keeps working. Its documentation is in [yannelli/pi-rust-extensions](https://github.com/yannelli/pi-rust-extensions).

When `terminal.iterm2` is on and the extension is not installed, interactive mode asks once at startup to install it, with the choices **Install**, **Not now**, and **Do not ask again**. Without the extension, `/terminal-setup` shows the install command. iTerm2 inline images (`terminal.images`) are part of pi and need no extension.
