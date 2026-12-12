# Verbatim's working documents

The documents under `docs/` are the project's working material, read by
the agents that build Verbatim and not published: the plans, the design
records of work still being designed or built, the ledger of deliberate
differences from NVDA and the notes on how NVDA works. Each document opens with its own status where
it has one; this index names what each holds.

The documentation meant for people is published from `books/`, one mdBook
each, arranged after the Diataxis framework: tutorials, how-to guides,
reference and explanation.

- [The Verbatim Development Guide](../books/dev/src/SUMMARY.md): the
  architecture and its decisions of record, the crate
  guides, the tooling guides, the testing standard, test coverage, the
  performance ledger, the faults in UI Automation, the glossary, the
  decision records, the explanations of finished designs and the Windows
  background explainers.
- [The Extensions Development Guide](../books/extensions/src/SUMMARY.md),
  the extension system as designed before the rewrite, rewritten in the
  extensions phase.
- [The User Guide](../books/user/src/SUMMARY.md), not written yet.

Once its work is built, a design record under `docs/design/` becomes two
published pages: an explanation of how the work functions today, under
`books/dev/src/explanation/design/`, and a numbered decision record under
`books/dev/src/reference/adr/`, with the problem, the options weighed and
the limits; the record under `docs/design/` is then deleted, because only
finished work is published. A published page names a document here by its full
GitHub address, since the site carries nothing from `docs/`
(`cargo xtask docs`, rule 5).

## Reading paths

**New to the project.** Read the repository `CLAUDE.md`, then
[Architecture](../books/dev/src/explanation/architecture.md) and
[the design principles in code](../books/dev/src/explanation/principles-in-code.md), keeping
[the glossary](../books/dev/src/reference/glossary.md) at hand for the
project's invented vocabulary. If Windows APIs are unfamiliar,
[the explainers](../books/dev/src/explanation/windows/readme.md) have a
reading order.

**Porting NVDA's behaviour.** Each phase file's checklist under
[the roadmap](roadmap.md) is the one record of which NVDA items are
ported; [the porting guide](porting/readme.md) says how each is written;
[docs/nvda](nvda/readme.md) documents how NVDA does it; and
[the parity ledger](parity/readme.md) holds only the deliberate
differences from NVDA, each pending until Dickson approves it.

**Building a feature.** [The roadmap](roadmap.md) and its phase files scope the work; the
crate you change has a guide in
[the crate guides](../books/dev/src/reference/crates/readme.md) that must
be kept current; the design records below,
[the decision records](../books/dev/src/reference/adr/readme.md) and
[the finished designs](../books/dev/src/explanation/design/readme.md)
hold the reasons behind the work;
[the UIA faults](../books/dev/src/reference/uia-bugs.md) say what UI
Automation gets wrong.

**Running and debugging things.**
[The tooling guides](../books/dev/src/how-to/readme.md) cover setup,
`verbatim-inspect`, `mockapp`, measuring, the end-to-end suite, NVDA
captures and troubleshooting.

## The documents here

- [Roadmap](roadmap.md) — the rewrite's pieces in order, one summary
  each, and the standing tracks; each piece's work is in its own file:
  [skeleton](roadmap/skeleton.md), [generated settings and gesture
  tables](roadmap/generated-tables.md), [speech
  reducer](roadmap/speech-reducer.md), [events and
  objects](roadmap/events-objects.md), [text, editing and native
  lists](roadmap/text.md), [focus and announcements](roadmap/focus.md),
  [keys and commands](roadmap/keys.md), [extension host and
  API](roadmap/extension-host.md), [review, navigation and
  say-all](roadmap/review.md), [synthesizers](roadmap/synthesizers.md),
  [Windows built-ins and global commands](roadmap/windows-builtins.md),
  [terminals](roadmap/terminals.md), [resilience and
  security](roadmap/resilience.md), [Verbatim's own windows and everyday
  settings](roadmap/own-windows.md), [IAccessible2 and the injection
  helper](roadmap/ia2-helper.md), [browse mode](roadmap/browse.md),
  [third-party built-ins](roadmap/third-party-builtins.md), [extension
  network and data](roadmap/extension-scope.md), [other browse
  documents](roadmap/browse-documents.md), [logging and support
  tools](roadmap/logging-tools.md), [speech text
  processing](roadmap/speech-text.md), [document
  formatting](roadmap/document-formatting.md), [configuration
  profiles](roadmap/profiles.md), [input help, gestures and
  localization](roadmap/input-help.md), [mouse and
  touch](roadmap/mouse-touch.md), [input composition and
  IME](roadmap/ime.md), [audio themes](roadmap/audio-themes.md),
  [installed copy and UIAccess](roadmap/installed-copy.md), [secure
  screens](roadmap/secure-screens.md), [Office: the second set and small
  applications](roadmap/office-second-set.md), [Office: Word and
  Outlook](roadmap/office-word-outlook.md), [Office: Excel, PowerPoint and
  LibreOffice](roadmap/office-excel.md), [Remote](roadmap/remote.md),
  [OCR](roadmap/ocr.md), [screen curtain and focus
  highlight](roadmap/curtain.md), [positional
  sound](roadmap/positional-sound.md), [maths](roadmap/maths.md), [Java
  Access Bridge](roadmap/java.md), [display
  model](roadmap/display-model.md), [extension
  console](roadmap/console.md), [Braille: core, HID braille and
  BRLTTY](roadmap/braille-core.md), [Braille: dedicated
  drivers](roadmap/braille-drivers.md) and
  [magnifier](roadmap/magnifier.md).
- [The porting guide](porting/readme.md) — how each NVDA pattern is
  written in the rewrite, read before porting any NVDA behaviour; its parts:
  [tracing NVDA and crossing a boundary](porting/research.md),
  [where NVDA's code goes](porting/map.md), [the state plan](porting/state.md),
  [mappings from NVDA's names](porting/mappings.md),
  the idioms for [waiting, timers, threads and events](porting/idioms-flow.md),
  [focus, output and extension points](porting/idioms-focus.md) and
  [state, caches, lifecycles and reads](porting/idioms-state.md),
  [asking the readers](porting/readers.md), [text](porting/text.md),
  [speech and phrases](porting/speech.md),
  [extensions and built-ins](porting/extensions.md),
  [tests, scenarios and recordings](porting/verification.md),
  [don't translate](porting/dont-translate.md),
  [markers and the per-item record](porting/markers.md),
  [the port list](porting/port-list/readme.md), every item of NVDA's source
  with its ruling, and
  [the regression cases to carry](porting/regressions/readme.md).
- [Parity ledger](parity/readme.md) — each deliberate difference from
  NVDA, with NVDA's speech beside Verbatim's, who decided it and its
  status.
- [docs/nvda](nvda/readme.md) — how NVDA implements its features, cited
  against the pinned source.
- [Known failing and flaky tests](flaky-tests.md) — each test known to fail,
  with its cause and the work that fixes it.
- [Experiments](../experiments/readme.md) — the experiments behind the
  UIA faults and the surveys behind design choices, one folder each.
- Design records of work still being designed or built:
  - [rewrite/design.md](design/rewrite/design.md) — the rewrite's design,
    holding every decision made for it: its goals and measures of success,
    its scope, the protocol, the records in each process, Core's queue, the
    readers as reducers, held views, the whole-run checks, the verification
    against NVDA, and the questions still open; with
    [rewrite/extensions-design.md](design/rewrite/extensions-design.md),
    the extensions design rewritten for it,
    [rewrite/scenarios.md](design/rewrite/scenarios.md), the scenario
    format and the real-API matrix,
    [rewrite/text-interface.md](design/rewrite/text-interface.md), the
    text interface over the batch's text steps,
    [rewrite/facts.md](design/rewrite/facts.md), the fact tables with
    their failing rows, and what they rest on,
    described in [rewrite/readme.md](design/rewrite/readme.md):
    [extensions first](design/rewrite/extensions-first.md) and
    [the extension API draft](design/rewrite/extension-api-additions.md).
  - [security-model.md](design/security-model.md) — the threat model
    (assets, trust boundaries, adversaries and classes of threat), the
    architectural mitigations for each class, the gaps in today's code,
    and a comparison with NVDA and other screen readers; published once
    Dickson has vetted it.
  - [containment.md](design/containment.md) — the skeleton phase: what a panic or a
    native crash ends in each process and thread, the GUI thread's
    rules, the hook's pass-through and the count of its removal, what judges a reader's threads and
    the containment scan.
  - [guardian.md](design/guardian.md) — the skeleton phase: the guardian process that
    restarts Core, Core's one panic path, the single instance, hang
    detection, dumps, the generations and how a dead Core's generation is
    ended before the next Core starts, the restart breaker and the timeouts.
  - [logging-latency.md](design/logging-latency.md) — the skeleton phase: one logging
    setup for every process, and the trace id and stage times that follow an
    announcement from its cause to its first audio frame.
  - [objects.md](design/objects.md) — Core's objects and navigator:
    the batch steps object navigation needs, the full tree and simple review,
    and the captures made before its build.
  - [protocol.md](design/protocol.md) — the skeleton phase: the messages between
    Core and the listener and outposts with no supervisor process, each child's
    states, programs named by their run, and how a child starts and ends.
  - [recording.md](design/recording.md) — the skeleton phase: Verbatim's
    recording of its own runs at two levels, the recording process that
    finalizes, seals and makes the video, and the replay over a recording.
  - [live-focus.md](design/live-focus.md) — the skeleton phase: live focus
    spoken, with acceptance, the last queued focus, the foreground object,
    focus speech, the presentable ancestors, out-of-turn input and the
    startup focus read, built over the jobs and pump design.
  - [failed-calls.md](design/failed-calls.md) — the skeleton phase: a failed
    call into an application decoded once at the Windows boundary and carried
    to Core with its reason, and the sweep of the protocol's misses.
  - [classic-edit.md](design/classic-edit.md) — the skeleton phase: classic
    edit text through window messages, NVDA's `EditTextInfo` for the caret,
    the line, words and characters in the harness's text box.
  - [settings-owner.md](design/settings-owner.md) — the skeleton phase: who
    writes `settings.toml`, reviewed once, its saver thread approved.
  - [shell-tray-and-sounds.md](design/shell-tray-and-sounds.md) — the skeleton
    phase: the new shell's start and exit sounds, and the tray icon and menu
    opened by Verbatim+V, holding Exit; reviewed once and fixed.
  - [jobs-and-pump.md](design/jobs-and-pump.md) — the skeleton phase: Core's
    jobs and queue as NVDA's pump, with the unsorted events and the pump
    job, `cx.drain`, `cx.sleep`, `cx.now`, `cx.queue_after` and
    `cx.run_ahead_after`, the caret wait run from Core, and the porting
    guide's update.
  - [lints-and-unsafe.md](design/lints-and-unsafe.md) — the skeleton phase: the
    panic-free lints, fallbacks removed by construction, unsafe code in
    wrapper crates, bounds on sizes applications control, terminal
    alignment and fuzzing.
  - [speech-reducer.md](design/speech-reducer.md) — the product phase: the speech
    reducer's handing on, stopping, resumption and endings, feeding the
    audio thread without waiting, synthesizer hosts, one path to change a
    speech setting, and what the audio side tells it.
  - [typed-protocol.md](design/typed-protocol.md) — the skeleton phase: the
    walk kinds replacing `Related`, `Ancestors` and `Descendants`, node
    references and tells typed by API and source, the listener's `WinEvent`
    handling ported from NVDA, and one type per concept across the rewrite.
  - [terminal-rebuild.md](design/terminal-rebuild.md) — the study for the
    product phase's terminal reader rebuilt on NVDA's loop, with Dickson's
    rulings on which terminal features it keeps.
