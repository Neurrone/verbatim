# verbatim-log

Verbatim's one way to log, in every process. It is a vocabulary crate held
to the determinism rule, whose dependencies are `tracing`, `serde`'s crates
and `verbatim-model`, for `TraceId`. It holds the
calls, the levels a user chooses among, the categories every call names and
the form of a line; [verbatim-process](verbatim-process.md), `log`, writes
the lines. What each level is for is in
[the logging design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0011-logging-and-latency.md),
section 3.2.

## The calls

Import the crate as `log` and name a category:

```rust
use verbatim_log::{self as log, Category};

log::handled!(Category::Uia, id, ?why, "a property's read failed; it is sent as failed");
```

Fields and messages are written as `tracing`'s are. A call whose line is not
written does not evaluate its arguments.

`under(kind, trace, work)` runs `work` inside a `tracing` span that holds
`trace`, and every line written in it on that thread shows the id in its
brackets; a line outside any shows `[-]`. `SpanKind` names the kinds of work. No
call takes a trace as a field, so a line has one way to name it.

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
utterance. A JSON error's message can quote what it read, so a line holds
`json_error(&error)`, its class and place. `uia_classic_fallback!` and `latency!` name no category, since
each is always about the same one.

Clippy's `disallowed_macros` refuses `tracing`'s own level macros in every
crate. The limit: `tracing::event!` is not refused, since Clippy would report
it through these calls too and no `allow` reaches inside them. Only this
crate and `verbatim-process` depend on `tracing` outside tests, which take
their lines with [verbatim-test-log](verbatim-test-log.md).

## The types

- `Level` — `settings.toml`'s `log_level`. `filter()` is its text for
  `RUST_LOG`, made from the targets below; the pinned texts are in
  `level.rs`'s tests.
- `LevelSetting` — the setting as it was given: `Known(Level)`, or
  `Unknown(String)`, text that names no level.
- `Selection` — the lines a person asked for, parsed once from a level's name
  or `debug` with categories (`debug,uia,speech`); its variants hold no
  categories at another level. `filter()` is its text for `RUST_LOG`, and
  `filter_with_judged()` adds the lines the end-to-end harness judges and
  those its checks read (`READ`), which it launches with. `NoSelection` is why a text is none, and says what would
  be.
- `Category` — what a line is about, declared once by `categories!` in
  `lib.rs`. `word()` is its word in a line. Its routine detail is switched on
  by adding `verbatim::<word>=trace` to a level's filter in `RUST_LOG`, such as
  `warn,verbatim=debug,verbatim::uia=trace`; alone it writes that category's
  lines and no others.
- `LineKind` — what a line says happened, one for each kind of call; `word()`
  is its word in a line, `LineKind::of(metadata)` reads an event's, and
  `judged()` says whether the harness fails a run on one.
- `Head` and `Line` — the form of a line, written by `Head`'s `Display` and
  read back by `Line::parse`, which the end-to-end harness judges logs with.
  A panic's line is no call's and is not parsed.
- `read_by_harness!` — writes a line the harness's checks read a fact from,
  `ENDED`'s and `ASSIGNED`'s, at the category and kind `READ` names.
- `LOG_ENDS`, `ENDED` and `ASSIGNED` — the messages the harness finds the
  closing line, a deliberate end and an outpost's program by, and
  `VERBATIM_LOG`, the name of the launch's file the guardian, Core and the
  recording process share (`messages.rs`).
