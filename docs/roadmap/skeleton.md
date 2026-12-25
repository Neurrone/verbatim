# Skeleton

A narrow slice that shows whether the rewrite meets its goals, and the foundation for everything else. Built: the processes and their transport, Core's queue and records, logging, the run recording and its replay, the scenario format, the real-API matrix, containment, the guardian, the lints and the porting tooling, proved on the prototype slice of a focus and a caret key. What remains is the foundations later phases rely on and the measure of the goals; the tests, checks and cleanup that no feature depends on are in the phases that own them and in [checks and cleanup](logging-tools.md#checks-and-cleanup).

## Rules that apply

- [The porting guide](../porting/readme.md) and [the state plan](../porting/state.md), before porting or shaping a record.
- [The rewrite's design](../../books/dev/src/reference/adr/0007-the-rewrite.md) and [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md).
- [ADR 0002](../../books/dev/src/reference/adr/0002-no-screen-reader-per-outpost.md), [ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md) and [ADR 0006](../../books/dev/src/reference/adr/0006-one-owner-per-fact.md), as ADR 0007 amends them.
- [The testing standard](../../books/dev/src/reference/testing.md), for every test.

## Designs

All written: [the text interface](../design/rewrite/text-interface.md), the code forms in [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), [the scenario format and the real-API matrix](../../books/dev/src/explanation/design/e2e.md), [the protocol](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md), [the typed protocol](../design/typed-protocol.md), [logging and latency](../../books/dev/src/reference/adr/0011-logging-and-latency.md), [the recording](../../books/dev/src/explanation/design/recording.md), [the settings owner](../design/settings-owner.md), [containment](../design/containment.md), [the crash trace](../design/trace.md), [the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md) and [lints and unsafe](../design/lints-and-unsafe.md).

Waiting for Dickson:

- Every new batch step (books/dev/src/reference/adr/0007-the-rewrite.md, "How Core asks the readers").
- The outcome-rule form where NVDA's outcomes depend on thread order, revisited with worked examples.

## Order of the remaining work

What remains is the foundations, under "The work" in their order: code preparation; keys, events, focus and waking; the common reads; text read with its controls and formatting; changes to common speech; recording the scenarios again; and the measure of the goals. Everything that changes what a recording holds comes before the scenarios are recorded, so that each is recorded once.

## The work

### Code preparation

- [x] UI Automation read shapes, the mapping only they used and their ci check deleted: every cached read is by property id (`crates/verbatim-uia/src/by_id.rs`), the event recorder's included.
- [x] The unused second WinEvent table deleted. `each_hooked_event_is_told_as_its_own_kind` holds the live table's 27 rows (`LISTENER_EVENTS`) as a literal list of ids and kinds.
- [x] Each API trait in `crates/verbatim-windows-calls/src/api.rs` declares its own handle types (`UiaApi` its element, range, cache request, walker, condition and text pattern; `MsaaApi` its MSAA and IAccessible2 objects; `ProcessApi`, `MenuApi` and `FilesApi` theirs), and the shared `Objects` trait is deleted, so a new object kind touches only that API's implementations. Built before the first IAccessible2 interface after `IAccessible2` itself.
- [x] Each event kind's fixed facts (the pump it asks for, its name to the acceptance rules, its job's kind) in one table in Core, `Facts` in `crates/verbatim-core-rewrite/src/machinery/kinds.rs`, and the per-kind test fixtures written by `event_kinds!`. A new WinEvent kind with no behaviour touches 6 Rust files instead of 9, and its row in `crates/verbatim-protocol/matrix.txt`.

- [x] What clears Core's Windows Error Reporting setting at its first start after a build: `CreateProcessW` in Core, for a few milliseconds, as it starts a program file Windows has not started before ([`error_reporting`](../../crates/verbatim-process/src/error_reporting.rs)). A crash in that time could be taken from the guardian. The product stays as it is; the guardian's tests that read the setting wait until Core has started its listener, its first outpost and its synthesizer's host (Dickson, 2026-12-25).

### Keys, events, focus and waking

- [x] Core takes keys and events in the order they arrived, each a packet of its own on Core's port ([ADR 0010](../../books/dev/src/reference/adr/0010-the-guardian.md), "Limits", says which keys are lost).
- [x] A job queues an event as NVDA's `queueEvent` does (`nvda/source/eventHandler.py:48`), at the back of Core's queue as an event of its kind on its object, a queued focus as the last queued focus, run by the focus job; and it can ask whether an event of a kind waits on an object, as `isPendingEvents(name, obj)` (`nvda/source/eventHandler.py:90`). These two queue operations, and no others, are approved (Dickson, 2026-12-25). [The porting guide](../porting/idioms-focus.md) says how a feature uses them; the native lists and text areas are the first to.
- [ ] Threads that wake late while other processors are idle. In 19 scheduling traces of 2026-12-25, Windows often used one to five of the test machine's twelve processors, and a woken thread queued on those behind other threads while the rest stayed idle. That the idle ones were parked is inferred, from the Balanced power plan and the parking counter; the traces do not show it. Verbatim's threads of normal priority waited up to 84 ms in `alt_menu_in_notepad`, an outpost's worker 69 ms, always with at least one processor idle, and the raised ones, Core's, speech's and the hook's, at most 7 ms. The committed recording of `sounds_in_notepads_dialog` has two reads that started 41 and 55 ms late on an outpost's normal-priority worker. Not explained: in two recordings Core's or speech's raised thread ran 25 to 111 ms late, so an Escape silenced speech 111 ms late, and no trace caught one. Left to decide: whether the outposts' workers are raised, measured first, since raising the threads that compute made typed echoes slower on 2026-10-13. That parking is the cause stays a suspicion, and the power plan is never changed. To do, in this order (Dickson, 2026-12-25): check which [quality of service level](https://learn.microsoft.com/en-us/windows/win32/procthread/quality-of-service) Windows gives Verbatim's threads, on mains and on battery, since an outpost has no visible window; if it is low, try opting out only the threads that handle keys, focus and speech, by `ThreadPowerThrottling` with execution speed off; and measure delay and power together on a laptop on battery, the figures going to Dickson before anything is kept.
- [x] The focus is committed before an entered dialog's text is read, so the old speech stops, and keys are judged by the new focus, while the text is read. Each text is read as its dialog is said (`crates/verbatim-core-rewrite/src/machinery/focus.rs`), as NVDA does (`doPreGainFocus`, `nvda/source/eventHandler.py`), and the focus is also said when only a text fails.
- [x] The cells of the real-API matrix that this phase's focus, its ancestors and a dialog's text already read (`crates/verbatim-protocol/matrix.txt`): `step ReadRange` by calls, and the shortcuts, position, set size, level, class name, automation id, child count and system menu, each with its case against mockapp. One is left, whether a UI Automation element is content, with the common reads below, since its case shows a wrong value.

### The common reads

- [ ] The common reads: what every focus, ancestor and caret is asked, read in one landing, so that a later feature finds what it needs already read and recorded. Each value travels to Core, through the property table and Core's read sets, and Core ignores one nothing uses yet. The list below is approved (Dickson, 2026-12-25). Two parts of it are left, and the rest is built: the text attributes, which come with the text read below, since no step answers them and their time is measured with it; and the requests Core makes only when a rule names the fact, which come with the matching of rules:
  - The objects' read set for UI Automation: the states NVDA reads and Verbatim does not, can select multiple, annotation types for "has comment", and is being dragged (`nvda/source/NVDAObjects/UIA/__init__.py:1984`), all read, and none spoken yet; the read-only state of a document whose Value pattern gives none (`nvda/source/NVDAObjects/UIA/__init__.py:2105`), read, and said of an edit field as NVDA says it; what choosing an object's class needs, the framework id and the provider description, and on ancestors also the class name and automation id (`nvda/source/NVDAObjects/UIA/__init__.py:1221`), and a table cell's row, column and spans (`nvda/source/NVDAObjects/UIA/__init__.py:2246`), a span the cell does not give being one (`CellSpan`), which nothing speaks yet: all read, of the focus and its ancestors, the framework id, the provider description and the control type with every event but the caret's and the text's too.
  - The desktop-wide UI Automation registrations NVDA makes (`nvda/source/UIAHandler/__init__.py:241` and 258), and the smaller additions to what is cached with an event. All are registered, told to Core and spoken by nothing yet: range value, notification, live region changed, tooltip opened, system alert, layout invalidated, added to and removed from a selection, active text position changed, drag started, cancelled and completed, drag effect and drop target effect. `the_desktops_registrations_are_nvdas` (`crates/verbatim-reader-rules-rewrite/src/registration/tests.rs`) holds the list. The listener drops two by the control's cached role: a range value of anything but a progress bar, since a scroll bar raises it too and a followed element's comes by its own registration, and a terminal's notifications, since Windows Terminal raises about 260 for a listing of 5,000 lines. Active text position is told without its text range, which no other process can use; how it crosses is designed with browse mode. Windows' own progress bar control raises no range value, so it is heard by its WinEvents. What is cached with each event is one fixed list, the same for every kind but the caret's and the text's (`UIA_CACHED`), to which a range value adds whether its control is off screen and a followed control's change whether its value says it is read-only, and which no extension grows as it loads, because a registration is a recorded call and a changed one fails every recording. It holds the facts extensions' rules match on, the framework id and an opened window's automation id among them, and an MSAA focus's read can answer whether its window has its thread's keyboard focus. A followed element's item status is told too. A notification's check runs ahead of a focus raised after it, and does not delay it by more than a few milliseconds: Windows Terminal answers no call for about 60 to 120 ms as it opens its command palette, with or without notifications, and the first call made then waits, whichever event it is for. In ten openings a side right after a listing of 5,000 lines, speech followed the end of that wait by a median of 16 ms without notifications and 19 ms with them, and followed the focus's event by 92 to 132 ms without and 96 to 140 ms with. No focus in File Explorer was delayed past 20 ms by any of these events.
  - Not built: the text attributes NVDA reads by default at the focus and the caret: links, styles for headings, and annotation types (`nvda/source/NVDAObjects/UIA/__init__.py:297`).
  - IAccessible2's basic reads of an object that has it: role, states, attributes, group position and unique id (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 1046, 1083, 1447, 1781 and 2273). Read, of the focus and its ancestors, the role and states of a focus before it is accepted too; an object without it is asked nothing more. Its paragraphs, sections, headings and other roles are what NVDA takes them for, and its states are said as NVDA says them. The states its attributes tell (draggable, drop target, sorted) are not made of them yet ([focus announcement](../parity/focus-announcement.md), "The states a page's attributes tell"). They add 13 calls to a focus with its ancestors at the median, 1.9 ms in Firefox and 1.4 ms in Chrome, measured on 2026-12-25 over 24 and 19 focuses in a debug build.
  - What tells controls apart in rules for corrections, whatever the application (Dickson, 2026-12-24): the UI Automation class name with a followed control's changes, since WPF's text view reports a changed name and state every second and only its class tells it apart (`nvda/source/NVDAObjects/UIA/__init__.py:2841`); a window's control id, which Windows answers; and the class of a control's parent window, for Explorer's address bar and Excel. The last two are read: the control id with every window an event names and every focus and ancestor, the parent window's class with every focus and ancestor too.
  - Asked only when a rule names them (Dickson, 2026-12-24): whether something inside an object has the focus, whether a focus's window has its thread's keyboard focus, and which child a control names as focused or selected. The readers answer all three of an MSAA object: `PropertyId::FocusInside` and `WindowFocused` in any read, and the child as `Relation::Names` in a `PathFrom` step. Nothing in Core asks for them yet. What is left comes with the matching of rules: Core adds each to a request it already makes, for the controls whose other facts match the rule ([the rules of extensions](../design/extension-rules.md), "Refusing a focus"), and checks that a named child is a child of the control and says it is focused or selected. The child a UI Automation element names as selected is not read.
- [x] A missing text, an empty one and a control that no longer answers told apart by the readers, since a rule matches each differently ([the rules of extensions](../design/extension-rules.md), "Missing, empty and unreadable"). A UI Automation text but the value is never missing, and MSAA's is when the object answers no string or one of only spaces. What Core speaks takes an empty text as a missing one (`Presented::read`, `crates/verbatim-core-rewrite/src/features/announcement.rs`).
- [x] Whether a UI Automation element is content, read as NVDA reads it: a provider that does not say leaves UI Automation's default, that it is both a control and content, which `cachedIsContentElement` and `cachedIsControlElement` answer (`_get_presentationType`, `nvda/source/NVDAObjects/UIA/__init__.py:2121`), so such an ancestor is said with the focus.
- [x] Search suggestions, and the items of a context menu, are corrected in Core, by their parent's automation id (`objects/uia.rs`, `crates/verbatim-core-rewrite/src`): the focus and its ancestors have it from the next control up in the focus ancestry, an event's control outside it from a step to its parent in the read of the event, and a dialog's child from the walk of the dialog's text. A control outside the ancestry whose event tells its new value itself is not read, so it keeps its own role. The reader answers an element's own role and states, with no call of its parent, so an element gone after its cache was filled is still said. The reader no longer reads it for the task switcher's items, whose class (`MultitaskingViewFrameListItem`, `nvda/source/appModules/explorer.py:39`) is not ported yet and has it from the ancestry too.
- [ ] One way in Core to read any object as it is presented, its corrections for its kind of control applied, those that read another object among them, as NVDA's overlay classes do (`Groupbox.description`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2376`). Built (`crates/verbatim-core-rewrite/src/machinery/object.rs`): a focus, its ancestors and the control of an event that Core reads are all read, chosen a kind and corrected there, with one request, and more only for a kind whose correction reads, a dialog without a description today. An MSAA event's object is read so too. One part is left. An event that carries its own new value is presented from that value with no read, so Core does not name Verbatim's own menu again after a told change of its name, nor read a dialog's text again after its description is told empty, where NVDA does both.
- [x] A control's kind chosen in one place from enough facts: `behaviours::of` (`crates/verbatim-core-rewrite/src/objects/behaviours.rs`) chooses every kind from a `ClassRead`, which holds the class name, automation id and framework beside the window's class and the role, whether the control was read as the focus, as an ancestor or for an event, or told of with values. Whether an element is a Word document, which its caret target needs before the focus is accepted, is judged there too.
- [x] The object behind an MSAA event can be read, as a UI Automation event's can: `uncorrected` (`crates/verbatim-core-rewrite/src/machinery/object.rs`) asks the event's program for the object its ids name, with one request each time, since no reader keeps it. Which of these events are about the focus or an ancestor of it is judged by the change on a focused classic control below.
- [x] A dialog's text is read the same way for MSAA and UI Automation, as NVDA's `makeTextInfo` is on either: `machinery/object/dialogs.rs` asks `ReadRange` of a plain MSAA object too, which answers for a classic edit control. An IAccessible2 object's text and a rich edit control's have no step to read them yet, so an edit field of either gives its value.
- [ ] The roles of NVDA's list that Verbatim lacked, as part of the objects pack. `Role` (`crates/verbatim-model/src/tree.rs`) has the 136 that [the rules of extensions](../design/extension-rules.md) list, of NVDA's 156 (`nvda/source/controlTypes/role.py`), each with NVDA's English word, of which MSAA's readers answer those IAccessible2 has a role for. What is left is each other reader's mapping to the newest, which changes what users hear, so it comes with the features that need them, [text with controls and formatting](text.md#text-with-controls-and-formatting) first. The other 20 stay out (Dickson, 2026-12-25), since every role in the model is a name rule files can use: 12 name a text's formatting, and no control has them; six are the headings by level, one is a table's header group, and one is a second "menu".

### Text read with its controls and formatting

The representation is designed first, then this read is built. What is spoken from it, tables, selection and lists stay in [text, editing and native lists](text.md#text-with-controls-and-formatting).

- [ ] Text read together with its controls and formatting, a sequence of texts and the starts, ends and changes of fields (`getTextWithFields`, `nvda/source/textInfos/__init__.py:449`). [Its design](../design/rewrite/text-with-formatting.md) is approved (Dickson, 2026-12-25): a request of its own, `ReadTextWithFormatting`, asked of UI Automation alone, with `ReadRangeWithFormatting` added in browse mode; its answer one flat list of text and controls, which code and extensions can walk as a tree; asked at the caret and the focus from the start, by a remote program that resumes where it stopped. It and the common reads stay off main until both are done, then are recorded and landed together, and the time it adds to a caret key goes to Dickson before anything is recorded.

### Changes to common speech

- [x] A change on a focused classic (MSAA) control, or a change of states of one of its ancestors, is spoken from its WinEvent (`Focus::named_by`, `crates/verbatim-core-rewrite/src/machinery/focus/record/named.rs`); a change of any other object costs no call. Its unit tests are in `src/tests/classic.rs`.
- [ ] A recording of a user changing classic controls in File Explorer Options: its combo box, radio buttons, check boxes and tree view (Dickson, 2026-12-25). Verbatim is heard there first and compared with NVDA, which says "not checked" as a check box is cleared, "collapsed", then "expanded" and "21 items" of a tree view's group, and a tree view item's new name alone as Space changes it. The states of a tree view item's own check box and its count of items when it opens are then shown by it, and the tree view tests in `src/tests/behaviours.rs` and `src/tests/commands.rs` are checked against its events.

### Recording the scenarios again

Every scenario with a recording is recorded again, once, after the last foundation above that changes what a recording holds.

- [ ] Nineteen older scenarios give way to these ten, each deleted once Dickson approves what covers it. Built and passing three times each against its snapshot. Later work extends one of them before it adds another:
  - `text_box_keys`: caret keys, the text's end, capitals, a pause and a long line. It has no step that brings the box to the front, since no other window that runs on GitHub's runner can be in front of it; `core_crashes` and `verbatim_menu_exit` have the box announced there.
  - `explorer_items`, ending at "Inner 1 of 4". It opens no folder, because File Explorer gives its loading text, "Working on it...", the focus for a moment at each folder load, and whether a reader says it is chance. It runs on GitHub once it passes there repeatedly.
  - `windows_in_turn`: File Explorer to the front, the text box to the front, then Down and a close in the middle of a line.
  - `notepad_keys`, on a developer's machine alone: caret keys, the Alt menu and the Open dialog.
  - `readers_crash`, over File Explorer and a text box: the listener, moves nobody hears with Right after one, the listener again, then Right, the outposts, then Right, and Core with File Explorer in front, whose title its new run says again.
  - `core_crashes`, over a text box: a crash and a panic in the keyboard hook, then Down.
  - `verbatim_menu_exit`: an exit through the Verbatim menu.
  - `quit_with_the_verbatim_menu_open`.
  - `theme_sounds`, over File Explorer, a text box whose first line is empty and Notepad's Open dialog.
  - `trace_dump`, over a text box. It keeps no recording: each run replays its own dump.
- [x] A scenario expecting silence after a key waits for evidence that its effects are raised. Only `hang_at_focus` expects it: its program is held still, so nothing is raised. Its next step, Notepad brought forward, says nothing either: the hung program's focus was dropped, so Notepad's is a repeat of the last queued one, as in NVDA.
- [x] Each moved scenario checked for timing races, fixed by waiting for evidence.
- [x] One startup and exit scenario, `verbatim_menu_exit`, the only place startup speech is asserted.
- [x] The startup assertion removed from every other scenario.
- [x] `cargo xtask e2e --keep-recording` takes several scenarios, and `--failing-replay` adds every scenario whose recording fails its replay.
- [ ] Every scenario replayed on every push and run live on Dickson's machine (Dickson, 2026-12-23).

### The measure of the goals

The two worked examples use foundations above where they fit.

- [ ] The measure of a change: the crates and modules it touches outside its feature, and its spread against NVDA's files for the same behaviour; files are not counted, since the 1,000-line split raises file counts.
- [ ] The two worked examples, a UI Automation toggle button's pressed state and the focus's new name, built and measured against the 2-times target.
- [x] An experiment that times a call into a sandboxed Wasm guest and back, without Core. On 2026-12-24 a call at a key's pace took about 0.13 ms at the median, idle or busy, where [the extensions design](../design/extensions.md) assumed 1 to 1.5 ms; three reads answered at once made it about 0.3 ms. A real read adds the outpost's time, which was not measured, and the guest was written by hand, not in Rust. Starting a host took about 11 ms, so hosts start before an event needs them.

## What is built

- [x] `cargo xtask ci` passing on the pinned toolchain (`rust-toolchain.toml`). Built: bb2bfaa35.

### Shells and protocol

- [x] Transport: first-in, first-out pipes, the listener's coalescing, liveness by any message. Built: 13642c7f6.
- [x] The Windows `Platform` with its text adapter. Built: 13642c7f6.
- [x] Reader reducers and workers holding no state on threads, generic over `Platform`. Built: e3eb455fa.
- [x] The listener walks a kept element's ancestors by plain calls. Built: 13642c7f6.
- [x] A followed element's events judged by NVDA's window (`docs/parity/backends.md`). Built: 7564454eb.
- The changes of [the protocol](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md):
 - [x] Changes 1 to 4, 5 but its hook view part, 6 to 10, 12, 13, 15, 17 and 19. Built: listed in 4a33ceb56.
 - [x] Change 18, the guardian ending a dead Core's generation first. Built: 10a0a53b3.
 - [x] Change 20, `Worked`, `Spent` and each entry's `Cause`. Built: eb9aab1b7.
 - [x] Change 16's rest: `Cached`, so a tell's cached values are parsed once, and `SpeechMark` in `SpeechProgress`. Built (Claude, 2026-12-17).
 - [x] Change 5's hook view integrity, `InFront::App` without `integrity`, and a foreground asking for its owner's outpost. Built: 7994c040f.
- [x] The keyboard hook and `verbatim-speech` wired into the shells, with the window-reading rules and key tests as unit tests. Built: 74aeedce2.
- [x] The start and exit sounds from the new shell. Built with the shell.
- [x] The tests' rework: reader rules as pure functions, reducers tested by their messages, rigs failing on anything unchecked. Built: 414836f9d and d36d5c0a0.
- [x] The control plane in the new Core, protocol version 6, with `DumpTree` (`Owner::Control`). Built: 82b9b6464 and fd40307dd.
- [x] The walk kinds in place of `Related`, `Ancestors` and `Descendants`, built in [the typed protocol](../design/typed-protocol.md)'s three parts.
 - [x] Part 1, within the protocol split below.
 - [x] Part 2: typed references, subjects, read sets and tells; program exits watched by Core's shell; the old reader rules carried with tests.
 - [x] Part 3: the walk kinds' first build: paths, ancestors, subtrees and the elements a UI Automation element controls, a subtree resumable at its cap, with the dialog's text (site 4). The kinds and sites it leaves are built by the roadmap items the design names (section 6).
 - [x] The dialog text walk uncapped, ended at 100 levels, with rules U2 and U3 of the security model and the dialog's parity entry updated.
- [x] The protocol split into `verbatim-protocol` and typed protocol part 1. Built: dfaa6fc6a, 742e1b619, 52db4a15b, 12b92c828, 4d1d3ee48, d3fdbc2c8, a4ced3e25 and 6c52a5be4.
 - [x] The control protocol on the protocol crate's types, not its own `FocusEntry` and `ServedBy`, with its serialized form pinned by a test. Built (Claude, 2026-12-18).
 - [x] The focus report's ancestors without their values, read through `DumpTree` instead, and its `line` key renamed `ancestry`. Built (Claude, 2026-12-18).
 - [x] A reference only Core holds, parsed once from the wire's form ([`peer/reference.rs`](../../crates/verbatim-protocol/src/peer/reference.rs)). Built (Claude, 2026-12-16).
- [x] The layout's first moves: `verbatim-windows-calls`, Core's features as NVDA's objects, one tree-view rule, WinEvent table and `OBJID` module. Built (Claude, 2026-12-12).
- [x] The model reduced to names only, with `verbatim-window-classes`. Built: f96037bf6.
- [x] Core in four folders, `features/`, `machinery/`, `objects/` and `handlers/`, with `docs/porting/map.md` updated. Built (Claude, 2026-12-15).
- [x] Retiering: `verbatim-input` and `verbatim-speech` to the logic tier, and the model's theme types into `verbatim-config` (`crates/verbatim-config/src/theme.rs`). Built (Claude, 2026-12-16).
- [x] Each Rust file under `crates/` and `xtask/` at most 1,000 lines, tests included, checked in `cargo xtask ci` with listed exceptions.
- [x] The word "line" kept for text and for recording and log files, after that split: the key line renamed unsent keys (`UnsentKeys`), the focus line focus ancestry, and the job queue's `line()` `waiting()`, in code, documents and the glossary.
- [x] `cargo xtask map`: each module of the new crates with its line count and first doc line, printed on demand. Built (Claude, 2026-12-16).
- [x] The control plane's event stream with `Frame::Event` for queue entries, so measurement can return on the rewrite. Built (Claude, 2026-12-18).
- [x] The harness's environment variables parsed once in Core's shell (`crates/verbatim-core-shell/src/harness.rs`); the recording process records the audio. Built: 82b9b6464.
- [x] A failed call says why: `CallError::Failed` decoded once at the platform's boundary, and property reads as `Result<Option<T>, E>`. Built: 9bb8d1bbd.
- [x] The old app's thread priorities matched, through `prioritize_role`. Built: 1066abc81, 6b53961bf, b37d6c7ae and e60ae4659.
- [x] The tray icon and Verbatim's menu with Exit, opened by Verbatim+V, with the control plane's `OpenMenu`. Built with the shell.
- [x] Decide whether the ownership check gets a pure-owner rule over the rewrite's reducers: dropped, since the determinism rule covers them.

### Logging and latency

- [x] Logging and latency ([its design](../../books/dev/src/reference/adr/0011-logging-and-latency.md)), with the fourteen new latency stages in control protocol version 8 and `Latency` answered by the control connection's own thread. Built (Claude, 2026-12-18).
 - [x] Logging on `tracing-appender`, with one file for the guardian, Core and the recording process; a run whose logs lost lines or were not closed fails end to end (sections 3.3, 3.4 and 3.6). Built (Claude, 2026-12-17).
 - [x] The trace in spans (section 3.7). Built (Claude, 2026-12-17).
 - [x] One trace id from the input's first process: `Tell` carries the reader's trace and Core adopts it (section 3.7). Built (Claude, 2026-12-17).

### Recording and replay

Every item is built. A later change to what a recording holds records the scenarios again, once, after its last change; the next is the foundations' ([recording the scenarios again](#recording-the-scenarios-again)).

- [x] The recording's format, loader, finalizing and sealing into `recording.sqlite`. Built: c796cf73c.
- [x] The writers in each process and the recording process, `verbatim-recorder`, with the video level. Built: 3b9e3b437 through 8c2165f1b.
- [x] The readers' exit codes recorded at a quit. Built on the replay branch (Claude, 2026-12-11).
- [x] Raw calls recorded and replayed through the API traits; the capture and world server deleted. Built: f7fdb70ab, eab3bc553 and 1fadc01fb.
- [x] NVDA's tooling reshaped: NVDA runs twice alone for `nvda.txt`. Built on the replay branch (Claude, 2026-12-11).
- [x] The replay runner's tests, each check shown failing on a broken recording (`crates/verbatim-scenario-replay/tests/broken.rs`).
- [x] The replay simplified (Dickson, 2026-12-22): nothing the recording holds is worked out by the replay. Built: 6afffc42b, e1c704ff8, b037ff9af, 7b62f4df8, 38883f19b.
 - [x] Each process is judged by its own log. A receiver takes what its log says it took, in the replayed sender's version if there is one.
 - [x] A thread's replay stops at its last recorded line, with a note ([one route for every input](../design/replay-by-types.md), "Where a thread's log ends"). The cases still open are listed in that page, under "Where each thread's log ends, and every line used".
- [x] What a body shared by the live run and the replay takes and gives is recorded (4751d5328, 000c5e421, 741a24e53): it takes only a recorded or replayed API, Core's shell's neutral half is held to the determinism rule, and a child's launch, its end and the keyboard hook's view are held against their lines ([one route for every input](../design/replay-by-types.md), "Routes and delivery"). Left out: the lines after a failure, and which sound played.
- [x] Complete recordings ([its design](../design/complete-recordings.md)): whatever the replay needs and does not compute is read from one named line (Dickson, 2026-12-22). Each step lands alone, in this order:
 - [x] Core's exit and the callbacks' hand-offs, with no format change.
 - [x] The format, all its changes together (badfd7e9e, 90b38d0b6).
 - [x] The cursor, the only way from the replay's answers to a line.
 - [x] The removal test, which takes each line out of a real run.
- [x] Recording by copying the ring ([how it works](../../books/dev/src/explanation/design/copying-the-ring.md)): lines are written only to the ring, and a background thread copies it to files (Dickson, 2026-12-22). In this order:
 - [x] The copier, its file, the rest a parent saves, and the loader for both. Built: dc81beb85.
 - [x] The measurements of what the copier leaves uncopied, with that step's copier in a release build ([the figures](../../books/dev/src/explanation/design/copying-the-ring.md), "The copier").
 - [x] Every `--record` run uses it. Built: a8f6fb53e through 112527ce2.
 - [x] A recording that begins mid-run, on the spans of complete recordings: what a process copies, its loading and its replay. The request comes with Core's states.
 - [x] A recording that ends while its processes run on: how each log says that it ended there, the recording process's event for it, and its sealing.
 - [x] The guardian's pipe to Core and its states: a recording starts and stops as Core asks on the pipe.
 - [x] Core's states, the readers' two messages, and the control requests `StartRecording` and `StopRecording`.
 - [x] The speech of a recording's start, stop and early end.
   - Stopping is for Claude's own use, the end-to-end runner's among it (2026-12-21).
   - Verbatim speaks at every start and stop of a recording, by the control plane, the GUI or a command (2026-12-21).
   - It says "Recording stopped" where a recording ends early: its copier ended, its ring overran it, or a line was lost in Core.
   - The real-use loop: adopted as the trace's rulings already make it, the trace on by default, a recording started by Dickson when he chooses, and a dump or recording becoming a test only when committed with a fix; nothing more is built for it (2026-12-21).
 - [x] The sound tap turned on and off while the audio thread runs, and with it the video of a recording asked for while Verbatim runs.
- [x] The replay over Verbatim's recordings: `Platform` over `Replayed`, which answers each typed call from the recording (eab3bc553), and `cargo xtask ci` replays every committed recording on each host. Of the 20 scenarios that are to have one, 14 do (2026-12-23), and `crates/verbatim-scenario-replay/awaiting-recording.txt` lists the 6 that need a feature, with why each waits. `dump_in_notepad` is checked by its dump and has none.
 - [x] A crashed child's call stacks saved by Core, by the code the guardian saves Core's with ([its design](../design/crash-dumps.md); 2026-12-21), before any recording is made, its steps in this order:
  - [x] Why a child is ended: one Core has no use for leaves no dump.
  - [x] The crash record, link, filter and snapshot moved to `verbatim_process::crash`, for the guardian and Core alike.
  - [x] A recording's extra files (a crash's dump, the video) lie beside its `.sqlite`, listed in it with what each is, so that the folder can be shared whole; they do not count towards the 2 dumps kept (Dickson, 2026-12-21).
  - [x] One dump writer, one name and one count of 2 for every dump.
  - [x] The readers' crash link, and Core's snapshot of a crashed or hung one.
 - [x] A recording of a crash replays ([its design](../design/replay-by-types.md), "A recording of a crash"): one whose reader ended, and one whose Core restarted, which replays as a whole (Dickson, 2026-12-21).
 - [x] One scenario recorded at the `video` level, checked to hold audible speech and a working video, and committed in the `demos` folder under the videos folder for Dickson to watch and hear (2026-12-21): `videos/demos/switching-windows.mp4`, which `videos/readme.md` describes. It goes through Git LFS, as `.gitattributes` has it for `videos/**/*.mp4`.
 - [x] Held keys, cut speech and caret waits replayed. None needs a lifecycle of its own: holding a key lives in Core's reducer, which the replay runs, its limit is Core's timer, and a caret wait is reducer state, timers and reads, all recorded. Cut speech is replayed by [the speech reducer](speech-reducer.md) itself, which the replay runs. `crates/verbatim-scenario-replay/tests/broken.rs` alters a line of each, in `notepad_caret`'s recording (held keys and caret waits) and `dialog_in_notepad`'s (cut speech), and the replay notices each (2026-12-23).
 - [x] The leak check (`crates/verbatim-scenario-replay/src/leaks.rs`) and the check that a replay is repeatable (`crates/verbatim-scenario-replay/src/checks.rs`).
 - [x] The runner's markers written to their own file and merged in sealing ([the recording](../../books/dev/src/explanation/design/recording.md), "The runner's markers"): the runner marks each step in `markers.jsonl` in the recording's folder before the step's input is sent, with the raw performance counter, which is system-wide, and sealing puts it on Verbatim's clock by the header's offset and frequency, so no control request is added for markers. Built (2026-12-22).
 - [x] `Bench::result`'s answered-once check tested or removed: removed with the other helpers of the readers' bench that nothing called.
 - [x] A callback delivered inside the call that registers its handler is replayed inside that call. Built (Claude, 2026-12-20). UI Automation calls the listener's focus handler while `AddFocusChangedEventHandler` is still running on the registering thread (recording: the call's `typed` line, then the callback's `delivered` and its send, then the call's `returned`); the replay starts a turn at every `delivered` line (`begins_turn`, `crates/verbatim-scenario-replay/src/recording.rs`), cutting the registration's turn, so later registrations answer `Missed` and their handlers' callbacks never run. Seen in `text_box_caret`'s replay (2026-12-19), with every hand-off's trace id off by the skipped callbacks; it likely breaks every listener replay.
 - [x] A callback's trace number is written in its `delivered` line. Built (Claude, 2026-12-20): the live sink takes the number from its reader's one count as the platform enters it, before the line is written, and the replay gives each callback its line's number, so two callbacks entering together on two threads no longer replay with each other's numbers.
- [x] A recording never has a gap: no recording may have hidden gaps (Dickson, 2026-12-19). No writer waits for room: a ring full of lines not yet copied ends its process's log, which says why ([copying the ring to files](../../books/dev/src/explanation/design/copying-the-ring.md), "The copier"; Dickson, 2026-12-22). Large text answers and Core's start-up stores are copied with the ring by the one background thread. The SHA-256 of what is stored apart from the lines stays on the thread that stores it (Dickson, 2026-12-23): large text is in the lines, so only the few small files that Verbatim loads get one, and moving it would change the format.
 - [x] No loss is hidden: a record the keyboard hook's or the audio thread's ring drops, and any other loss, ends a recording's log at the `gap` that counts it, which is `cut` there, and the hook wakes Core when its records' ring is half full. Built (Claude, 2026-12-22).
- [x] The cost of recording per event at the worst case, measured on a flood of window titles and on a page of 300 changing controls ([the figures](../../books/dev/src/reference/performance/core.md), "A line of a process's log").
- [x] The crash trace ([its design](../design/trace.md)), its steps in this order:
 - [x] The ring: each process's trace ring, its panic slots and the dump loader over an unwrapped window ([the design](../design/trace.md), "1. Rings"). Built: a4ccde677 through f0bed969b.
 - [x] Every process traced: a section per Core and per reader, created by its parent ([the design](../design/trace.md), "1. Rings"). Built: 2b7b274b7 through 18c180406.
 - [x] Dumps: on `DumpRecorder`, at a reader's defect end or a hung one's, and beside the guardian's dump of Core ([the design](../design/trace.md), "4. Dumps"). Built: d9cd89867 through da8174cb7.
 - [x] A crashed reader's trace window, written by a short-lived thread of Core's shell at its exit parsed `ChildEnd::Crashed` ([containment](../design/containment.md), section 1.2); the native crash with no Windows Error Reporting entry is built, under "Containment, the guardian, lints and unsafe". Built: d9cd89867 through da8174cb7.
 - [x] The panicking input written beside the dump ([the design](../design/trace.md), "4. Dumps"). Built: d9cd89867 through da8174cb7.
 - [x] Core's state refactor: one root, ready to be saved ([the design](../design/trace.md), "2. Core's state: one root"). Built: 503b498b2 through 2f59a08c1.
 - [x] Core's records saved through the `saved` module ([the design](../design/trace.md), "2. Core's state: one root"). Built: 13f53d416 through 69160bcef.
 - [x] Core's checkpoints written ([the design](../design/trace.md), "3. Checkpoints"). Built: 57fd44ad4 and 4966bedb7.
 - [x] Core replayed from a checkpoint ([the design](../design/trace.md), "Start points and the one rule"). Built: d81a220fb through 9b3d44d33.
 - [x] The readers' checkpoints written ([the design](../design/trace.md), "3. Checkpoints"). Built: 403ee3c3c through e2a761de5.
   - [x] How often a reader checkpoints in `fast_keys_in_notepad`, measured in a desktop run: never, in its 6 seconds ([the design](../design/trace.md), "6. Cost").
 - [x] The readers replayed from a checkpoint ([the design](../design/trace.md), "Start points and the one rule"). Built: 423b9f3df through 51b664853.
 - [x] One route for every input, live and replayed ([its design](../design/replay-by-types.md); Dickson, 2026-12-21), its steps in this order:
  - [x] Lines name objects. Built: 82321596b through 43a379dda.
  - [x] Core's turn.
  - [x] The readers' roots on the turn.
  - [x] Core's items and effects, one body each.
  - [x] A worker's job and a registration item, one body each.
  - [x] Where each thread's log ends, and every line used. Built: its last part, the exact replay of a new recording, is the keep check of "Keeping a recording" (Claude, 2026-12-22).
  - [x] Routes and delivery.
 - [x] The end-to-end harness collecting the dumps, and a dump replayed end to end ([the design](../design/trace.md), "5. Load and replay"). Built: 3388763ab through 56deebe5e, `dump_in_notepad`'s `check dump`.
- [x] The test corpus kept current by a one-way converter per format change. Built: 179fbdf45.
- [x] The scenarios that use only what is built recorded in the current format, each kept only when its own build replayed it exactly ([the recording](../../books/dev/src/explanation/design/recording.md), "Keeping a recording for a scenario"), and replayed by `cargo xtask ci`: the skeleton's six (`dialog_in_notepad`, `explorer_focus`, `switching_windows`, `notepad_caret`, `verbatim_menu_exit` and `quit_with_the_verbatim_menu_open`), `text_box_caret`, `alt_menu_in_notepad` and the six fault scenarios (2026-12-23). The other six are recorded with the features they use: the review and say-all scenarios and `fast_keys_in_notepad` in [review](review.md), the terminal ones in [terminals](terminals.md).

### Core and the slice

- [x] The model's messages, parsed at the boundary with typed answers per step. Built: 3788318b6 and 8c14b1e2f.
- [x] Core's queue and async reducer, one job at a time. Built: 8c14b1e2f.
- [x] Records as the state plan shapes them, for the queue and tickets; the terminal monitor and sleep mode moved (below).
- [x] Tickets, kinds of job and the front view, one answer path per request. Built: ee0c6a403.
- [x] Release by held views computed from Core's references. Built: ee0c6a403.
- [x] `features.rs` with the `machinery/` and `features/<area>/` folders. Built: 8c14b1e2f.
- [x] Per-read types generated from the property table. Built: 8c14b1e2f.
- [x] `AsOf<Owner, T>` for a fact one record owns and other code keeps (`machinery/as_of.rs`). Built: 79e8b9c45.
- [x] Out-of-turn input as NVDA: a key's cut, say-all's stop, Shift's pause, a desktop switch ending a caret wait. Built: 5d5fee098, 4efc37a53 and 4aa7ddbb2.
- [x] Live focus spoken ([Focus in Core](../../books/dev/src/explanation/design/focus-in-core.md)). Built: kept facts, NVDA's pump, waits and startup, focus speech (79e8b9c45, e128177b7, 4efc37a53, 4aa7ddbb2, 3ae575e8e).
 - [x] The caret wait's measurements in Notepad, then in the text box once classic edit is built ([Core's pump, drain and waits](../../books/dev/src/explanation/design/pump.md), "The measurements"). Built: Notepad's, 2026-12-18; the text box's, 2026-12-19.
- [x] The foreground record, NVDA's foreground object (`nvda/source/eventHandler.py:402`). Built: `machinery/foreground.rs`, 3ae575e8e.
- [x] The last queued focus, NVDA's `lastQueuedFocusObject` (`nvda/source/eventHandler.py:173`). Built: `machinery/queue/last_focus.rs`, e128177b7.
- [x] Focus speech, NVDA's `getPropertiesSpeech` (`nvda/source/speech/speech.py:2013`). Built: 3ae575e8e, and the focus ancestry as site 1 of the typed protocol, climbing by container with NVDA's limit (Claude, 2026-12-16).
- [x] Classic edit text, NVDA's `EditTextInfo` (`nvda/source/NVDAObjects/window/edit.py:166`): caret, selection and line by window messages, in the harness's text box ([classic edit](../../books/dev/src/explanation/design/classic-edit.md)). With it, the text a focus says (`nvda/source/speech/speech.py:905`) for UI Automation text too, so Notepad's document is read on focus before `dialog_in_notepad` and `switching_windows` are recorded.

### Checks from the first commit

- [x] No state ledger in ci; review judges state through `REVIEW.md`'s tables. Built: da02d35b8.
- [x] Sealing of records. Built: 7e4f65079.
- [x] The `!Send` rule for Core's fact types. Built: 8c14b1e2f.
- [x] `#[derive(NamesIds)]`, and references made only by readers. Built: 3788318b6 and b2621d6d0.
- [x] Tiers checked in `cargo xtask ci` (`xtask/src/tiers.rs`). Built: fa1ce8e57.
- [x] The existing checks kept: no sleeps in tests, documents, Clippy pedantic, determinism. Built: 7e4f65079.

### Containment, the guardian, lints and unsafe

- [x] The guardian ([design](../../books/dev/src/reference/adr/0010-the-guardian.md)): start and restart, single instance, hang detection, the breaker, dumps from outside. Built: 6aa4a9085.
- [x] The guardian refuses a non-interactive session.
- [x] Containment ([design](../design/containment.md)): every edge contained, a native-exception handler in each child, `CallbackApis` for UI Automation callbacks, `Vitals.stalled` removed.
 - [x] Core's one panic path releasing the keys the hook holds: Core's end sends its unsent keys (`books/dev/src/reference/adr/0010-the-guardian.md`, "Decisions" item 1), and the hook thread's panic takes it after unhooking.
 - [x] The control plane's `InjectFault` for faults raised in a running Core, refused by a release build (approved 2026-12-15); faults armed at a process's start stay in `VERBATIM_TEST_FAULT`, read only in debug builds (2026-12-20). With it, the 1-second silence across a Core restart measured, a goal and not enforced ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)). Built: the guardian judges Core's turns in normal use, the harness's runs included (2026-12-20).
 - [x] The readers' 200 MiB memory cap removed, with `memory_cap` in `verbatim-process` and its guides, since no process is capped now.
 - [x] A native-exception handler in each reader: the listener and the outposts install Core's unhandled-exception filter at their start, so a native crash ends a reader with the exception's code, which Core reads as `ChildEnd::Crashed` and replaces it after, and Windows Error Reporting writes nothing (2026-12-20). The synthesizer host is left as it is (2026-12-15).
 - [x] MSAA calls stuck in an application cancelled through COM: at a worker's abandonment and every 50 ms after, and at a reader's clean end (2026-12-20).
 - [x] `MayBlock` passed through the blocking calls that need it: a UI Automation registration's waiting closes (2026-12-20).
 - [x] The hook thread's panic through the restart path.
- [x] A native crash in each reader with no Windows Error Reporting entry: the guardian's `readers` tests, each reader crashed at its first turn and read by Core as `Crashed(0xC0000005)`, with no Application Error entry since the test began; and a reader crashed while the run goes on, replaced, with the focus kept: the `readers_crash_in_notepad` scenario, which brings back the old product's `crash_recovery` for the listener and the outposts (2026-12-20).
- [x] One 1-second Core activity limit, judged from the busy stamp by the guardian, on in normal use, and by the hook's bypass; a legitimate overrun reported.
- [x] After a restart, the first focus read's stated outcome shown by a test; the wait for the old generation is built (10a0a53b3, a84ac587f). Built: the outcome stated in [the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md), shown by Core's `a_first_focus_whose_outpost_ends_before_it_is_ready_is_attached_at_the_next` and `a_focus_committed_as_its_outpost_ends_is_attached_at_the_new_outpost` (2026-12-20).
- [x] The panic-free lints workspace-wide, `unsafe_code` denied outside the wrapper crates. Built: e5dd4b73e and 45efb00f7.
- The compile-time hardening ([lints and unsafe](../design/lints-and-unsafe.md), section 3):
 - [x] Per-reader result types. Built: 42d96e9ab.
 - [x] `UnopenedElement`, opened only with its thread's `MayBlock`. Built: 98a8ad4a9 and fdfaf1b56.
 - [x] The `Kept` token. Built: a0bf0103b.
 - [x] Typestates for asks, launches, jobs and pipe writers. Built: 55d537164 and ab46173b0.
 - [x] The simulator retired into Core's rig and scenario replay. Built: c538215ff.
 - [x] Handles held as `OwnedHandle`. Built: c6195c583.
 - [x] An overlapped operation in flight as `InFlight`. Built: a1a666722.
 - [x] A debug build aborting at a COM release on a thread with no COM. Built: b3ea9894f.
 - [x] `CheckedLock`, counted as shared state. Built: fd145c5ce.
 - [x] The hook's callback type, the audio device made on its thread, the launch token dropped, two thread markers. Built: e9c74195f, 18b9809e8, 05825f8b9 and d8d633564.
 - [x] `verbatim-text`'s `proven` module removed. Built: c43479a1e.
 - [x] Clippy's `wildcard_enum_match_arm` denied. Built: 3e10e681b.
 - [x] The self-check's four new prompts. Built: 9ea1d99d5.
 - [x] Every crate's public fields audited and their real issues fixed. Built: a339ce860.
 - [x] Core's rig in domain terms. Built: a339ce860.
 - [x] The renames: `Reducer`, `DropStaleSpeech`, `StopAllSpeech`, `latest_key`. Built: 5edd7ad7f and 56241cb8d.
- [x] One call error type through the `verbatim-ia2` and `verbatim-uia` wrappers' signatures. Built: 4dc6bfd84.
- [x] `Pid` and `WindowHandle` non-zero, with no window and no process as their own variants. Built: e8716236e.

### Verification tooling

- [x] Mockapp restored from `legacy` as the API matrix's scripted provider, ported to the new model, with the matrix's checks and `verbatim-uia`'s failure-path tests.
  - Legacy tests, fixtures and tools it brings back: `event_recorder_records_mockapp`, `mockapp_dialog`; `legacy:crates/mockapp/tests/arbitration.rs`, `legacy:crates/mockapp/tests/batch.rs`, `legacy:crates/mockapp/tests/batch_faults.rs`, `legacy:crates/mockapp/tests/batch_readers.rs`, `legacy:crates/mockapp/tests/call_counts.rs`, `legacy:crates/mockapp/tests/caret_watch.rs`, `legacy:crates/mockapp/tests/child_cleanup.rs`, `legacy:crates/mockapp/tests/combo_box.rs`, `legacy:crates/mockapp/tests/common/batch.rs`, `legacy:crates/mockapp/tests/common/core_driver.rs`, `legacy:crates/mockapp/tests/common/harness.rs`, `legacy:crates/mockapp/tests/common/mod.rs`, `legacy:crates/mockapp/tests/common/outpost.rs`, `legacy:crates/mockapp/tests/common/tree_view.rs`, `legacy:crates/mockapp/tests/common/window_steps.rs`, `legacy:crates/mockapp/tests/compare_points.rs`, `legacy:crates/mockapp/tests/controller_for.rs`, `legacy:crates/mockapp/tests/dead_objects.rs`, `legacy:crates/mockapp/tests/events.rs`, `legacy:crates/mockapp/tests/executors_agree.rs`, `legacy:crates/mockapp/tests/failure_paths.rs`, `legacy:crates/mockapp/tests/find_text.rs`, `legacy:crates/mockapp/tests/focus_paths_agree.rs`, `legacy:crates/mockapp/tests/focus_reports.rs`, `legacy:crates/mockapp/tests/idle_barrier.rs`, `legacy:crates/mockapp/tests/instruction_limit.rs`, `legacy:crates/mockapp/tests/listener_replays.rs`, `legacy:crates/mockapp/tests/msaa_events.rs`, `legacy:crates/mockapp/tests/msaa_tree.rs`, `legacy:crates/mockapp/tests/native_controls.rs`, `legacy:crates/mockapp/tests/object_equality.rs`, `legacy:crates/mockapp/tests/remote_ops.rs`, `legacy:crates/mockapp/tests/shutdown.rs`, `legacy:crates/mockapp/tests/slow_application.rs`, `legacy:crates/mockapp/tests/terminal.rs`, `legacy:crates/mockapp/tests/terminal_reader.rs`, `legacy:crates/mockapp/tests/terminal_reading.rs`, `legacy:crates/mockapp/tests/terminal_window.rs`, `legacy:crates/mockapp/tests/text.rs`, `legacy:crates/mockapp/tests/time_limits.rs`, `legacy:crates/mockapp/tests/uia_bugs/a_cache_request_fails_while_uias_first_time_setup_runs_on_another_thread.rs`, `legacy:crates/mockapp/tests/uia_bugs/a_hung_window_named_in_a_system_focus_event_holds_a_processs_uia_events.rs`, `legacy:crates/mockapp/tests/uia_bugs/a_registration_that_times_out_reports_success.rs`, `legacy:crates/mockapp/tests/uia_bugs/elements_cannot_be_passed_to_another_process.rs`, `legacy:crates/mockapp/tests/uia_bugs/focus_events_cannot_be_limited_to_one_application.rs`, `legacy:crates/mockapp/tests/uia_bugs/main.rs`, `legacy:crates/mockapp/tests/uia_bugs/support.rs`, `legacy:crates/mockapp/tests/uia_bugs/the_connection_timeout_applies_to_the_whole_process.rs`, `legacy:crates/mockapp/tests/uia_tree.rs`, `legacy:crates/mockapp/tests/watch_checks.rs`, `legacy:crates/mockapp/tests/window_messages.rs`, `legacy:crates/mockapp/tests/window_names.rs`, `legacy:crates/mockapp/src/fixture.rs`, `legacy:crates/mockapp/src/stdin.rs`, `legacy:crates/mockapp/src/tree.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_caret.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_compare_points.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_move.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_read_range.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_read_text.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_select.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_visible.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_client_child_count.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_description.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_level.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_name.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_position_in_set.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_role.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_set_size.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_states.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_uia_provider.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_value.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_window_class.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/step_ancestors.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/step_read.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/step_related.rs`, `legacy:crates/verbatim-api-matrix/src/uia/ask_follow.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_description.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_has_text_pattern.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_name.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_role.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_states.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_value.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_window_class.rs`, `legacy:crates/verbatim-api-matrix/src/uia/step_ancestors.rs`, `legacy:crates/verbatim-api-matrix/src/uia/step_caret.rs`, `legacy:crates/verbatim-api-matrix/src/uia/step_caret_pass.rs`, `legacy:crates/verbatim-api-matrix/src/uia/step_read.rs`, `legacy:crates/verbatim-api-matrix/src/uia/step_read_text.rs`, `legacy:crates/mockapp/tests/fixtures`, `legacy:crates/mockapp/tests/fixtures/replays`, `legacy:crates/verbatim-api-matrix/fixtures`, `legacy:crates/mockapp`.
- [x] The matrix's file, its build check and the remote-program contract suite's check. Built: 451853a6f and the commits after it.
- [x] The scenario file's steps saved as markers: each step's marker ends the step before it. Built with the runner's markers in "Recording and replay" (2026-12-22); before it the file, fixtures, reference and `nvda.txt` ([`verbatim-scenario`'s guide](../../crates/verbatim-scenario/src/lib.rs)).
- [x] NVDA's reference runs batched serially with Verbatim not running.
- [x] `e2e-plan` walking feature folders; the replay on Linux runs in the `ci-linux` job.
- [x] The effects that are Windows calls run by one function the shell and the replay both call, removing the replay's second copy of the shell's rules (`serve::Shell::apply`, `Ready`, `ShowMenu`).
- [x] A Verbatim on another machine driven through the agent's network address (`VERBATIM_E2E_ENDPOINT`).

### Porting tooling

- [x] The port list generated from NVDA's source. Built: 9378e99dd.
- [x] Parity per phase as one number, `cargo xtask parity`. Built: 257463929.
- [x] `TODO(port)` and `PERF(port)` markers counted in CI. Built: 257463929.
- [x] `cargo xtask check`. Built: fafb6e083 and da84cf7ab.
- [x] `cargo xtask selfcheck`. Built: 527305853.

### The prototype

A third change to the queue's or the protocol's design while building the prototype stops the build for Dickson.

- [x] The checks and empty roots, with `compile_fail` doctests. Built: 8c14b1e2f.
- [x] The model's messages and their parse. Built: 3788318b6.
- [x] Core's reducer, queue and held views against scripted peers. Built: 8c14b1e2f.
- [x] The rig's scripted peers, which replaced the simulator. Built: c538215ff.

### Replaced and removed

- [x] The old product deleted: its Core, flight recorder and `cargo xtask replay`, outposts, listeners, supervisor, app, reader rules, old model, step executors, mockapp and their guides. Built: 8d5ae8783 and 7d7c9eecb.
- [x] The old `Op` split into the shared step list (`crates/verbatim-protocol/src/peer/batch.rs`).
- [x] `Responder` moved to `verbatim_model::responder`.
- [x] `verbatim-event-record` kept as a standalone tool with the capture's hooks.
- [x] The scenario registry replaced by scenario files found by walking feature folders.
- [x] The ownership check's pure-owner rule dropped for the determinism `clippy.toml`.

### Kept after a check

Each kept crate is checked for unwritable invalid states, no value standing for a miss, and no hand-written concurrency.

- [x] `verbatim-uia`, `verbatim-uia-rops` and `verbatim-process`. Built: e1a8fcc9c.
- [x] `verbatim-ia2`. Built: 4b8baba68.
- [x] `verbatim-win32`. Built: 13642c7f6.
- [x] `verbatim-input-windows`. Built: 74aeedce2.
- [x] `verbatim-audio-wasapi`. Built: 1417a171c.
- [x] `verbatim-control`: one record per connection, and the speech history's `None` split into its two states. Built: `Connection` and `History` in `plane/serving.rs` (Claude, 2026-12-18).
- [x] `verbatim-input`: `held_modifiers` beside `keys_down`, `repeat_count` beside `last_gesture`. Built (Claude, 2026-12-20).

### NVDA items in the prototype slice

- [x] Event `gainFocus` from `EVENT_SYSTEM_FOREGROUND` and `EVENT_OBJECT_FOCUS`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:36`, `nvda/source/IAccessibleHandler/internalWinEventHandler.py:45`. Built: `machinery/drain.rs`, e128177b7.
- [x] `NVDAObject.event_gainFocus`. `nvda/source/NVDAObjects/__init__.py:1365`. Built: 3ae575e8e.
- [x] `UIA.event_gainFocus`. `nvda/source/NVDAObjects/UIA/__init__.py:1623`. Built: 3ae575e8e.
- [x] `EditableText.caret_moveByLine`: Up, Down, Page Up, Page Down, Control+Home, Control+End. `nvda/source/editableText.py:267`. Built: `features/editable_text.rs`, 4efc37a53.

## Verification

- Scenarios: a focus change, an outpost generation ending and an application exiting, three runs each; a caret key in Notepad, run with live NVDA, then Verbatim live, recorded and replayed.
- Matrix cells: each common read, and the focus slice's steps for UI Automation, plain and remote, and MSAA, against real applications.

## Exit

- Every item above checked or ruled.
- The review of the whole rewrite's architecture that closes a phase is done, in a session of its own (Dickson, 2026-12-25). The performance measurements that go with it are still to be made.
- The two worked examples measured against the 2-times target.
- The scenarios recorded again after the last foundation, in the current format, replayed on every push, and run live on Dickson's machine, since GitHub cannot run the 12 that need Windows 11's Notepad or File Explorer (Dickson, 2026-12-23).

## Progress

Out of scope: 0 rows.
