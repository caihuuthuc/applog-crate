# applog

File logging with one line per call. Every call site has a fixed tag and id, so a log line leads straight back to the code that wrote it.

## Install

```toml
[dependencies]
applog = { git = "https://github.com/caihuuthuc/applog-crate.git" }
# or: applog = { path = "D:/GitHub/applog-crate" }
```

Your app does not need to add `tracing` or `tracing-subscriber`, and needs no setup code. Needs Rust 1.85 or newer.

## Usage

```rust
use applog::applog;

applog!(info, APP, 1, "started");
applog!(error, PAY, 12, "charge failed",
    P1("retry later"), P1(3),
    P2("order_id", 981), P2("items", vec!["A1", "B2"]));
```

- **Level:** `trace`, `debug`, `info`, `warn`, `error`.
- **Tag:** the area of the code, without quotes: a capital letter, then capital letters, digits and `_`. For example `PAY` or `DB_2`.
- **Id:** a number greater than 0, written with digits only, such as `12` or `0012`. It is written to the log as in the code.
- The pair of tag and id is unique per call site. `PAY, 12` and `APP, 12` can both exist.
- **`P1(value)`:** writes one value. Needs `Display`.
- **`P2(key, value)`:** writes `{"key":value}`. The value needs `serde::Serialize`. JSON has no NaN or infinity, so they become `null`; use `P1` to see them.
- Use any number of `P1` and `P2` in any order. No import needed.
- When the level is off, the message and the parameters are not evaluated.

It works inside `async fn`, without `.await`. Each line is written to the file before your code goes on, so the last lines survive a crash.

Call `applog::init()` at the start of `main` to also get library logs from the very start.

## Configuration: `applog.conf`

Put it in the working directory of the app. Without the file, these defaults apply:

```text
# trace | debug | info | warn | error | off
level=info
# level for the logs of other libraries
lib_level=warn
file=logs/app.log
# daily | hourly
rotation=daily
# number of log files to keep, 0 keeps all
keep=14
```

- Changes to `level` and `lib_level` apply after about 1 second, without a restart. The other keys need a restart.
- The file is re-read when the app logs: at any `applog!` call, even one that is turned off, or at a library event that the current levels let through. A library error always counts, also after `off`.
- A key that you remove goes back to its default. If the file is missing or empty while the app runs, the levels stay as they are.
- Save the file as UTF-8. Invalid values are ignored and reported on stderr.
- An app started from a shortcut may run in another directory. Set "Start in" on the shortcut.

## Line format

```text
ts=2026-12-17T14:03:22.123+07:00, ERROR, tag=PAY, id=12, "charge failed", "retry later", 3, {"order_id":981}, {"items":["A1","B2"]}
```

- Order: local time, level, tag, id, message, then `P1` and `P2` in the order of the call.
- Everything after `id=..., `, wrapped in `[` and `]`, is a valid JSON array.
- A `P1` that is a number or `true`/`false` has no quotes. `P1("3")` and `P1(3)` look the same; use `P2` when the type matters.
- Logs of libraries that use `tracing` have a `target` instead of a `tag` and an `id`:

```text
ts=2026-12-17T14:03:22.123+07:00, WARN, target=hyper::client, "connection closed", {"retries":3}
```

## Rotation

- `file=logs/app.log` creates `logs/app.2026-12-17.log`, or `logs/app.2026-12-17-14.log` with `hourly`.
- The date and hour in the file name are in local time, like `ts`. `daily` starts a new file at midnight.
- The size of a file is not limited.
- When there are more than `keep` log files, the oldest are deleted. Only files named exactly like `app.<date>.log` count.
- applog opens the log file again every second while it writes. If the file is deleted or replaced while the app runs, only the lines of that second are lost. If it is still there but cannot be opened again, applog goes on with the open file, warns once, and also writes each line to stderr.
- When a file cannot be written, lines go to stderr. applog tries the file again after 1 second.
- Give every app its own `file`. Two apps that write the same file share its `keep` limit.

## Apps with their own `tracing` subscriber

Such an app has these dependencies of its own:

```toml
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter"] }
```

Add `applog::layer()`, and install the subscriber as the global default before the first `applog!`:

```rust
use tracing_subscriber::{EnvFilter, Layer, fmt, layer::SubscriberExt};

let subscriber = tracing_subscriber::registry()
    .with(applog::layer())
    .with(fmt::layer().with_filter(EnvFilter::from_default_env()));
tracing::subscriber::set_global_default(subscriber).unwrap();
```

- **Attach an `EnvFilter` to its own layer, as above.** Added with `.with(EnvFilter::...)`, it filters every layer, so lines can be missing from the log file without a warning.
- Do not wrap `applog::layer()` in `reload::Layer`: the levels already change while the app runs, and applog would warn that it cannot find its layer.
- `set_default` and `with_default` cover only one thread. applog warns on stderr when a line goes to a subscriber without `applog::layer()`.
- The other layers of the app still get all library logs. An `applog!` line that `level` turns off reaches no layer.

If the app builds `tracing` with a `max_level_*` or `release_max_level_*` feature, lines above that level are not in the program at all. `applog.conf` cannot turn them on, and applog warns about it on stderr.

## Checking for duplicate tags and ids

Add this to the project that uses the crate, then run `cargo test`:

```rust
#[test]
fn log_ids_are_unique() {
    applog::assert_unique_ids("src");
}
```

Leading zeros do not count: `PAY, 5` and `PAY, 005` are reported as the same. For a project with several crates, pass their common root directory. Tags and ids passed through another macro that wraps `applog!` are not checked, and links to other directories are not followed. Hidden directories and build directories (`target` next to a `Cargo.toml`, and those with a `CACHEDIR.TAG`) are skipped.

## For AI agents

Paste this into the `AGENTS.md` or `CLAUDE.md` of the project that uses the crate, or into your global `CLAUDE.md`:

```markdown
## Logs
- This section applies only if `Cargo.toml` depends on the `applog` crate.
- Log file: `logs/app.<date>.log`, one event per line:
  `ts=<local time>, LEVEL, tag=<tag>, id=<number>, "message", <P1 or {"key":value}>, ...`
- Everything after `id=<number>, `, wrapped in `[ ]`, is a JSON array.
- Every call site has a unique pair of tag and number. To find the code that wrote `tag=PAY, id=12`, run `rg -U '\bPAY,\s*0*12\b'` in the source: rustfmt may put the tag and the number on separate lines.
- A line with `target` instead of `tag` and `id` comes from a library.
- For more detail, set `level=debug` in `applog.conf`. It applies after about 1 second, without a restart.
- To add a log line: `applog!(level, AREA, 1, "message", P1(value), P2("key", value))`. The tag is capital letters, digits and `_`; the number is digits only, greater than 0, and not used yet with that tag.
- A test that calls `applog::assert_unique_ids("src")` reports a tag and number used twice. Add it if it is missing.
```
