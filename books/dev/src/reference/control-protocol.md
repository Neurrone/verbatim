# Control protocol

The control protocol (decision D8; `books/dev/src/explanation/architecture.md`, "Standing rules without a number"): one JSON message a line between a client and Core's control plane, over a named pipe. The declarations are in `crates/deterministic/verbatim-control-protocol/src/lib.rs`.


The crate `verbatim-control-protocol` declares it: `Request` in a `RequestEnvelope` with a correlation
id, `Frame`, and `ReplyPayload`, each variant and field documented there, one
JSON message a line. `PROTOCOL_VERSION` gives the version and what each one
changed. Its serialized form is pinned, each variant, in
its `src/pinned.rs`. `Hello` must name `PROTOCOL_VERSION`: any other version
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
- **Speech.** An utterance is announced by one `SpeechQueued` frame, which
  Core's thread posts as it says it, before speech is handed it, then a `SpeechStarted` if it plays, then exactly one `SpeechEnded`
  (decision D17). Only `SpeechQueued` carries text, so no other frame competes with
  it as a matchable utterance. `Sound` reports a sound played at once for an
  event, outside any utterance; a sound in the speech stream is named in its
  utterance's text instead (`sound: spelling-error`). `SpeechPaused` is sent
  once per change, as it is applied.
- **Entries.** A `JobStarted` goes to event subscribers for each entry of Core's
  queue, once, as its job starts (the `verbatim-core` crate's event stream), ahead of the speech of its trace's job. It holds no text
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
  ended, a `DumpRecorder` whose dump could not be written, or that
  has no traced process to dump, and a recording's start or stop that is
  refused.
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
- **`StartRecording` and `StopRecording`.** One recording runs at a time. A
  start names an absolute folder, absent or empty, and is answered with
  `RecordingStarted` once Core records and every running reader has been told.
  It is refused, with why, while another recording runs, starts or stops,
  and where the folder cannot be used or the recording process does not start.
  With `video`, the screen and Verbatim's sound are recorded too, into
  `video.mp4` beside the database, by the `ffmpeg` on Verbatim's `PATH`. The
  answer then waits for the video's start, up to 35 seconds, and says whether it
  runs: one that does not start leaves the recording without it. A stop is
  answered with `RecordingStopped` once the recording is sealed, however long
  that takes: its database's path, and each log that ends early, was not
  recorded or cannot be replayed, with why, then in the same form, under a
  file's name, what its video or the sound of that lacks. It is refused while no recording runs, and
  while one starts: that recording goes on, and can be stopped once its start
  is answered. A stop whose recording was not sealed is an error that says what
  to do; the recording has ended all the same. A start is answered even where
  Core's own copying could not begin, as when Windows makes no thread for it or
  its file cannot be made; the answer to the stop then names Core's log as not
  recorded. A recording that ends early by itself stops with no request: its
  client is told nothing, and a later stop is refused.
  [Copying the ring to files](../explanation/design/copying-the-ring.md)
  has the rest.
- **`AwaitIdle`.** Idle is the reducer's
  (the `verbatim-core` crate's harness). The
  answer and the frame of every utterance said before it are posted by one
  thread, in that order, so on a speech connection the frames arrive first. `NotIdle` says what was outstanding, read
  from Core's records. `verbatim-input`'s root docs describe the numbered input it can wait for.
- **`DumpFocus`.** The committed focus with its ancestors, nearest first, each
  with the API Core read it through (`ControlIdentity`: UIA, MSAA, `IAccessible2`, or
  Windows alone for a plain window). The focus and an ancestor have the same
  fields. The role, name, value, states, description, level and position are raw:
  what the application said, as a rule's match sees it, but for the value of an
  item of File Explorer, which Core leaves out and gives as none. The level is `NotAsked` for an
  ancestor, unless it was the focus as Core read it, since an ancestor's level is not
  spoken. `changed_by` lists what the
  rules of extensions changed of the control, in the order applied: the module, the
  rule, the property and what the rule made of it. They are made
  after what Verbatim itself does for that kind of control, which the report does not
  tell. What the application had said is the property's own field alone. Each entry
  also has what a rule can tell it apart by: in `window_read`, the class of its nearest window, as Windows
  gives it and as the rules in force when Core read the control have it, with that
  window's control id; and in `identity`, by its API,
  UI Automation's automation id, class name, framework and control type (its
  number), or an object's `IAccessible2` attributes, or nothing more for another
  object of MSAA and for a plain window. A read that failed says why, apart from one
  that found none.
- **`DumpQueue`.** Core's queue, its front first, the request the front
  awaits and the ids Core holds of each reader. The request is `Out`, with
  whom it is asked of (`AskedOf`: the listener or the outpost of a program)
  and its due, or `NotFound` when Core has no
  request of that number; `asked` is null only when the front awaits none.
- **`Latency`.** The last records, newest first, at most as many as asked
  for and at most 100, each of the first utterance of a trace, kept once its
  first frame has played, even if it is cut later; [the inspect guide](../how-to/inspect.md) lists what has none. A record holds its
  trace, three moments, its wait behind earlier speech, null when its
  synthesis never started, and its stages, and nothing of what was said. A
  `LatencyStageKind` with a count of asks or calls carries it, and gives the
  label and count that Core's log line shows too; both show a length of
  time with `verbatim-model`'s `Tenths`.
- **Keys.** No request injects a gesture into the keyboard hook's thread, so
  that the thread takes only keys
  ([ADR 0006](adr/0006-one-owner-per-fact.md)): a client presses a
  gesture's keys with `SendKeys`. `OpenMenu` opens Verbatim's menu pressing no
  key, for the NVDA capture tool (`books/dev/src/how-to/nvda.md`).
- **Faults.** `InjectFault` raises one of six faults, for the tests of how
  Verbatim contains each way a process ends. What it answers is on
  `Request::InjectFault` in
  [`lib.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-control-protocol/src/lib.rs),
  and its rules and their reasons in [containment](../explanation/design/containment.md),
  "Faults raised for the tests".
- **Ends.** `Quit` has no reply: its one answer is the end of every connection
  as the process exits, after every frame sent before it, and the exit code
  says how it went. `OutpostEnded` goes to event subscribers once Core has
  handled an outpost's end, the evidence a test waits on before expecting its
  replacement.
