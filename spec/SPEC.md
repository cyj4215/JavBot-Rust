# javbot

JavBot-Rust: a Telegram bot for JAV actress information queries, built in Rust. A user sends an actress name, an AV code, or a slash command; the bot replies via Telegram inline keyboards with profile data, works, magnet links, rankings, favorites, history, and push notifications.

## Inputs

- Environment variables (see `.env.example`), at least `TELEGRAM_BOT_TOKEN`.
- Telegram updates via long polling (`getUpdates`): messages and callback queries.
- Local runtime files under `data/`: `javbot.db` (SQLite), `callbacks.json` and `callbacks.json.key`, `heartbeat`, `covers/`, `cache/*.json`.
- Optional CLI flags: `--env-file <path>`, subcommands `serve`, `healthcheck`, `check-config [--json]`, `version`.

## Outputs

- Telegram messages/photos/documents and inline keyboards.
- SQLite rows in the compatible 15-table schema; callback/cache/heartbeat files; optional admin health report and startup message.
- CLI exit codes: 0 success/healthy; 1 invalid config or unhealthy/healthcheck failure; 2 clap usage error.
- stdout text for version/check-config/healthcheck; logs via tracing to stderr.

## Errors

- Missing/invalid `TELEGRAM_BOT_TOKEN` or invalid integer env values: `check-config` prints an error (JSON when `--json`) and exits 1; `serve` exits 1.
- `healthcheck` prints `config error: ...`, `sqlite unavailable`, or `heartbeat stale` and exits 1.
- Telegram/network/site errors are logged; handler failures fall back to text cards or error messages without crashing the polling loop. 429/network errors retry with backoff; 400 errors do not retry.

## Out of scope

- Web dashboard, modifying upstream site data, bypassing Telegram API limits.
- Editing the Python original project; this is a standalone Rust workspace.

## Open questions

- [x] Target location and name: 独立 Rust 工作区 JavBot-Rust（包名 javbot）。
- [x] Pure Rust rewrite vs Python-embedded bridge: pure Rust workspace preserving data/protocol compatibility.
