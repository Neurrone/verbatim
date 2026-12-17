# verbatim-control

The control plane (decision D8; `books/dev/src/explanation/architecture.md`, "Standing rules without a number"): the control protocol
(`PROTOCOL_VERSION`, 8), the rewrite's Core's control plane (`plane`), and
the old app's named-pipe server (`server`), kept until the old app is
deleted. Each version's change is given on `PROTOCOL_VERSION`. Both answer
`Hello` with the lower of the client's version and their own, and serve every
client in version 8's vocabulary. So a version 7 client is told 7 and is still
sent each trace id as text, where it reads a number, and the focus report's
`ancestry`, where it reads `line`: it can decode no `Speech` or `Event` frame,
no latency record and no focus report that holds a focus, and every other
frame as before.

Public API:

- `protocol` — `Request` (`Hello`, `Status`, `SubscribeEvents`,
  `SubscribeSpeech`, `SendKeys`, `Latency`, `DumpTree`,
  `DumpRecorder`, `Quit`, `AwaitIdle`, `DumpFocus` and `OpenMenu`) in a `RequestEnvelope` with a correlation id;
  `Frame` (`Reply`, `Error`, `Event`, `Speech`, `SpeechStarted`,
  `SpeechEnded`, `Sound`, `SpeechPaused` and `OutpostEnded`);
  `ReplyPayload`, `StatusInfo` (whose `ready` says Verbatim can take
  input: in the old app, GUI up, focus listener running, own-window
  outpost and the spare outposts ready, focus known; in the rewrite's
  Core, the reducer has said it is ready),
  `OutpostStatus { program, state }`, each program named by its run
  (`Program { pid, created_ms }`, `Program::of` a `ProcessRun`, its
  creation time in milliseconds since 1 January 1601, Windows' own epoch,
  so that every creation time Windows gives has one) and its state typed
  so that
  each holds only what is valid in it (`OutpostState::Starting { outpost:
  Option<Pid> }`, `Ready { outpost }`, `Restarting`). The old app leaves
  out of `Status` an outpost whose program it cannot read, and sends no
  `OutpostEnded` for it, since it has no program to name; `LatencyRecord`,
  `FocusReport`, `Outstanding`, `DumpedNode` and the old app's
  `SnapshotFocus`; `PIPE_NAME`,
  `PROTOCOL_VERSION`; the
  same newline-JSON framing helpers. Of the two readers, `read_message` is
  for connections whose reads never time out: a read that fails partway
  through a line loses the part already read. `MessageReader` is for
  connections with a read timeout, such as the end-to-end suite's tunnels:
  it keeps a partly received message across a timeout, so the next read
  continues it and each message is decoded exactly once. The speech
  subscription carries three frames per utterance (decision D17).
  `Speech` is sent when the utterance is queued and carries its
  `UtteranceId`, the trace id as its text, the rendered text, the observation
  timestamp of the triggering event when there is one, and the queue
  time. `SpeechStarted` carries the utterance id and the time its first
  frame played, and is absent for an utterance that never played.
  `SpeechEnded` carries the utterance id and its `UtteranceEnding`
  (completed, cancelled, or failed with a reason); every utterance
  announced by a `Speech` frame is followed by exactly one. `SpeechEnded`
  carries no text, so it never competes with `Speech` as a matchable
  utterance. A fourth frame, `Sound`, goes to the same subscribers when a
  sound plays at once for an event, outside any utterance (the start and
  exit sounds, an application not responding): the id of the indication
  it reports, such as `exit`, and when it started. A sound in the speech
  stream is not sent this way; its utterance's text names it in its place
  (`sound: spelling-error`). A fifth, `SpeechPaused`, goes to them too
  when speech is paused where it is, which Shift does, or resumed, by
  Shift again or by a cancel ending the pause: whether it paused, and
  when, sent once the change is applied, once per change.
  `ReplyPayload::DumpTree` answers `Request::DumpTree { locations }` with
  the walked tree, each node a `DumpedNode` (role, name, value and
  states, each a `FieldRead<T>`, `Result<Option<T>, AppFailure>`: a
  value, none, or why the application's call failed, so that a failed
  read shows apart from an empty one, which speech's emptying rule does
  not keep; then details and children,
  with no reader id, which would name nothing a client can use;
  `DumpedNode::of` turns the old app's `verbatim_model::TreeNode` into
  one), whether it is incomplete
  (the outpost's depth or node-count cap cut it short, or an element gone
  during the walk left the part of the tree under it unread), and whether
  each node's location and off-screen state were read (`locations`, as
  asked; without them every node has no rectangle and no `Offscreen`
  state, which then say nothing, since for some elements, a window's
  title bar among them, the application's UI thread is asked for them;
  both fields are required, as every field is since version 7, a none
  sent as `null`); a walk that
  could not complete at all comes
  back as `Frame::Error`, the same convention `OpenMenu` uses.
  `ReplyPayload::DumpRecorder` answers `Request::DumpRecorder` with the path Core wrote its flight recorder's contents to.
  A `LatencyRecord` carries a timeline's three times and its `stages`: one `LatencyStage` per stage it has passed, in
  pipeline order, each with its `LatencyStageKind` (hook to Core,
  reducer, to speech, synthesis, or for a synthesizer host its parts,
  synthesizer request, to the synthesizer host, the host's first chunk,
  and back from the synthesizer host; leading silence, mixer and device,
  device clock; `label` names each as the latency log does, and
  `books/dev/src/how-to/inspect.md` says what each covers) and its time in
  microseconds.
  `AwaitIdle { after_input, timeout_ms }` is answered `Idle` once Core has
  handled the harness input numbered `after_input` (see the
  [verbatim-input guide](verbatim-input.md)) and everything before it, and
  is idle; the answer is sent once everything Core queued before it has
  been queued for speech, so on a speech connection every utterance Core
  queued first arrives before it. In the rewrite's Core, idle is the
  reducer's (the [verbatim-core-rewrite guide](verbatim-core-rewrite.md),
  "The harness"), and when `timeout_ms` runs out on Core's own clock, or
  a reader leaves its barrier unanswered, the answer is
  `NotIdle(Outstanding)`, what was outstanding read from Core's records:
  the input awaited and the last handled, the readers that did not answer,
  the queue's length and its front job, the requests out, the children
  starting or ending, the utterances not ended and the work timers due.
  The old app answers its old way: idle when its queues are empty, no
  outpost request is outstanding (an open caret watch does not count), no
  outpost is starting, and no focus is wanted from an outpost still
  starting, and `Error`, naming what was outstanding, at the timeout.
  No request injects a gesture into the keyboard hook's thread, so that
  the thread takes only keys
  (`books/dev/src/explanation/design/ownership.md`): a client
  presses a gesture's keys with `SendKeys`. `OpenMenu` opens Verbatim's menu
  as a click on the tray icon does, pressing no key, for the NVDA
  capture tool (`books/dev/src/how-to/nvda.md`); the rewrite's Core
  answers it with an error until its tray icon and menu are built.
  `Quit` has no reply: its one answer is the end of every connection as
  the process exits, after every frame sent before it, and the exit code
  says how it went. `OutpostEnded { program, end }` goes to event
  subscribers once Core has handled an outpost's end, naming its
  program's run and its `ChildEnd`, the evidence a test waits on before
  expecting its replacement. `DumpFocus` answers with a `FocusReport`:
  Core's committed focus (`CommittedFocus::None`, or `Live` or
  `Detached` with its commit number and its ancestry, the focus and its
  ancestors nearest first, each an `AncestryEntry` with its role, name
  and states, each a `FieldRead` as a dumped node's, its window, the program serving it,
  `ServedBy::Process { pid, created_ms }`, `Unopenable(pid)` for a
  program Core could not open, `Unreadable`, or `Plain` for a window no
  program serves, read as NVDA's plain `Window`, and its application's
  executable; the focus is a `FocusEntry`, which adds its value in the
  same JSON object, and a client reads an ancestor's value with
  `DumpTree`), the queue's entries front first with where each waits
  (`PendingEntry.waits`, an `Option<WaitsAt { file, line, column }>` in
  Verbatim's source, `None` for an entry not yet run), the front's
  request with its program and due time, and the ids Core holds of each
  reader (`held`, a `Vec<HeldIds { reader, ids }>`). These shapes are
  Dickson's (2026-12-09): `ServedBy`'s variants, `WaitsAt`, `HeldIds` and
  `created_ms` counted from 1601. The old app
  keeps none of these facts, and answers with its own focus report in
  version 5's shape, `ReplyPayload::FocusSnapshots(SnapshotFocus)`: the
  focus's snapshot, its ancestors and the navigator object.
- `client` — the control-plane client every tool shares:
  `Client::connect_pipe()` on the well-known pipe, `connect_pipe_named(name)`
  for tests, each waiting with `WaitNamedPipeW` up to 5 seconds while
  every instance is busy, since the plane makes its next instance only as
  it takes a connection, `connect_tcp(addr)`, which dials `addr` and sends the
  control `Hello` at once, so it reaches only an endpoint that speaks the
  control protocol from the first byte (Verbatim itself never listens on
  TCP), and `from_tcp_stream(stream)`, which completes the handshake on a
  socket that is already connected: the end-to-end suite reaches a
  Verbatim through the test agent by sending the agent's `Hello` and
  `OpenControlTunnel` on one socket, then handing that socket to
  `from_tcp_stream`. `open_relayed_pipe(name)` opens the pipe overlapped,
  with no handshake, for the agent's tunnel, which relays its client's
  bytes. Both pipe opens go through one private open, so no client opens
  the control pipe without the wait for a busy pipe or the check that its
  server runs in the client's Windows session. Every constructor completes
  the `Hello` handshake;
  `request` matches replies by correlation id, discarding every other
  frame that arrives while a reply is pending, stream frames on a
  subscribed connection included; `next_frame` reads
  any frame, for subscription loops; `send` writes a request and returns
  its id without waiting, for a subscribed connection that must not lose a
  frame while it waits, its reply read among the frames. Both read through a `MessageReader`,
  so a read timeout set on a TCP transport never splits a frame.
  `set_read_timeout` sets it on both socket handles the client holds, the
  writer's and the reader's duplicate, since each has its own.
  Single-threaded by design, which is
  why its shared-handle `try_clone` is safe where the server needed
  overlapped I/O. The one exception is `split`, which only a TCP client
  allows: it hands back the writing half, a `Sender` with `send`, and the
  reading half, a `Receiver` with `next_frame`, for use on two threads
  (`Sender::shutdown` ends the connection, so a read pending on the
  `Receiver` returns at once with an error),
  as the end-to-end harness's speech collector reads on a thread of its
  own; a socket serves a read and a write at once, where a synchronous
  pipe handle would hold the write until the pending read finished.
- `plane` — the rewrite's Core's control plane, described below:
  `ControlPlane::start_on(name, core)`, `inbox()`, `finish(bound)`, and
  its drop, which finishes it within `DROP_BOUND`, so its thread has
  ended and its pipe is released; `Forwarded`, each request handed to
  Core with its `Responder`; `CoreSink`, `Answer` (Core's
  `Status(CoreStatus)`, a `Reply` or an `Error`); `PlaneInbox::post`,
  which takes only a `Broadcast`, made by one constructor per broadcast
  frame (`Broadcast::speech`, `speech_started`, `speech_ended`, `sound`,
  `speech_paused`, `outpost_ended`), and answers `PlaneGone` once the
  plane has ended; `PlaneInbox::synthesizer`, which hands the plane a
  `SynthName` once speech has started; and the errors it answers itself
  (`NO_RECORDER` and `NO_LATENCY`, each saying the input recorder dump
  or the latency records are not yet rebuilt and return with the logging
  and latency work, a feature not yet there rather than a fault, and
  `ABANDONED`). `OpenMenu` is forwarded
  as `Forwarded::OpenMenu(Responder)` and answered by Core's shell.
- `ServerHandlers` — the old app's injected callbacks answering status, the
  menu's opening, latency queries, tree dumps, flight-recorder dumps, the idle
  barrier, Core's focus report, and quit,
  keeping this crate ignorant of the application's internals.
- `ControlServer` — `start(handlers)` on the well-known pipe name,
  `start_on(name, handlers)` for tests; `broadcast_event(..)`,
  `broadcast_speech(..)` and `broadcast_speech_ended(..)` fan frames out
  to subscribed connections; `has_speech_subscribers()` lets a caller
  skip copying an utterance's text when nobody is subscribed.
  Speech frames sent before the first speech subscription are kept and
  replayed to that first subscriber, ahead of anything live, so a test
  that subscribes once Verbatim is ready still hears its startup speech;
  while that history is kept, `has_speech_subscribers()` answers true,
  and once it reaches 1,024 frames with no subscriber it is no longer
  kept, so a Verbatim no client watches stops copying its speech;
  drop stops accepting and disconnects every client.
- `send_keys` (public, used by the server's `SendKeys` handler and by the
  agent's request of the same name) — `parse_combo` and `parse_all`
  (validating every entry against the shared key-name vocabulary before
  anything is injected) and `inject`, which synthesizes the modifier-down,
  key, modifier-up sequence via `SendInput` with correct extended-key
  flags; `parse_key` and `inject_transition` press or release one key on
  its own, for the agent's `PressKey` and `ReleaseKey`, numbered as a
  stroke of its own when a number is given; `gesture_keys` gives the
  `SendKeys` entry that presses a keyboard gesture, the Verbatim modifier
  as Insert (`kb:verbatim+v` as `insert+v`), for the end-to-end harness
  and `verbatim-inspect`; `inject_numbered` does the same with each combination numbered in
  its key events' `dwExtraInfo` for the end-to-end harness
  (`verbatim_input::harness`), the last event of each marked last, and
  returns the last number. The modifier position accepts Control, Shift, Alt, either Windows
  key, and the screen-reader modifiers Insert, numpad Insert, and Caps
  Lock, so an NVDA command such as `insert+t` can be pressed.

The control plane, the rewrite's: one thread, `verbatim-control-plane`,
owns the pipe's instances, every connection with its session,
subscriptions and outgoing queue, and the startup speech history, and
waits on one completion port where every pipe operation completes (the
pending connect, each connection's read and writes) and other threads
post. `start_on` makes the first pipe instance on the calling thread,
first-instance only, so a pipe another Verbatim holds fails the start,
then starts the thread, which makes its port. As a client connects, the
next instance is made before the connection is read, since its first
read can complete at once and be answered before the plane goes on, and a
client opening its next connection on that answer would otherwise find
every instance busy. A connection reads and
writes through two handles to the one file, so its read and its writes
are each in flight at once, and its connect, read and writes are each an
overlapped operation of `verbatim-process` (`PipeIo::connect`,
`PipeWriter`), whose completion the port brings. A connection must say
`Hello` first, or is answered an error and closed. It answers `Hello`,
the subscriptions, `SendKeys` (injected on its own thread with
`SendInput`), `Latency` and `DumpRecorder` itself, and hands
`Status`, `DumpFocus`, `AwaitIdle`, `DumpTree`, `OpenMenu` and `Quit` to Core through
its `CoreSink`, each with a `Responder` whose answer, or whose drop
unanswered, posts the one reply back, `ABANDONED` for a drop. A
connection's requests are taken one at a time: while one is out to Core,
its next line waits in its bytes, and other connections go on. It fills
`Status`'s active synthesizer from the `SynthName` speech posted once it
started, as it writes the reply, and names none before then. An answer
for a connection already closing is dropped with a debug line; one for a
request the connection is not waiting on is a defect, logged.
Core's thread only posts to it, never waits on it, and takes no lock:
each frame is posted once, and the plane copies it to each subscriber's
queue, speech frames to the startup history too until the first speech
subscriber takes it. The order the port gets posts in is the one order
of every frame and answer. A subscriber with 256 frames queued is
dropped, logged as handled, and the others go on; a connection whose read
has ended and whose writer has settled is dropped. `finish` posts
`Finish` and waits up to its bound: the plane stops accepting and
reading, writes what was queued before it to each connection, closes it,
and returns once none is left; a frame posted after it is dropped with a
debug line, and a post once the thread has ended is answered
`PlaneGone`. The plane's thread holds the sending end of a channel that
`finish` waits on, so its end, however it comes, is what `finish` sees.

Implementation notes, the old server: the pipe is created with a security
descriptor restricting access to the owning user and with remote clients
rejected — a Verbatim inside a VM is driven by a client inside that VM,
and the future remote feature is a separate authenticated transport. Every
pipe instance uses overlapped I/O with the calls wrapped to look
synchronous. That is a correctness requirement, not a style choice: a
synchronous pipe handle serializes its I/O directions at the driver level,
so a pending blocking read on one thread blocks a concurrent write from
another thread, even across duplicated handles, and the two deadlock. With overlapped I/O one handle serves a dedicated
reader thread and a dedicated writer thread per connection. Each
connection's writer drains a bounded queue (256 frames), so a slow
inspector can never block Core. A subscribed client whose queue is full
is disconnected with a warning rather than having frames dropped: a
subscriber relies on seeing every frame, an utterance's ending above all,
and a disconnect ends its stream visibly where a dropped frame would
not.
The per-connection dispatch loop is generic over reader and writer, which
is what lets a loopback test exercise the identical code path with no pipe.
