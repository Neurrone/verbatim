# verbatim-test-log

The log lines a test's code writes; a dev-dependency only. `logged(work)` runs
a closure and answers what it returned and each `Line` it logged on that
thread: its kind, its category's word, its message, its fields and the
trace of the innermost span it was logged in (`verbatim_log::under`).
`kinds(&lines)` is for a test that checks no more than the kinds.

A test takes its lines here, never with a subscriber of its own. Reason: while
one subscriber alone lives, `tracing` keeps a call's first caller's answer for
every thread, so a call that a test without a subscriber made first was silent
in the test that checked it. The crate keeps a second subscriber alive for
good, which has `tracing` ask them all. The race it leaves is stated in the
crate's documentation.

`verbatim-process` tests the form of a line through the product's own
subscriber instead (`src/log_tests.rs`).
