# verbatim-log

Verbatim's one way to log, in every process. It is a vocabulary crate held
to the determinism rule, whose one dependency is `tracing`. It holds the
calls, the levels a user chooses among, the categories every call names and
the form of a line; [verbatim-process](verbatim-process.md), `log`, writes
the lines. What each level is for is in
[the logging design](https://github.com/Neurrone/verbatim/blob/main/docs/design/logging-latency.md),
section 3.2.

## The calls

Import the crate as `log` and name a category:

```rust
use verbatim_log::{self as log, Category};

log::handled!(Category::Uia, id, ?why, "a property's read failed; it is sent as failed");
```

Fields and messages are written as `tracing`'s are. A call whose line is not
written does not evaluate its arguments. A field named `trace` is shown in
the line's brackets.

| Call | Written from `log_level` | For |
|---|---|---|
| `defect!` | `info` | a defect of Verbatim's own, which fails an end-to-end scenario |
| `error!` | `info` | a failure Verbatim cannot recover from |
| `warning!` | `info` | Verbatim's own environment failing in a way that is not routine |
| `info!` | `info` | a start, a stop or a launch |
| `handled!` | `debug_warning` | something that went wrong and Verbatim coped with |
| `uia_classic_fallback!` | `debug_warning` | a UI Automation remote operation that fell back to classic calls, which fails a scenario |
| `io!` | `input_output` | a gesture, the text spoken, a menu or a box shown |
| `latency!` | `input_output` | an announcement's latency |
| `debug!` | `debug`, for a category switched on | routine detail |

`defect!` and `error!` play the error sound when logged in Core's process. An
application's failure is never above `handled!`. At `info`, no line may hold
text a user typed, read or heard, and none may be written per key, event or
utterance. `uia_classic_fallback!` and `latency!` name no category, since
each is always about the same one.

Clippy's `disallowed_macros` refuses `tracing`'s own level macros in every
crate. `tracing::event!` is not refused by Clippy, which would report it
through these calls too; only `verbatim-process` depends on `tracing`
outside tests.

## The types

- `Level` — `settings.toml`'s `log_level`. `filter()` is its text for
  `RUST_LOG`, made from the targets below; the pinned texts are in
  `level.rs`'s tests.
- `LevelSetting` — the setting as it was given: `Known(Level)`, or
  `Unknown(String)`, text that names no level.
- `Category` — what a line is about, declared once by `categories!` in
  `lib.rs`. `word()` is its word in a line. Its routine detail is switched on
  with `verbatim::<word>=trace` in `RUST_LOG`.
- `LineKind` — what a line says happened, one for each kind of call; `word()`
  is its word in a line, and `LineKind::of(metadata)` reads an event's.
- `Head` and `Line` — the form of a line, written by `Head`'s `Display` and
  read back by `Line::parse`, which the end-to-end harness judges logs with.
  A panic's line is no call's and is not parsed.
