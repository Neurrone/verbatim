# verbatim-listener-logic-rewrite

The rewrite's listener, which hears the events of every application, as one
reducer. It is built beside
[verbatim-listener-logic](verbatim-listener-logic.md), whose name it takes when
that one is deleted. Its parts are
[verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md)'s.

`Listener::step` takes one `Input` and returns `Effect`s; `next_due` says when
it is next to be stepped with no input, and `dump` gives what a simulation
checks.

- The desktop's follow is one state, `Desktop`. A second `Follow` changes its
  filters in place and keeps its number; one that comes before the
  registration is made is answered once it is.
- Each application heard from has two workers, so that a stuck one holds up no
  other: one makes the calls for its events, the other reads its elements for
  Core. At most two reading workers are abandoned for each.
- Core is told of a process before its first event, and of its exit after the
  endings of the requests it was to answer.
- A foreground event whose window is not in front yet holds the MSAA events
  after it until the window is, for 20 ms at most (`Pending`). UI Automation
  events are not held.
- A `Barrier` answers after the held events. It does not wait for an event
  whose calls are still being made.

It reads only elements it was told of: a batch that names none is refused.
`tests/protocol.rs` has a test for each rule.

## Limits

- The report of a hung window is not sent, as no message carries it; its
  events are dropped (`TODO(port)`).
