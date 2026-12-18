# verbatim-control

The control plane (decision D8; `books/dev/src/explanation/architecture.md`,
"Standing rules without a number"): the control protocol, Core's control
plane, which serves it over a named pipe, and the client every tool shares.

## The protocol

`protocol` declares it: `Request` in a `RequestEnvelope` with a correlation
id, `Frame`, and `ReplyPayload`, each variant and field documented there, one
JSON message a line. `PROTOCOL_VERSION` gives the version and what each one
changed. Its serialized form is pinned, each variant, in
`protocol/pinned.rs`. `Hello` must name `PROTOCOL_VERSION`: any other version
is answered `Frame::Error` and the connection closed, since every client is
served the current version's shapes, and the client refuses a `Hello` reply
for any other version.

- **Shared types.** A moment is the protocol crate's `Time`, microseconds on
  the run's one clock, and never another unit; a program is a `ProcessRun`,
  its creation time in Windows' own count; what serves a window and a
  program's name are `ServedBy` and `AppName`. A field ending `_ms` or `_us`
  is a length of time.
- **Reading.** `read_message` is for connections whose reads never time out:
  a read that fails partway through a line loses the part already read.
  `MessageReader` keeps a partly received message across a timeout, as the
  end-to-end suite's tunnels need, so each message is decoded exactly once.
- **Speech.** An utterance is announced by one `SpeechQueued` frame as it is
  queued, then a `SpeechStarted` if it plays, then exactly one `SpeechEnded`
  (decision D17). Only `SpeechQueued` carries text, so no other frame competes with
  it as a matchable utterance. `Sound` reports a sound played at once for an
  event, outside any utterance; a sound in the speech stream is named in its
  utterance's text instead (`sound: spelling-error`). `SpeechPaused` is sent
  once per change, as it is applied.
- **Entries.** A `JobStarted` goes to event subscribers for each entry of Core's
  queue, once, as its job starts ([verbatim-core-rewrite](verbatim-core-rewrite.md),
  "The event stream"), ahead of the speech of its trace's job. It holds no text
  of an application. Its `JobPlace` tells a window that could not be read
  apart from none. A first speech subscriber is given the startup history and
  an event subscriber none, so a client that subscribes late to both can hear
  speech whose entry it has no frame for.
- **Reads that fail.** A dumped node's and a focus entry's properties are each
  a `FieldRead`: a value, none, or why the application's call failed, so that
  a failed read shows apart from an empty one, which speech's emptying rule
  does not keep. A tree dump that has no tree has a reply of its own.
  `Frame::Error` answers a fault of the protocol or of the plane, a request
  Core dropped unanswered (`ABANDONED`), `OpenMenu` once Verbatim's menu has
  ended, and `DumpRecorder` until it is rebuilt.
- **`DumpTree`.** The reply, `TreeDump`, holds the root node and how the walk
  ended (`DumpEnd`): whole, paused at its budget and let go, or stopped at a
  node it had read or one too deep. Each `DumpedNode` is `Uia`, `Msaa` or
  `Ia2`, the API Core read it through, with only that API's reads: an
  `IAccessible2` object has MSAA's until one of its own is read. A node's
  `Location` is `NotAsked` unless the request asked for locations, since for
  some elements, a window's title bar among them, the application's UI thread
  is asked for them; without them no node has the `Offscreen` state either.
  Nodes carry no reader's id, which would name nothing a client can use. A
  dump with no tree is answered `TreeNotDumped`: no focus, no program to
  ask, or the walk not read (`NotRead`).
- **`AwaitIdle`.** Idle is the reducer's
  ([verbatim-core-rewrite](verbatim-core-rewrite.md), "The harness"). The
  answer follows every utterance Core queued before it, so on a speech
  connection those arrive first. `NotIdle` says what was outstanding, read
  from Core's records. The [verbatim-input guide](verbatim-input.md) describes
  the numbered input it can wait for.
- **`DumpFocus`.** The committed focus with its ancestors, nearest first, each
  with the API Core read it through (`NodeApi`: UIA, MSAA, `IAccessible2`, or
  Windows alone for a plain window). The focus alone has its value, in the
  same JSON object as the fields every entry has; a client reads an
  ancestor's with `DumpTree`.
- **`DumpQueue`.** Core's queue, its front first, the request the front
  awaits and the ids Core holds of each reader. The request is `Out`, with
  whom it is asked of (`AskedOf`: the listener, the outpost of a program, or
  an outpost not yet given one) and its due, or `NotFound` when Core has no
  request of that number; `asked` is null only when the front awaits none.
- **`Latency`.** The last records, newest first, at most as many as asked
  for and at most 100, each of the first utterance of a trace, kept once its
  first frame has played, even if it is cut later; [the inspect
  guide](../../how-to/inspect.md) lists what has none. A record holds its
  trace, three moments, its wait behind earlier speech, null when its
  synthesis never started, and its stages, and nothing of what was said. A
  `LatencyStageKind` with a count of asks or calls carries it, and gives the
  label and count that Core's log line shows too; both show a length of
  time with `verbatim-model`'s `Tenths`.
- **Keys.** No request injects a gesture into the keyboard hook's thread, so
  that the thread takes only keys
  (`books/dev/src/explanation/design/ownership.md`): a client presses a
  gesture's keys with `SendKeys`. `OpenMenu` opens Verbatim's menu pressing no
  key, for the NVDA capture tool (`books/dev/src/how-to/nvda.md`).
- **Ends.** `Quit` has no reply: its one answer is the end of every connection
  as the process exits, after every frame sent before it, and the exit code
  says how it went. `OutpostEnded` goes to event subscribers once Core has
  handled an outpost's end, the evidence a test waits on before expecting its
  replacement.

## The modules

- `client` — the control-plane client every tool shares:
  `Client::connect_pipe()` on the well-known pipe, `connect_pipe_named(name)`
  for tests, each waiting with `WaitNamedPipeW` up to 5 seconds while every
  instance is busy, since the plane makes its next instance only as it takes a
  connection, `connect_tcp(addr)`, which dials `addr` and sends the control
  `Hello` at once, so it reaches only an endpoint that speaks the control
  protocol from the first byte (Verbatim itself never listens on TCP), and
  `from_tcp_stream(stream)`, which completes the handshake on a socket that is
  already connected: the end-to-end suite reaches a Verbatim through the test
  agent by sending the agent's `Hello` and `OpenControlTunnel` on one socket,
  then handing that socket to `from_tcp_stream`. `open_relayed_pipe(name)`
  opens the pipe overlapped, with no handshake, for the agent's tunnel, which
  relays its client's bytes. Both pipe opens go through one private open, so
  no client opens the control pipe without the wait for a busy pipe or the
  check that its server runs in the client's Windows session. Every
  constructor completes the `Hello` handshake; `request` matches replies by
  correlation id, discarding every other frame that arrives while a reply is
  pending, stream frames on a subscribed connection included; `next_frame`
  reads any frame, for subscription loops; `send` writes a request and returns
  its id without waiting, for a subscribed connection that must not lose a
  frame while it waits, its reply read among the frames. Both read through a
  `MessageReader`, so a read timeout set on a TCP transport never splits a
  frame. `set_read_timeout` sets it on both socket handles the client holds,
  the writer's and the reader's duplicate, since each has its own. It is
  single-threaded by design, so its synchronous pipe handle never has a read
  and a write at once. The one exception is `split`, which only a TCP client
  allows: it hands back the writing half, a `Sender` with `send`, and the
  reading half, a `Receiver` with `next_frame`, for use on two threads
  (`Sender::shutdown` ends the connection, so a read pending on the `Receiver`
  returns at once with an error), as the end-to-end harness's speech collector
  reads on a thread of its own; a socket serves a read and a write at once,
  where a synchronous pipe handle would hold the write until the pending read
  finished.
- `plane` — Core's control plane, described below: `ControlPlane`, the
  `Forwarded` requests it hands Core through a `CoreSink`, each with its
  `Responder`, and `PlaneInbox`, where other threads post. It takes only a
  `Broadcast`, made by one constructor per broadcast frame, and answers
  `PlaneGone` once the plane has ended. `NO_RECORDER` is what it answers
  until the input recorder's dump is rebuilt, and `ABANDONED` what a client
  reads when Core drops its request.
- `send_keys` (public, used by the plane's `SendKeys` and by the agent's
  request of the same name) — `parse_combo` and `parse_all` (validating every
  entry against the shared key-name vocabulary before anything is injected)
  and `inject`, which synthesizes the modifier-down, key, modifier-up sequence
  via `SendInput` with correct extended-key flags; `parse_key` and
  `inject_transition` press or release one key on its own, for the agent's
  `PressKey` and `ReleaseKey`, numbered as a stroke of its own when a number
  is given; `gesture_keys` gives the `SendKeys` entry that presses a keyboard
  gesture, the Verbatim modifier as Insert (`kb:verbatim+v` as `insert+v`),
  for the end-to-end harness and `verbatim-inspect`; `inject_numbered` does
  the same with each combination numbered in its key events' `dwExtraInfo` for
  the end-to-end harness (`verbatim_input::harness`), the last event of each
  marked last, and returns the last number. The modifier position accepts
  Control, Shift, Alt, either Windows key, and the screen-reader modifiers
  Insert, numpad Insert, and Caps Lock, so an NVDA command such as `insert+t`
  can be pressed.

## The control plane

One thread, `verbatim-control-plane`, owns the pipe's instances, every
connection with its session, subscriptions and outgoing queue, and the startup
speech history, and waits on one completion port where every pipe operation
completes (the pending connect, each connection's read and writes) and other
threads post. `start_on` makes the first pipe instance on the calling thread,
first-instance only, so a pipe another Verbatim holds fails the start, its
security descriptor restricting it to the owning user and remote clients
rejected (`plane/pipe.rs`), then starts the thread, which makes its port.

As a client connects, the next instance is made before the connection is read,
since its first read can complete at once and be answered before the plane
goes on, and a client opening its next connection on that answer would
otherwise find every instance busy. A connection reads and writes through two
handles to the one file, so its read and its writes are each in flight at
once, and its connect, read and writes are each an overlapped operation of
`verbatim-process` (`PipeIo::connect`, `PipeWriter`), whose completion the
port brings.

A connection must say `Hello` first, or is answered an error and closed. It
answers `Hello`, the subscriptions, `SendKeys` (injected on its own thread
with `SendInput`), `Latency` and `DumpRecorder` itself, refusing the last
until the trace of inputs is rebuilt, and hands `Status`, `DumpFocus`,
`DumpQueue`, `AwaitIdle`, `DumpTree`, `OpenMenu` and `Quit` to Core through
its `CoreSink`, each with a `Responder` whose answer, or whose drop
unanswered, posts the one reply back, `ABANDONED` for a drop. A connection's
requests are taken one at a time: while one is out to Core, its next line
waits in its bytes, and other connections go on. It fills `Status`'s active
synthesizer from the `SynthName` speech posted once it started, as it writes
the reply, and names none before then. An answer for a connection already
closing is dropped with a debug line; one for a request the connection is not
waiting on is a defect, logged. It answers `Latency` through the
`LatencyReader` speech posted with the `SynthName`
(`PlaneInbox::speech_ready`), which copies the records out of
the latency ledger under its lock
([verbatim-core-shell](verbatim-core-shell.md), "The latency ledger"), and
answers with none before then, when nothing has played.

Core's thread only posts to it, which takes no lock and waits on nothing. The plane
does hold the latency ledger's lock while it copies records out, and Core's
thread takes that lock as it hands speech an utterance (`Ledger::said`), so it
can wait there for a copy of at most 100 records. Each
frame is posted once, and the plane copies it to each subscriber's queue,
speech frames to the startup history too until the first speech subscriber
takes it, so a test that subscribes once Verbatim is ready still hears its
startup speech; a history that reaches 1,024 frames with no subscriber is
dropped. The order the port gets posts in is the one order of every frame and
answer. A subscriber with 256 frames queued is dropped, logged as handled, and
the others go on: a subscriber relies on seeing every frame, an utterance's
ending above all, and its connection's end shows where a dropped frame would
not. One that does read can be dropped too: the plane takes everything its inbox
holds before it handles a write's completion, so more than 256 frames posted at
once can fill the queue behind a write that has already finished, and a first
speech subscriber's startup history of more than 256 frames fills it alike.
A frame that no connection takes and no history keeps is not encoded, since
most entries start with no one watching. A connection whose read has ended and whose writer has settled is
dropped.

`finish` posts `Finish` and waits up to its bound: the plane stops accepting
and reading, writes what was queued before it to each connection, closes it,
and returns once none is left; a frame posted after it is dropped with a debug
line, and a post once the thread has ended is answered `PlaneGone`. The
plane's thread holds the sending end of a channel that `finish` waits on, so
its end, however it comes, is what `finish` sees.
