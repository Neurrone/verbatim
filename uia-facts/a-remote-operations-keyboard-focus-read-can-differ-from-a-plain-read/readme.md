# A remote operation's keyboard focus read can differ from a plain read

No program reproduces this fault; this readme is its record, and its evidence is named below.

## The fault

### Trigger

Windows Terminal raises a focus event for its terminal from its second identity (see "Windows Terminal raises focus from a second runtime identity"), here for a second window opened in its running process, and a client reads the sender's `HasKeyboardFocus` inside a remote operation.

### Symptoms

Inside the remote operation the sender answered that it had the keyboard focus; a plain property read of the same element answered that it had not, as NVDA's read found 9 ms after it had taken the terminal's focus from its usual identity. The listener took the second identity as a new focus, and "terminal" was said twice (`windows_terminal_two_windows` in each of three runs, `windows_terminal_leave_flood` in one). That the imported element inside the operation is the provider's own and answers for itself, where the plain read is answered otherwise, is inferred, not shown.

### Not affected

The usual identity's focus read the same both ways in those runs.

### Workarounds that worked

- Verbatim's choice: the listener's worker, checking a focus event as it is delivered, reads the sender's keyboard focus with a plain property read, as NVDA does (`crates/verbatim-reader-rules-rewrite/src/event/check.rs`, `EventCheck::run`), and tells Core the answer, which drops the focus when it has none; one call more per focus (ab18245e; `books/dev/src/reference/performance.md`).

### Workarounds that didn't work

None was tried.

### NVDA

NVDA reads the sender's keyboard focus plainly in `shouldAllowUIAFocusEvent` (live since [NVDA #20764](https://github.com/nvaccess/nvda/pull/20764), from the event's cache before that), and the second identity answered no either way.

### Reproduction test

No test reproduces it yet; mockapp has no second identity. legacy:crates/mockapp/tests/focus_reports.rs and `call_counts.rs` pin the plain read and its cost.

### Evidence

[`experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/`](https://github.com/Neurrone/verbatim/blob/main/experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/readme.md); the handler's registration order in [verbatim-uia](../../books/dev/src/reference/crates/verbatim-uia.md), "Event registrations"; commit ab18245e.
