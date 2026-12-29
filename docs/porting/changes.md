# What each kind of change touches

Part of [the porting guide](readme.md). For a change that adds one thing, the files that its author opens, in order, and what goes in each. Where a feature itself goes is in [the map](map.md).

- A name in capitals or ending in `!` is the declaration to add a line to; its docs say what the line holds, and they win over this page.
- The compiler asks for most of the code that is left out, but not for a document or for what a test should hold. Code or a test that names your new thing only to pass it on is a fault to report, not a file to add to a list here.
- "Trial" names a patch that adds one real thing of the kind, whole, with its tests. The patches are outside the repository, in `F:/projects/verbatim-plans/few-files/evidence/`. Take the shape of one and not its text, since the code may have moved.
- Paths are under `crates/` unless they start with `docs/` or `books/`.

## A property of a control

- **Declared:** its line in `properties!` (`verbatim-model/src/property/table.rs`), at the end, with its name, its kind of value and the APIs that read it.
- **Read plainly:** its row in `verbatim-reader-rules/src/api_reads/rows.rs`: UI Automation's ids and a conversion, or one call of MSAA's. An id of UI Automation's not listed yet goes in `verbatim-windows-calls/src/api/uia/numbers.rs`. A text of MSAA's not read yet is a variant of `TextField` (`verbatim-windows-calls/src/api/msaa.rs`), and its call in `verbatim-ia2/src/accessible.rs`.
- **Read by a rule of its own,** in place of the row: its line in `facts!` (`verbatim-reader-rules/src/facts.rs`), and `facts/<fact>.rs` beside it with the reads of every API, its tests in `facts/<fact>/tests.rs`.
- **Kept by Core:** its line in `control_reads!` (`verbatim-core/src/features/reads.rs`), whose first word says which controls it is read for. One that is read for more than the focus also goes in `TextControl` there, for a control met inside a text, or in the list beside it of those not asked there.
- **Said plainly,** a text or a count with no condition: its line in `said_plainly!`, in the same file as its declaration, with the text that says it; that text in `verbatim-i18n/i18n/en/verbatim.ftl`; and its place in NVDA's order, a line of `parts!` (`verbatim-core/src/features/announcement/speech.rs`).
- **Said by a rule,** in place of that: its value worked out from the read in `Presented` (`verbatim-core/src/features/announcement.rs`), its part of `parts!` and the arms the compiler then asks for in `speech.rs`, its message (below), and nothing in `said_plainly!`.
- **Tests:** one of what is said in `features/announcement/speech_tests.rs`. For a plain read, its row in `verbatim-api-matrix/src/uia/mod.rs` or `msaa/mod.rs`, with mockapp's answer in `verbatim-api-matrix/fixtures/details.json`; a new MSAA call is answered in `mockapp/src/msaa/handler.rs` and `mockapp/src/fixture.rs` too. Any other read has a file `read_<property>.rs` in the matrix.
- **Trials:** `property-build/trial-plain-uia-home.patch` (plain, UI Automation), `property-build/after-msaa.patch` (plain, a new text of MSAA's), `control-records/trial-current.patch` (said by a rule, from properties already declared).

## A state

- Its line in `states!` (`verbatim-model/src/tree.rs`), with the texts for having it and for lacking it, or `unsaid`; the texts in `verbatim.ftl`; its place in NVDA's order in `verbatim-core/src/features/announcement/speech.rs`; and how it is read, in `verbatim-reader-rules/src/facts/states.rs` where an API has it as a state, or in Core's `features/announcement.rs` where it is worked out of another property.
- **Trial:** `control-records/trial-droptarget-new.patch`.

## A message

- With no value or plain ones: its line in `fixed_messages!` or `worded_phrases!` (`verbatim-model/src/speech.rs`), with the name of its text, and the text in `verbatim.ftl`.
- One whose words depend on what it holds: a variant of `Message` or `Phrase` in the same file, and its words in `verbatim-i18n/src/phrases.rs`.

## An event

- **Already told to Core, and now to be spoken:** its row in `nvda_events!` (`verbatim-core/src/machinery/named.rs`) moves out of `untaken` and names its list of handlers; the list goes in `features/events.rs`; and the handler, NVDA's `event_` function, in the feature or object that owns it. A row in `told` carries what the tell brought, and needs its type in `machinery/what/carrying.rs`. A handler that must read the control first reads it in the job, as `system_alert` does in the trial.
- **New to the protocol,** before that: its line in `event_kinds!` (`verbatim-protocol/src/peer/tell/event_kinds.rs`); where it comes from, in `verbatim-reader-rules/src/event_source.rs`, and what its tell brings, in `event.rs` beside it; what its kind decides in Core, a row in `machinery/kinds.rs`; its name in `nvda_events!`, if NVDA has one that is not there; and its row in `verbatim-protocol/matrix.txt`, with its test, `event_<kind>.rs`, in the matrix.
- **Tests:** under `verbatim-core/src/tests/events/`.
- **Trial:** `core-events/spoken-events.patch` (two events already told).

A property that is read as an event is handled, such as the effect of a drop, is both this kind and a property that is read and not kept: its line in `properties!`, its row and its matrix test, then the event's files, with the read in the handler's object, such as `objects/uia.rs`.

- **Trial:** `owed-trials/drop-target-effect.patch`.

## A command

- **Its feature:** the script, its keys, its row in the feature's `COMMANDS` and its tests, in `verbatim-core/src/features/<feature>.rs`. A new feature has its lines in `features.rs` ([the map](map.md), "The layout"); a script added to a feature that is there needs none.
- **What it says:** messages, as above.
- **What it asks of Windows that another program can hold:** its line under `held` in `works!` (`machinery/work.rs`), and the call in the shell, `verbatim-core-shell/src/held.rs`. The clipboard's text is there already.
- **Tests:** `verbatim-core/src/tests/<feature>.rs`, named in `tests.rs`, and a scenario in the feature's `scenarios/`.
- **Trial:** `core-events/clipboard-command.patch`, NVDA's report of the clipboard's text.

## A behaviour of the focus

- **Its handlers and what it says** are in its feature. **What chooses it** is in `verbatim-core/src/objects/behaviours.rs`, or in the module of the API whose class it is in NVDA.
- **What it holds between events** belongs to the focus's record, so that the next focus drops it: a file of its own under `machinery/focus/record/`, as `selection.rs` is, with its field in `record.rs`.
- **Example:** what the caret's move selected, `features/editable_text/selection.rs` with `machinery/focus/record/selection.rs`.

## A setting

- **Declared:** its row in the section of the settings file it belongs to (`verbatim-settings/src/lib.rs`; `reader_settings!` for one of the reader's), with its type, default and how it stands to NVDA's. Core's own reader settings are made from the same rows. The default again in `verbatim-config/src/defaults.toml`, and a test compares the two.
- **Its type:** `bool`; a `Bounded` number, whose type holds its range; or a choice, declared with `choices!` (`verbatim-model/src/settings.rs`).
- **Its control:** a line of its page in `verbatim-settings/src/pages.rs`, and its label in `verbatim.ftl`. One with no control is listed in `NO_CONTROL` there with the reason; a test asks for one or the other.
- **Documented:** `books/dev/src/reference/settings-format.md`, which a test holds to have every setting.
- **Trials:** `setting/final-patches/2-keep_display_on-with-its-box.patch` and `3-audio.ducking_mode-with-its-box.patch`.

## A fact that a rule can name

- **Of a window:** its field in `RawWindow` (`verbatim-model/src/window.rs`), its read in `verbatim-reader-rules/src/answers/windows.rs`, and its row in `window_facts!` (`verbatim-rule-types/src/further.rs`), whose docs say what a fact told by the program or by Windows itself needs. It then serves a rule on a window and one on a control.
- **Of a control or an event:** no single row yet. Its name is in `verbatim-rule-types/src/names.rs` and `verbatim-extension-rules/src/names.rs`; when it may be named, in `moment.rs` and `early.rs` there; how it is parsed, in `matcher.rs` there; and how it is asked and answered, in `verbatim-rule-matcher/src/table.rs`. A text is less than that, since texts are one kind of question: look at `Text::ProviderDescription`.
- **Tests and documents:** a good and a bad file in `verbatim-extension-rules/tests/integration/cases/`; `books/extensions/src/reference/matchers.md`; and [the rules of extensions](../design/extension-rules.md), "What can be matched".
- **Example:** the window's control id, `WindowControlId` in `window_facts!` and `control_id` elsewhere.

## A step that reads text

- **Declared:** its row in `steps!` (`verbatim-protocol/src/peer/batch.rs`), with what it is asked, what it answers and what it needs. A point that later steps can start from is a variant of `PointOf` there. An answer of a new type has its type beside the others', in `text_answers.rs` or `fields.rs`.
- **Run by calls, and planned for a remote program:** `verbatim-reader-rules/src/execute/steps.rs`, a file of its own under `execute/` for a longer one.
- **As a remote program:** its shape and answer in `verbatim-windows-calls/src/api/program.rs`, and the program in `verbatim-live/src/program/steps.rs`. One that no remote program does leaves these two out.
- **Tests:** its shape in `verbatim-live/src/program/tests.rs`; its rules in `verbatim-protocol/src/peer/tests/steps.rs`; its row in `verbatim-protocol/matrix.txt`; and `verbatim-api-matrix/src/contract/step_<step>.rs`, which compares the program with the calls.
- **Trials:** `steps-build/after-point.patch` (one that gives a point) and `steps-build/after-range.patch` (one with a larger answer).

A new kind of step is a change to Core's protocol, which Dickson decides first.

## A call of Windows'

- **Declared:** its line in the `api!` list of its API (`verbatim-windows-calls/src/api.rs` or the module of the API under `api/`), with whether it reads or acts. Recording and replay are made from the line.
- **Made:** in `verbatim-live`, `src/system.rs` for a call about windows or processes, which `forward!` in `src/lib.rs` passes on and so names again; the unsafe call itself in its wrapper's crate, such as `verbatim-win32`.
- **Scripted:** in each stand-in that implements the API, among them `verbatim-windows-calls/src/api/desk.rs` and `verbatim-scenario-replay/src/world/tests.rs`. The compiler names them.
- **Example:** `control_id` of `WindowsApi`.

## A request of the control protocol

- **Declared:** in `verbatim-control-protocol`, the client's request and its reply in `src/lib.rs`, with the protocol's version; what travels to Core, in `Asked` (`src/asked.rs`); and the pinned text of both in `src/pinned.rs`.
- **Passed to Core:** `verbatim-control/src/plane/serving.rs`, then `verbatim-core-shell-logic/src/items.rs` for one that steps Core, or `verbatim-core-shell/src/control.rs` for one that only reads its records.
- **Answered:** in Core, `ControlInput` in `machinery/harness.rs` and the code that does it; what the client is told is said by the answer's own type (`ForClient`).
- **Asked by a developer:** `verbatim-inspect`.
- **Trial:** `boundaries/trial-focus.patch`, a request that came to need a read.

The control protocol is a public contract, so Dickson decides its change first.

## A request to the test agent, or an action of a scenario

- **The agent's:** its variant in `verbatim-agent/src/protocol/request.rs`, its answer in `reply.rs` beside it if it has one of its own, its arm in `server.rs`, the work in the module it belongs to, and the client's method under `verbatim-e2e/src/agent_client/`.
- **A scenario's:** its variant and its word in `Action` (`verbatim-scenario/src/scenario/action.rs`), and what it does in `verbatim-e2e/src/scenario_file.rs`. A fault's word is a line of `faults!` in the first of them; a new fault of Core's is also raised by Core, and named in what asks it to.
- **Trial:** `boundaries/trial-mouse-after.patch`, a click of the mouse, both together.
