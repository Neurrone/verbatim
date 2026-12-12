# Crate guides

A reviewer's guide to the workspace, one file per crate. Crates appear
below in dependency order — each one uses only concepts explained
before it — so reading top to bottom works front to back.
[Architecture](../../explanation/architecture.md) holds the decisions of record this
code implements; [the roadmap](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap.md) holds the rewrite's
phases. A guide says what its crate does and how its
intricate parts work, and why; its API is in its rustdoc (`cargo doc -p
<crate> --no-deps --open`), which a guide does not list.

Keep the file for a crate current when its mechanism changes. The rule
has a second half, the one that slips: when a change lands behavior
another crate's guide describes, such as a "not yet" that becomes true or
a policy another file summarizes, search the docs for claims about that
behavior and update them too, because a commit that updates only the
changed crate's own guide leaves those claims stale.

The rewrite's crates and the crates both products share are in `crates/`.
The old product's crates are in `old/`, so a search of `crates/` finds
only the rewrite and porting reads `old/` on purpose; they stay workspace
members, built and tested, until their behaviours are ported and they are
deleted (Dickson, 2026-12-12).

## The crates, in dependency order

- [verbatim-test-temp](verbatim-test-temp.md) — a folder of one test's own
  under the system temp folder; a dev-dependency, and the test tools'.
- [verbatim-names-ids](verbatim-names-ids.md) — the derive by which a type
  says which reader objects it names.
- [verbatim-model](verbatim-model.md) — the normalized tree, event, and
  identity vocabulary every other crate speaks.
- [verbatim-model-old](verbatim-model-old.md) — the old product's share
  of the model: its requests, tells, batches, process messages and
  reducer inputs, deleted with the old crates.
- [verbatim-window-classes](verbatim-window-classes.md) — NVDA's
  window-class rules that Core and the readers both apply.
- [verbatim-protocol](verbatim-protocol.md) — the messages between
  Verbatim's processes and their references.
- [verbatim-recording-line](verbatim-recording-line.md) — a recording's
  line format and the ids its lines name, beneath the protocol.
- [verbatim-windows-calls](verbatim-windows-calls.md) — the API traits at
  Verbatim's boundary with Windows and applications, recorded and replayed
  by construction, and the values their calls carry.
- [verbatim-i18n](verbatim-i18n.md) — Fluent localization (D10).
- [verbatim-config](verbatim-config.md) — settings schema and persistence.
- [verbatim-input](verbatim-input.md) — the pure gesture decision machine,
  key names, and gesture tables.
- [verbatim-input-windows](verbatim-input-windows.md) — the keyboard hook
  thread.
- [verbatim-text](verbatim-text.md) — text segmentation: characters,
  words, and sentences by Unicode's rules, and terminal cell widths.
- [verbatim-audio](verbatim-audio.md) — the mixer, the AudioDevice seam,
  and the silent device (D5, D17).
- [verbatim-audio-wasapi](verbatim-audio-wasapi.md) — the WASAPI device.
- [verbatim-speech](verbatim-speech.md) — priority lanes, synth threads,
  themes (D12), the settings host, and the synthesizer host protocol
  (D18).
- [verbatim-synth-onecore](verbatim-synth-onecore.md) — the OneCore driver.
- [verbatim-synth-espeak](verbatim-synth-espeak.md) — the eSpeak NG
  driver, built from the vendored source; the default synthesizer.
- [verbatim-synth-capture](verbatim-synth-capture.md) — the audio-free test
  synthesizer.
- [verbatim-process](verbatim-process.md) — contained child processes:
  kill-on-close jobs, inherited pipes, and per-launch child logs; unnamed
  overlapped pipes and a completion port; thread priorities; and what
  every end of Core's children shares: the message layer, the launch
  arguments, the held processes, a child's start and end, and the alarm.
- [verbatim-trace-waits](verbatim-trace-waits.md) — how long threads
  waited to run, from a WPR trace (`cargo xtask trace waits`).
- [verbatim-term-sim](verbatim-term-sim.md) — a simulated terminal for the
  tests, checked against the real console host and Windows Terminal.
- [verbatim-test-console](verbatim-test-console.md) — a console the tests
  start, for tests of a console window's provider process; a
  dev-dependency only.
- [verbatim-synth-hosted](verbatim-synth-hosted.md) — `HostedSynth`, the
  driver that runs a synthesizer in a host process (D18).
- [verbatim-synth-host](verbatim-synth-host.md) — `verbatim-synth-host.exe`,
  one synthesizer in its own process.
- [verbatim-core](verbatim-core.md) — the pure reducer, flight recorder,
  and dump format.
- [verbatim-core-rewrite](verbatim-core-rewrite.md) — the rewrite's Core: one
  queue of async jobs, its reducer, and the peers it asks.
- [verbatim-replay](verbatim-replay.md) — a dump replayed through the
  reducer, each input and its effects on one line (`cargo xtask replay`).
- [verbatim-recording](verbatim-recording.md) — the run recording, Verbatim's
  recording of its own runs: its format, stamps, recorder, loader, finalizing
  and the merged order sealing writes.
- [verbatim-recording-db](verbatim-recording-db.md) — the sealed recording,
  `recording.sqlite`: sealing a folder into it, and reading it back.
- [verbatim-scenario](verbatim-scenario.md) — the scenario file, the speech
  files beside it, and their checks.
- [verbatim-reader-rules](verbatim-reader-rules.md) — what both readers
  apply before reading: NVDA's class verdict, a dialog's own text, the
  numbering of their messages, and the text protocol's reader side.
- [verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md) — what
  the rewrite's readers share: the calls they make, the step executor, and the
  objects and messages of a reducer.
- [verbatim-outpost-logic-rewrite](verbatim-outpost-logic-rewrite.md) — the
  rewrite's reader of one application.
- [verbatim-listener-logic-rewrite](verbatim-listener-logic-rewrite.md) — the
  rewrite's reader of every application's events.
- [verbatim-live](verbatim-live.md) — the one door to Windows: the API
  traits over Windows, each process's start, and the readers' Windows
  `Platform` and the threads that make its calls.
- [verbatim-reader-windows](verbatim-reader-windows.md) — the rewrite's
  two reader binaries.
- [verbatim-core-shell](verbatim-core-shell.md) — the rewrite's Core
  process: Core's reducer stepped on Core's thread, and its children
  launched, held, read, written and ended.
- [verbatim-core-shell-logic](verbatim-core-shell-logic.md) — Core's
  shell's platform-neutral half: its window reads composed over raw ones,
  its inline work and checks, shared with the replay.
- [verbatim-guardian](verbatim-guardian.md) — the guardian: the single
  instance, Core started, judged, dumped and restarted in a generation
  job, and the end of the session.
- [verbatim-recorder](verbatim-recorder.md) — the recording process: a
  run recording's folder held, its video, and its logs finalized, sealed
  and joined once the guardian ends.
- [verbatim-scenario-replay](verbatim-scenario-replay.md) — a recording
  replayed to the rewrite's Core, listener and outposts, with no desktop.
- [verbatim-outpost-logic](verbatim-outpost-logic.md) — the outpost's
  reducer, a pure state machine.
- [verbatim-listener-logic](verbatim-listener-logic.md) — the focus
  listener's read scheduler, menu end's grace, foreground watch and focus
  vocabulary, pure.
- [verbatim-api-matrix](verbatim-api-matrix.md) — the real-API matrix's
  tests, one module per supported cell.
- [verbatim-faults](verbatim-faults.md) — fault points at the hand-offs
  whose failure paths the tests run; built only into tests.
- [verbatim-win32](verbatim-win32.md) — the local window and process
  queries more than one role makes.
- [verbatim-uia](verbatim-uia.md) — the UIA client stack.
- [verbatim-uia-rops](verbatim-uia-rops.md) — UIA remote operations:
  programs that run inside a provider's process, and the focus ancestry
  in one round trip.
- [verbatim-ia2](verbatim-ia2.md) — the MSAA/IA2 client stack.
- [verbatim-outpost](verbatim-outpost.md) — the per-application outpost
  process.
- [verbatim-listener](verbatim-listener.md) — the focus listener process
  (D13).
- [verbatim-supervisor](verbatim-supervisor.md) — Core's side of starting,
  watching and ending the outposts and the listener.
- [mockapp](mockapp.md) — scripted accessibility providers for
  cross-process tests.
- [verbatim-control](verbatim-control.md) — the control-plane protocol and
  server (D8).
- [verbatim-inspect](verbatim-inspect.md) — the CLI client for a running
  Verbatim.
- [verbatim-event-record](verbatim-event-record.md) — records what an
  application raises as JSON Lines, and prints a recording as sentences.
- [verbatim-agent](verbatim-agent.md) — the end-to-end suite's test agent and
  control tunnel.
- [verbatim-e2e](verbatim-e2e.md) — the end-to-end scenario registry.
- [verbatim-gui](verbatim-gui.md) — the wxWidgets GUI through a small C++ layer (D4).
- [verbatim-app](verbatim-app.md) — `verbatim.exe`: wiring it all together.

Two crates are stubs: `verbatim-ext` and `verbatim-ext-api`, the Wasm
extension host and its WIT contract, which the extensions phase builds.

`xtask`, the workspace automation, is described in the tooling guides:
`cargo xtask ci` in [setup](../../how-to/setup.md), `cargo xtask e2e` and
`cargo xtask park` in [the end-to-end guide](../../how-to/e2e.md), and
`cargo xtask nvda` in [the NVDA guide](../../how-to/nvda.md).
