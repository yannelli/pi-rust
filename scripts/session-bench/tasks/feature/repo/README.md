# logsum

Summarize plain-text service logs from the terminal. Python 3.12, no dependencies.

## Log format

One entry per line: ISO timestamp, level, service, message.

    2026-03-14T09:26:53 ERROR billing Payment gateway timed out

Levels are `DEBUG`, `INFO`, `WARN`, `ERROR` and `CRITICAL`. Malformed lines are
skipped and counted on stderr.

## Usage

    python3 -m logsum levels app.log
    python3 -m logsum services app.log --limit 5
    python3 -m logsum messages app.log --min-level ERROR

| Command    | Shows                                  |
|------------|----------------------------------------|
| `levels`   | Entry count per level                  |
| `services` | Total and error count per service      |
| `messages` | Most frequent messages (10 by default) |

All commands accept `--min-level LEVEL` and `--since YYYY-MM-DD`.
`services` and `messages` accept `--limit N`.

Errors are entries at `ERROR` or `CRITICAL`. Services are ordered by errors,
then total, then name.

## Tests

    python3 -m unittest -q
