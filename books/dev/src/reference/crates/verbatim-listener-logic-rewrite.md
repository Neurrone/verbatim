# verbatim-listener-logic-rewrite

The rewrite's listener, which hears the events of every application, as one
reducer. It is built beside
[verbatim-listener-logic](verbatim-listener-logic.md), whose name it takes when
that one is deleted. Its parts are
[verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md)'s.

`Listener::step` takes one `Input` and returns `Effect`s; `next_due` says when
it is next to be stepped with no input, and `dump` gives what a simulation
checks. `root::ListenerRoot` is the listener as the shell's neutral half
steps it (the reader rules' `shell::Root`), live and in the replay alike: it
decodes Core's frames and turns the shell's inputs into the listener's.

- The desktop's follow is one value, `Desktop`. A second one is refused.
  A `Follow` of `Filters` changes its filters in place, and waits for the
  registration to be made.
- Each application heard from through UI Automation has two workers, so that a
  stuck one holds up no other: one makes the calls for its events, the other reads its elements for
  Core. At most two reading workers are abandoned for each.
- One more worker, the plain slot's, is opened at the start, tied to no
  application and never closed: it runs every batch that reads a window as
  NVDA's plain `Window` (`Subject::Plain`), the desktop window or a ghost,
  with calls to Windows alone, so a hung application cannot hold it.
- Core is told of a process, by its key (`ProcessKey`: its run, or
  unopenable), before its first event. The listener keeps one record per
  process id, which changes only to a run created later, or from unopenable
  to an opened run, and is never told an exit by a read: an event whose read
  names an older run than the record's is dropped, that run having exited;
  one whose read failed while the record holds an opened run is named by that
  run; a read of a later run replaces the record and is told, with no exit.
  Core's shell watches each run Core holds, and Core tells the listener a
  run's exit (`ToListener::Exited`): the listener forgets the record only if
  it is that run, answering each request at its reading worker `NotThere`
  once and closing both workers, so a later run of the id is never dropped.
  An unopenable record's exit is never told; it ends at a read of an opened
  run of its id (`docs/design/protocol.md`, change 4).
- Core is likewise told of a window's owner (`NodeWindow::program`) before the
  first event or answer that names the window, a console window's owner being
  its client, which may never be an event's process. A worker reads each owner's
  key and name as it reads the window (`Programs`), and the reducer learns each
  key under the record rules above.
- A UI Automation event from a hung window is dropped and reported, as an
  event of the kind `HungWindow`.
- Every `WinEvent` is told as the hook heard it (`Input::WinEvent`), after
  NVDA's callback drops, with no read of its window: Core's drain reads the
  window, its program and whether it is hung, and defers a foreground whose
  window is not in front yet, as NVDA does
  ([Core's drain](verbatim-core-rewrite.md)). The listener sets no timer.
- A UI Automation focus whose check found no window is not told: Core takes
  none, as NVDA's is not native.
- It listens from its start: `Listener::new` asks the registration thread
  for the desktop's registration (`ListenerAsks::RegisterDesktop`), and takes the
  processes it ignores, from its launch line. It tells programs, every
  `WinEvent` its hook hears and the UI Automation events of its focus
  handler and global group; a `Barrier`
  waits for that registration, as for any work left. A
  failed registration ends it `StartFailed`, and a follow's registration
  answer, which it never asks for, is a defect. An event's element it does
  not check is released on its application's check worker, or, when the
  application has none, on the registration thread
  (`Effect::ReleaseOnRegistration`).
- A `Ping` is answered `Pong` at once. A `Barrier` is answered `Idle` once no
  event is held and no worker has anything left to do but release.

It reads only elements it was told of: a batch that names none is refused.
`tests/protocol.rs` has a test for each rule. Each is a reducer test, fed
the listener's messages directly over the reader rules' rig: it plays Core,
the callbacks, the registration thread and the workers, answers every job
and ask, and asserts every effect whole, and its end fails on an effect
never taken, a job never taken or taken and never answered, or an ask
never answered. What a check or
a batch reads is tested in the reader rules
([verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md)) and by
replaying recordings.
