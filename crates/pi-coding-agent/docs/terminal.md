# Terminal

## Themes

To select a harness theme, open `/settings` and select Theme. The themes are `system`, `dark`, and `light`, plus these added dark palettes:

| Theme | Based on |
| --- | --- |
| `ghostty` | The Ghostty default colors |
| `darcula-islands` | JetBrains Darcula and Islands |
| `nord` | Nord |
| `catppuccin` | Catppuccin Mocha |

## Appearance

The logo, wordmark, and built-in startup header come from `<agent dir>/appearance.json` (normally `~/.pi/agent/appearance.json`). The file is not part of the binary, so its settings survive updates. A missing or empty file gives the built-in look; interface colors still come from themes.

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

Every field is optional and omitted fields keep their defaults. The example above is the default look.

- `logo.pixels`: rows of one-cell pixels, 1 to 8 rows and 1 to 16 columns of equal width. `.` and whitespace are transparent; any other character takes its color from `logo.colors`. Rows are drawn in pairs with half blocks, so an odd row count pads the last terminal line with transparent pixels. The built-in logo is `["ttt.", "l.t.", "ll.r", "l..r"]` (top bar `t`, left leg `l`, right leg `r`).
- `logo.colors`: maps each pixel character in `logo.pixels` to a color. Each key must be one character other than `.` or whitespace; partial updates merge with the default `t`, `l`, and `r` colors. Colors use the theme forms: `#rgb`, `#rrggbb`, `oklch(...)`, `okhsl(...)`, or an ANSI palette index from 0 to 255.
- `wordmark.text` and `wordmark.colors`: the text fallback for Apple Terminal and for first-time setup when the pixel logo is unsupported. `wordmark.text` has 1 to 32 characters; control characters such as newlines and tabs are rejected. `wordmark.colors` has one color for the whole text or two: the first character uses the first color and the rest use the second. Without `wordmark.colors`, the wordmark follows `logo.colors` `t` and `r`.
- `header.showLogo`, `header.showVersion`, and `header.showHints`: turn the built-in startup header's logo (or wordmark), version, and key hints on or off. All default to `true`.

Unknown fields make `appearance.json` invalid.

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

In interactive mode, when a run takes 10 seconds or more, pi sends a terminal notification at the end. Its title is "pi". The text is "Done" or the error.

| Terminal | Sequence |
| --- | --- |
| Ghostty, WezTerm, foot, and rxvt | OSC 777 |
| kitty | OSC 99 |
| iTerm2 and Windows Terminal | OSC 9 |
| Other terminals, for example tmux and screen | BEL |

In fullscreen mode, pi does not send the notification while the terminal reports focus.

Settings:

- `terminal.notifyOnFinish`: `"auto"` (the default), `"osc"`, `"bell"`, or `"off"`.
- `terminal.notifyMinSeconds`: the minimum run time for a notification, in seconds. The default is 10.

## iTerm2 integration

The iTerm2 integration is the `marketplace:iterm2` extension. Earlier pi-rust versions had it built in. The extension does these things:

- It sets the tab color from the agent state.
- It shows a badge with the session name.
- It sets user variables.
- It requests attention when a run finishes.
- It adds `/terminal-setup`.

To install it:

```bash
pi install marketplace:iterm2
```

The extension reads `terminal.iterm2` in `~/.pi/agent/settings.json`, so an existing setting continues to work. See the extension's documentation in [yannelli/pi-rust-extensions](https://github.com/yannelli/pi-rust-extensions).

When `terminal.iterm2` is on and the extension is not installed, interactive mode asks one time at startup to install it, with the choices **Install**, **Not now**, and **Do not ask again**. Without the extension, `/terminal-setup` shows the install command. iTerm2 inline images (`terminal.images`) are part of pi and need no extension.
