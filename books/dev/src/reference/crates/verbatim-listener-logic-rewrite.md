# verbatim-listener-logic-rewrite

The rewrite's listener, which hears the events of every application, as one
reducer. It is built beside
[verbatim-listener-logic](verbatim-listener-logic.md), whose name it takes when
that one is deleted. Its parts are
[verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md)'s.

`Listener::step` takes one `Input` and returns `Effect`s; `next_due` says when
it is next to be stepped with no input, and `dump` gives what a simulation
checks.

- The desktop's follow is one value, `Desktop`. A second one is refused.
  A `Follow` of `Filters` changes its filters in place, and waits for the
  registration to be made.
- Each application heard from through UI Automation has two workers, so that a
  stuck one holds up no other: one makes the calls for its events, the other reads its elements for
  Core. At most two reading workers are abandoned for each.
- Core is told of a process before its first event, and of its exit after the
  endings of the requests it was to answer. Nothing of a process is told after
  its exit. The follow's opening names the processes Core knows already, and the
  listener tells of those that have exited, by their ids and creation times.
- Core is likewise told of a window's owner (`NodeWindow::program`) before the
  first event or answer that names the window, a console window's owner being
  its client, which may never be an event's process. A worker reads each owner
  as it reads the window (`Programs`, read only for the listener's runs, by
  `Run::reading_owners`; an outpost reads none), so a read replaces a process
  the listener knows by that id only when it was created later, the known one
  having exited; one that exited after its read is known again, and its wait
  reports the exit at once.
- An event from a hung window is dropped and reported, as an event of the kind
  `HungWindow`, except those that end something.
- A foreground event whose window is not in front yet holds the MSAA events
  after it until the window is, for 20 ms at most (`Pending`). Each is then told
  with what is in front as it is released. UI Automation events are not held.
- A `Ping` is answered at once. A `Barrier` is answered once no event is held
  and no worker has anything left to do but release.

It reads only elements it was told of: a batch that names none is refused.
`tests/protocol.rs` has a test for each rule.
