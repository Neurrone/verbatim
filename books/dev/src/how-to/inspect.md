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
`verbatim-control`'s `Client` ([its guide](../reference/crates/verbatim-control.md)).

Build and start a Verbatim to inspect first:

```
cargo verbatim-build
target\debug\verbatim.exe
```

`cargo verbatim-build` is an alias, defined in `.cargo/config.toml`, for
`cargo build -p verbatim-app -p verbatim-outpost -p verbatim-listener -p verbatim-synth-host`.

Verbatim finds `verbatim-outpost.exe`, `verbatim-listener.exe` and
`verbatim-synth-host.exe` next
to its own executable; without the synthesizer host, no synthesizer can
start. Building `verbatim-synth-host` also puts eSpeak NG's compiled
data, the `espeak-ng-data` directory, in `target\debug`, where the host
looks for it; a copy of Verbatim run from another folder needs that
directory beside the host. Building `verbatim-app` likewise copies the
top-level `sounds` folder, the default theme's sounds, into
`target\debug`; a copy run without it speaks each sound's indication
instead.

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
  (with its text, its trace id, and the delta since the triggering
  event), one when its first frame plays, and one when it ends, saying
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
- `latency --last N` prints the N most recent end-to-end latency timelines
  (default 10), newest first: event-observed time, and the millisecond
  deltas to speech-queued and audio-started when each is known, then one
  indented line per stage the timeline passed, the stages the log line
  below names. To compare a UIA application's
  focus reads with and without remote operations, set
  `remote_operations = false` under `[uia]` in `settings.toml` next to
  `verbatim.exe` and restart Verbatim: its outposts then read every UIA
  focus's ancestors with the classic walk, one call per ancestor. The
  default is on.

Verbatim's own log, `logs\<pid>\verbatim.log` beside its executable for the
launch whose guardian has that process id, also carries one line per
announcement when
`log_level` in `settings.toml` is `"input_output"` or `"debug"`
([verbatim-log](../reference/crates/verbatim-log.md)), written once the audio device's
clock has passed its first frame; with no such clock (the silent device of
the end-to-end runs), once the device has taken that frame, so the line
sits beside the speech it measures; and when playback stopped first, or
the clock could not be read, when the utterance ends.
For example:

`12.3 ms for "Voice combo box English (Great Britain) collapsed Alt+v": 9.5 ms to speech and 2.8 ms to sound, not counting 0.0 ms waiting behind earlier speech. Event: reducer 0.0, to speech 0.1. Speech: synthesis 0.6, leading silence 0.1, mixer and device 2.0.`

The total is everything from the key or the reader's observing the event
to the audio engine taking the first sample, except time spent waiting
behind earlier speech, which is reported separately. The stages, in
milliseconds:

- Hook to Core: for a caret key, from the keyboard hook seeing the key to
  the reducer having handled it and asked the outpost for the caret.
- Reducer, to speech: the reducer, and the hand-off to the speech
  manager.
- Synthesis: from synthesis starting to the synthesizer's first audio,
  for a synthesizer in Verbatim's own process. A synthesizer host's is
  split in four: synthesizer request (the driver asked to speak until its
  request's write begins), to the synthesizer host (from that write until
  the host has read the request), the host's first chunk (the host's
  synthesizer to its first audio), and back from the synthesizer host
  (from the host beginning to write that audio until the synth thread,
  which reads the host's pipe itself, handles it).
- Leading silence: the leading silence the trimmer dropped.
- Mixer and device: until the audio engine took the first sample.
- Device clock: from the engine taking the first sample until the
  device's own clock passed it, read from the audio device's clock; only
  with a real device, so not in the suite's silent audio mode.

Once a key has been pressed, the line ends with one more sentence: "From
the last key to speech 3.4, a key that typed text." (or "typed nothing"),
the time from the hook seeing the last key it saw before the speech was
queued to the speech queued. It is measured whatever trace the speech came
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
- `dump-tree` asks for the accessibility tree of the window holding the
  focus, walked from its top-level window, and prints one node per line
  indented two spaces per depth level, with its role and name: "(no role)" or "(no name)" for one the
  application gave none of, and "(role unread: why)" or "(name unread:
  why)" for one whose read failed, with the failure. The rewrite's Core asks the outpost of the
  focus's program, in order behind that outpost's other requests, and
  answers an error with no focus, or when the focus's program could not
  be read; the old app dumped the main window of the application holding
  attention. Each element's children are read in one call. Where each node is and whether it is off the
  screen are not read unless asked for with `--locations`, since for some
  elements, a top-level window's title bar and its buttons among them, UIA
  asks the application's UI thread for them (`WM_GETTITLEBARINFOEX`),
  which Windows answers for one window at a time across the desktop,
  about 6 ms alone and seconds under load, while the application waits.
  Without the option a first line says they were not read, and no line
  shows a location; with it each line ends with `, at LEFT,TOP
  WIDTHxHEIGHT`, or `, no location` for a node that reports none, and
  `, off screen` for one that is. A trailing line notes when
  the tree is incomplete: the outpost's depth or node-count cap cut the
  walk short, or an element went away during it, leaving the part of the
  tree under it unread.
- `dump-recorder` asks Core to write its flight recorder's current contents
  to disk (next to `verbatim.exe`, under a `dumps` folder, named
  `flight-<UTC timestamp>.jsonl`) and prints the path it wrote to. Useful
  for capturing a live session as a `verbatim-core` replay fixture without
  waiting for a crash.
- `quit` asks Verbatim to exit cleanly through the control plane, prints
  "quitting", and waits for the connection's end, which comes once
  Verbatim has written everything it sent before the quit.

Reading `watch`'s output: each `event` line names the trace id that the
`speech` lines it causes share, so a working focus announcement is a `focus`
job's line, then a `speech` line of the same trace with that control's name,
role and state. A key can give several lines of one trace: `cut`, when it
cancels speech, then its command's job. An MSAA event's job follows a `pump`
job, which takes the waiting events on the oldest one's trace. A `speech` line
with no `event` line of its trace above it was said before this client
subscribed, or is the speech pipeline's own.
