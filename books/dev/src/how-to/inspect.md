# Driving a running Verbatim with verbatim-inspect

How to drive and watch a running Verbatim through the control plane with `verbatim-inspect`, and how to read the latency line it and Verbatim's log report.

`verbatim-inspect` is a developer CLI over the control plane
(decision D8; `books/dev/src/explanation/architecture.md`, "Standing rules without a number"). It is not a child of Core and is not in
any job object; it attaches through the named pipe (or, for a VM or CI
agent, a TCP tunnel) like any other control-plane client. Every subcommand
prints plain text, one fact per line, with no tables or spinners, so it
reads well piped, redirected, or through a screen reader. Timestamps
render as local wall-clock time with no zone suffix, such as
`2026-07-14T10:42:32.158`, through the Win32 conversion that is correct
across daylight-saving transitions. The crate itself is
`crates/verbatim-inspect`; its connection goes through
`verbatim-control`'s `Client` ([the control protocol](../reference/control-protocol.md)).

Build and start a Verbatim to inspect first:

```
cargo verbatim-build
target\debug\verbatim-guardian.exe
```

`cargo verbatim-build` is an alias, defined in `.cargo/config.toml`, for
`cargo build -p verbatim-guardian -p verbatim-core-shell -p verbatim-reader-windows -p verbatim-synth-host`.

The guardian starts Core, `verbatim-core.exe`, from its own folder,
and Core finds `verbatim-outpost.exe`, `verbatim-listener.exe`
and `verbatim-synth-host.exe` next
to its own executable; without the synthesizer host, no synthesizer can
start. Building `verbatim-synth-host` also puts eSpeak NG's compiled
data, the `espeak-ng-data` directory, in `target\debug`, where the host
looks for it; a copy of Verbatim run from another folder needs that
directory beside the host. Building `verbatim-core-shell` likewise copies the
top-level `sounds` folder, the default theme's sounds, and the
`extensions` folder, whose `builtin` holds the built-in modules, into
`target\debug`. A copy run without the first speaks each sound's
indication instead, and one without the second says that the built-in
modules failed to load.

Then, in a second terminal, run `verbatim-inspect` subcommands against it.
Every subcommand accepts a global `--connect <ADDRESS>` option before the
subcommand name:

- Omit `--connect` entirely to reach the well-known local named pipe — the
  ordinary case when both `verbatim-inspect` and the Verbatim you are
  inspecting are on the same machine.
- `--connect tcp:HOST:PORT` connects over TCP instead and sends the
  control-plane `Hello` at once, so it works only against an endpoint that
  speaks the control protocol from the first byte. Verbatim itself never
  listens on TCP, and the test agent speaks its own protocol first, so
  this does not reach a Verbatim through the agent: the E2E suite does
  that in code, sending the agent's `Hello` and
  `OpenControlTunnel` and then handing the socket to
  `Client::from_tcp_stream`.
- Anything else passed to `--connect` is treated as a literal named-pipe
  path, for tests that start a `ControlPlane` on a non-default pipe name.

The subcommands:

- `status` prints the process id, version, active synthesizer (none before
  speech has started), and one line per known outpost: the program it
  reads, as its process id and its creation time, the number Windows gives
  and the JSON carries, counted in units of 100 ns since 1601 (UTC),
  and its state, starting (with its own pid once it runs), ready with its
  pid, or restarting.
- `watch-events` prints one line as each entry of Core's queue starts
  running, keys' and timers' among them: the job's name, its trace id, its
  local time, the event it came from or "no event", and what it is about: a
  window and the program that serves it, a program with no window, a program
  whose window could not be read, with the failure, or nothing. It holds no
  text of an application. An event replaced, refused or dropped before its
  turn has no line here, and the log says why.
- `watch-speech` subscribes to speech and prints up to three lines per
  utterance, each labelled with its utterance id: one when it is queued
  (with its text, its trace id, and the milliseconds, to a tenth, since
  the triggering event), one when its first frame plays, and one when it ends, saying
  whether it completed, was cancelled, or failed. An utterance cancelled
  before it played gets no audio-started line, only its ending.
- `watch` subscribes to both on one connection and interleaves them in
  arrival order, each line prefixed `event` or `speech`. Because the lines
  interleave in the order Verbatim actually produced them, an event line
  reads above the speech it caused — the fastest way to eyeball
  whether a gesture produced the announcement you expected.
- `send-gesture <identifier>` presses a keyboard gesture's keys through
  `send-keys`, the Verbatim modifier as Insert, for example
  `verbatim-inspect send-gesture kb:verbatim+v` presses `insert+v` to
  open the Verbatim menu. They are real keys, so they need what
  `send-keys` needs, below.
- `send-keys <combo...>` synthesizes real OS keyboard input via `SendInput`,
  reaching whatever currently has focus — for example `verbatim-inspect
  send-keys downarrow enter "shift+tab"`. Because this is real synthetic
  input, it needs an unlocked, focused
  interactive desktop to land anywhere (see [Troubleshooting](troubleshooting.md)). It
  passes through Verbatim's keyboard hook like typed keys, so each key-down
  cancels speech, and a lone `shift` pauses or resumes it.
- `latency --last N` prints the N newest latency records (default 10, at
  most the last 100), newest first: the trace, when it began, and the
  milliseconds from then to the speech queued and to the audio started, with
  how much of the latter was the wait behind earlier speech, or that the wait
  is unknown when no start of its synthesis was stamped, then one
  indented line per stage it passed, such as `reads: 8.0 ms, 36 calls`. The
  stages are those of the log line below, and are kept whatever level the log
  is at. The text spoken is not kept: the trace finds it in the log's line,
  which is written only at `input_output` or `debug`. A record is of the
  first utterance of a trace, kept once its first frame has played, even if it
  is cut later. These have no record:
  - a later utterance of a trace whose first one was measured, also when that
    first one was dropped before it played. Only the newest 256 traces are
    remembered, so one that speaks again after 256 others is measured again;
  - an utterance whose first frame the audio device timed at a moment that
    could not be placed on the run's clock, which logs a warning;
  - one with two stamps out of order, which logs a defect;
  - one pushed out, before its record was made, by 256 later ones not yet ended;
  - the words a theme speaks for an earcon.

  To compare a UIA application's
  focus reads with and without remote operations, set
  `remote_operations = false` under `[uia]` in `settings.toml` next to
  `verbatim-core.exe` and restart Verbatim: its outposts then read every UIA
  focus's ancestors with the classic walk, one call per ancestor. The
  default is on.

Verbatim's own log, `logs\<pid>\verbatim.log` beside its executable for the
launch whose guardian has that process id, also carries one line per
trace, for its first utterance, when
`log_level` in `settings.toml` is `"input_output"` or `"debug"`
([verbatim-log](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-log/src/lib.rs)), written once the audio device's
clock has passed its first frame; with no such clock (the silent device of
the end-to-end runs), once the device has taken that frame, so the line
sits beside the speech it measures; and when playback stopped first, or
the clock could not be read, when the utterance ends.
For example:

`12.3 ms for "Voice combo box English (Great Britain) collapsed Alt+v": 9.5 ms to speech and 2.8 ms to sound, not counting 0.4 ms waiting behind earlier speech. Event: hook to Core 0.1, waiting in Core's queue 0.0, to the readers 0.3 (1 asks), reads 8.6 (36 calls), back from the readers 0.2, reducer 0.1, to speech 0.2. Speech: to the synthesizer host 0.1, the host's first chunk 0.4, back from the synthesizer host 0.1, leading silence 0.1, mixer and device 2.0.`

The total is everything from the key or the reader's observing the event
to the audio engine taking the first sample, except time spent waiting
behind earlier speech, which is reported separately. The stages, in
milliseconds:

- Hook to Core: for a key, from the keyboard hook seeing it to Core taking
  it.
- Waiting in the listener's queue, the listener's check, reader to Core: for
  an application's event, from the listener receiving it to a worker taking
  it, the worker's check with its calls into the application, and from there
  to Core taking it. An event no worker checked has only the last, from the
  reader receiving it.
- Mark to Core: for speech that goes on from a mark, from the mark to Core
  taking it.
- Earlier in the trace: for speech said by a job that an earlier one queued,
  the time until it was queued.
- Waiting in Core's queue: until the saying job ran.
- Waiting for a reader to start, to the readers, reads, back from the
  readers: the job's requests, with how many were answered and the calls
  into applications they took.
- Asks never answered, blocking work, sleeping, running other jobs: the
  job's other waits.
- Reducer, to speech: the saying job's own work, and the hand-off to
  speech's thread.
- To the synthesizer host: from speech's thread asking the host to speak
  until the host has read the request. Then the host's first chunk: the
  host's synthesizer to its first audio. Then back from the synthesizer
  host: from the host beginning to write that audio until speech's thread,
  which reads the host's pipe itself, takes it.
- Synthesis: in place of those three, from asking to the first audio, when
  the host gave no times of its own.
- Leading silence: the silence before the first sound, which is not played; none
  is counted with `trim_leading_silence` off, since it is then played as sound.
- Mixer and device: until the audio engine took the first sample, or, where the
  audio thread ran too late to see that, until the device's own clock passed it.
- Device clock: from the engine taking the first sample until the
  device's own clock passed it, read from the audio device's clock; only
  with a real device, so not in the suite's silent audio mode.

Once a key has been pressed, the line ends with one more sentence: "From
the last key to speech 3.4.", the time from the hook seeing the last key
that Core had taken when it said the utterance to the speech queued. A key
still on its way to Core then is not counted. Every press Core takes counts,
a modifier alone and a repeat of a held key among them; a release, and a
key Verbatim sends itself, do not. It is measured whatever trace the speech came
on, so it compares two builds that start an announcement's line at
different points, such as one that speaks a key's answer from the read
the program's own event caused and one that speaks it for the key. It
times the key that came last, which in a burst of keys may be a later key
than the one the speech answers.

A stage is left out when the announcement did not pass it. A caret key's line starts when the keyboard hook saw the
key, so its total covers everything from the key to the first sample; the
caret's report in a standard edit control, read through window messages,
has the same stages as one read through UIA. A caret event with no key
behind it (typing, a paste, a mouse click) is not spoken, as in NVDA,
so it has no line; the report of the caret when a text field gains the
focus is part of the focus's own trace. For the synthesizer host's own split between the pipe and
synthesis, set
`RUST_LOG=warn,verbatim=debug,verbatim::synthesizers=trace`: the host then
logs `host request` and `host audio` with each trace id.
- `focus` prints Core's committed focus: its commit number and whether its
  reader still runs, then the focus and each ancestor, nearest first, one a
  line, each with the API Core read it through (`UIA`, `MSAA`, `IA2`, or
  `window` for a plain window), its window and the program serving it. Below
  each stand the facts of it that a rule of an extension can match, one a line,
  written as in a rule file, such as `control-type = "Edit"`, so that a line can
  be copied into a rule's match. In a rule, the facts that one API alone gives
  also need its `backend`. A line that begins with `#` is a fact that cannot be
  copied: one that no match names, a level or a position, as `# position: 2 of 5`; one
  `not read`, with the failure; or `not asked`, for the level of an ancestor, which
  Core does not ask. A property that the control does not have is left out; a fact of its
  window or API that it does not have is `none`. The
  facts are these, as Core last read them: the role, name, value (left out for an item of
  File Explorer, whose value Core does not keep), states, description, level and position,
  the window's class as the rules have it and as Windows gives
  it, its control id, and by API the automation id, class name, framework and
  control type, or the attributes. The class as the rules have it is by the rules
  in force when the focus was read: after a reload that changes it, move the focus
  away and back first. A rule can name other facts, which
  are in
  [the format](https://github.com/Neurrone/verbatim/blob/main/docs/design/extension-rules.md).
  Each fact is what the application said, whatever the rules made of it. A property that
  a rule changed has another line after it for each change, in the order applied, with
  what the rule made of it, the module and the rule: after `role = "dialog"`,
  `# role: editable-text, set by notepad/goto-line-is-edit`. A change with no line of its
  property before it is of one that the control did not have. The changes of what no
  application says, such as the behaviours, follow the position.
- `queue` prints Core's queue: one `pending:` line per entry, the front
  first, with where its job waits; an `asked:` line with the request the
  front awaits, whom it is asked of (the listener, or an outpost by its
  program) and when Core stops waiting, or
  that Core has no request of that number; and one `held:` line per reader
  with the count of ids Core holds of it.
- `dump-tree` asks for the accessibility tree of the window holding the
  focus, walked from its top-level window as Core's navigation walks it,
  each window through the API Core reads it with, and prints one node per
  line indented two spaces per depth level, with that API (`UIA`, `MSAA` or
  `IA2`), its role and name: "(no role)" or "(no name)" for one the
  application gave none of, and "(role unread: why)" or "(name unread:
  why)" for one whose read failed, with the failure. Core asks the outpost
  of the focus's program, in order behind that outpost's other requests,
  and with no focus, or when the focus's program could not be read, prints
  why there is no tree and fails. Where each node is and whether it is off the
  screen are not read unless asked for with `--locations`, since for some
  elements, a top-level window's title bar and its buttons among them, UIA
  asks the application's UI thread for them (`WM_GETTITLEBARINFOEX`),
  which Windows answers for one window at a time across the desktop,
  about 6 ms alone and seconds under load, while the application waits.
  Without the option a first line says they were not read, and no line
  shows a location; with it each line ends with `, at LEFT,TOP
  WIDTHxHEIGHT`, `, no location` for a node that reports none, or
  `, location unread: why`, and `, off screen` for one that is. A trailing
  line notes when the tree is incomplete: the walk reached its budget of
  nodes, a node it had read already, or its depth limit of 64 levels.
- `dump-recorder` asks Core to dump its trace and its readers' into a new
  folder of the dumps folder, and prints that folder's path. It does so
  while a recording is made too.
- `start-recording FOLDER` records every process of Verbatim's into the
  folder, absent or empty, from now on, and prints its path once each process
  that runs has been told. `--video` also records the screen and Verbatim's
  sound, into `video.mp4` in the folder, for which `ffmpeg` must be on
  Verbatim's `PATH`; a line says so where the video did not start, and the
  recording goes on without it.
- `stop-recording` ends the recording, waits until it is sealed, and prints
  the path of its database, then a line for each log that is not whole or that
  no replay can start in, and for each part of the video that is missing, with
  why. Verbatim says "Saving recording", then what came of it.
- `quit` asks Verbatim to exit cleanly through the control plane, prints
  "quitting", and waits for the connection's end, which comes once
  Verbatim has written everything it sent before the quit. A recording that
  `start-recording` began is saved first, for at most 10 seconds; a second
  `quit` does not wait.

Reading `watch`'s output: each `event` line names the trace id that the
`speech` lines it causes share, so a working focus announcement is a `focus`
job's line, then a `speech` line of the same trace with that control's name,
role and state. A key can give several lines of one trace: `cut`, when it
cancels speech, then its command's job. An MSAA event's job follows a `pump`
job, which takes the waiting events on the oldest one's trace. A `speech` line
with no `event` line of its trace above it was said before this client
subscribed, or is the speech pipeline's own.
