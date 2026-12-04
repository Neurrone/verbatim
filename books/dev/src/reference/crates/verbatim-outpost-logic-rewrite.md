# verbatim-outpost-logic-rewrite

The rewrite's outpost: one application's reader, as one reducer. It is built
beside [verbatim-outpost-logic](verbatim-outpost-logic.md), whose name it takes
when that one is deleted. Its parts are
[verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md)'s.

`Outpost::step` takes one `Input` and returns `Effect`s; `next_due` says when
it is next to be stepped with no input, and `dump` gives what a simulation
checks. It has two workers: one reads, the other registers follows, so a
registration never holds up a read.

Each request has one state, `Request`:

- A batch runs, or waits its turn, at the reading worker.
- A batch Core withdrew while it ran is released and not answered. One
  withdrawn because the foreground left its window abandons the worker.
- A batch at its `WaitForCaret` waits between looks. `Watch` times them: at
  once, then at each interval until the bound has passed. An event of the
  application brings a look forward.
- A follow keeps its node until it is withdrawn, its window is destroyed, or
  its registration fails.

`tests/protocol.rs` has a test for each rule, and `tests/reads.rs` the reads
of a focus, a caret key, a review key, say-all and terminal output.
