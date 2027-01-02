# What each kind of change touches

Part of [the porting guide](readme.md). For a change that adds one thing, the files that its author opens, in order, and what goes in each. Where a feature itself goes is in [the map](map.md).

- A name in capitals or ending in `!` is the declaration to add a line to; its docs say what the line holds, and they win over this page.
- The compiler or a test asks for most of the code that is left out; what neither asks for is said here. Neither asks for a document or for what a test should hold. Code or a test that names your new thing only to pass it on is a fault to report, not a file to add to a list here.
- A crate's folder is in `crates/deterministic/`, or in `crates/` if it is not there. `machinery/`, `features/`, `control_behaviours/` and `tests/` are folders of `verbatim-core/src`; any other path with no crate is in the crate last named.
- How the code of a handler or a command speaks, asks, waits and is tested follows the kinds of change, from "How a job speaks or stays silent" on. A job is the work of one event or one command in Core; `cx` is what it does everything through.

## A property of a control

- **Declared:** its line in `properties!` (`verbatim-model/src/property/table.rs`), at the end, with its name, its kind of value and the APIs that read it.
- **Read plainly:** its row in `verbatim-windows-calls/src/property_rows.rs`: UI Automation's ids, all named already in `verbatim-windows-calls/src/api/uia/numbers.rs`, and a conversion, or one call of MSAA's. A text of MSAA's not read yet is a variant of `TextField` (`verbatim-windows-calls/src/api/msaa.rs`), and its call in `verbatim-ia2/src/accessible.rs`.
- **Read by a rule of its own:** its line in `facts!` (`verbatim-reading/src/facts.rs`), which says of each API whether a rule or a row reads it, and `facts/<fact>.rs` beside it with the rules, its tests in `facts/<fact>/tests.rs`. One that no API reads plainly joins `none:` in `property_rows.rs`.
- **Read and kept by Core:** its line in `control_reads!` (`verbatim-core/src/features/reads.rs`), whose first word says which reads have it; one that is said is `kept`. Each line there also goes in `TextControl`, for a control met inside a text, or in `OF_NO_CONTROL_IN_A_TEXT` with the reason. One asked of the focus alone goes in `FocusAloneRead` instead. A new line changes the requests that recordings hold, so say so in the report.
- **Said plainly,** a text or a count with no condition: its line in `said_plainly!`, in the same file as its declaration, with the text that says it; that text in `verbatim-i18n/i18n/en/verbatim.ftl`; and its place in NVDA's order, a line of `parts!` (`verbatim-core/src/features/announcement/speech.rs`), in brackets.
- **Said by a rule,** in place of that: its value worked out from the read in `Presented` (`verbatim-core/src/features/announcement.rs`), its part of `parts!`, without brackets, and the arms the compiler then asks for in `speech.rs`, its message (below), and nothing in `said_plainly!`.
- **Tests:** one said by a rule has its cases in `features/announcement/speech_tests.rs`; one said plainly has none there, since it would repeat its lines ([the testing standard](../../books/dev/src/reference/testing.md#each-kind-of-fault-has-one-home)). A read has its row in `verbatim-api-matrix/src/uia/mod.rs` or `msaa/mod.rs`, with mockapp's answer in `verbatim-api-matrix/fixtures/details.json`; a new MSAA call is answered in `mockapp/src/msaa/handler.rs` and `mockapp/src/fixture.rs` too, and a text of a UI Automation pattern in `mockapp/src/uia/handler.rs`; nothing asks for mockapp's answer before the matrix runs. One whose tests need more than an answer from each control has a file `read_<property>.rs` in the API's folder instead, named in its `mod.rs`.

## A state

- **Declared:** its line at the end of `states!` (`verbatim-model/src/tree.rs`), with the texts for having it and for lacking it, or `unsaid`; the texts in `verbatim.ftl`.
- **Said:** its place in NVDA's order, `STATE_ORDER` (`verbatim-core/src/features/announcement/speech.rs`). When its absence is said is a rule in `negative_states` there.
- **Read:** UI Automation's in `verbatim-reading/src/facts/states.rs`; a bit of MSAA's or IAccessible2's in `states_of_msaa` or `states_of_ia2` (`values/roles.rs` there); one worked out of another property in Core's `features/announcement.rs`. Nothing asks for the read, and a state that nothing reads is never said.
- **Tests:** its lines get none. A new rule of `negative_states` has its cases in `features/announcement/speech_tests.rs`, where the states that it asks of its control join `controls`, in the test of the states with words for their absence; the read beside its rule, in `facts/states/tests.rs` or the tests of `values/`; and the API's `read_states.rs` in the matrix.

## A message

- With no value or plain ones: its line in `fixed_messages!` or `worded_phrases!` (`verbatim-model/src/speech.rs`), with the name of its text, and the text in `verbatim.ftl`.
- One whose words depend on what it holds: a variant of `Message` or `Phrase` in the same file, and its words in `verbatim-i18n/src/phrases.rs`.

## An event

- **Already told to Core, and now to be spoken:** its row in `nvda_events!` (`verbatim-core/src/machinery/commands_and_events/event_names.rs`) names its list of handlers, and moves out of `untaken` if it is there; the list, or the handler's entry in the one there is, goes in `features/events.rs`; and the handler, NVDA's `event_` function, in the feature or object that owns it. A row in `told` carries what the tell brought, and needs its type in `machinery/commands_and_events/event_data/carrying.rs`, whose `brought` takes it from the event. Of a UI Automation event of the desktop's, that brings whether a rule takes it from any source, `TakenUia::from` (`event_judging.rs` there), as `Notification` has it. The rows make `FeatureEvent` (`told.rs` there), the one view that features have of a queued event, which is `None` for a name in `untaken`. A handler that must read the control first reads it in the job.
- **A kind whose name has handlers already,** such as `UiaProgress`: its row in `machinery/commands_and_events/job_kinds.rs` is `not_yet(…)`, and runs none of them until the `not_yet` is taken off, which nothing asks for. Only a test that tells Core the event and expects what its handler does notices one left on.
- **New to the protocol,** before that: its line in `event_kinds!` (`verbatim-protocol/src/peer/tell/event_kinds.rs`), in the `desktop` group if the listener hears it from anywhere, or the `followed` group if an outpost hears it of a control it follows. A `WinEvent`'s line and a `desktop` one end with the kind that a rule names it by, or `unnamed`. Then its source in `verbatim-protocol/src/peer/tell/event_source.rs`; its arm in Core's intake, `Sorted::of` (`machinery/commands_and_events/msaa_events/sorted.rs`) for a `WinEvent` and `Said::parse` (`machinery/commands_and_events/uia_events.rs`) for a `desktop` one, where a value that its kind alone brings is a field of its variant; what its kind decides in Core, a row in `machinery/commands_and_events/job_kinds.rs`; its name in `nvda_events!`, if NVDA has one that is not there; for a `WinEvent`, of which controls of the focus ancestry a handler acts on it, `ActsOn::of` (`machinery/commands_and_events/msaa_events/queued.rs`); for one that a rule names by a new kind, `at_turn` and `hears` (`machinery/settings_apps_and_rules/rules/source.rs`); and its row in `verbatim-protocol/matrix.txt`, which names its test module in `verbatim-api-matrix`.
- **How a new one is heard,** a `WinEvent` is hooked by its row in `LISTENER_EVENTS` (`verbatim-reader-process/src/win_event.rs`). A UI Automation event has its arm in `said` of the kinds of its group, `DesktopHears` or `FollowedKind` (`verbatim-reading/src/event.rs`), with the ids of what it brings in `brings`. The change of a property of a followed control is no new kind but a variant of `Changed` (`verbatim-protocol/src/peer/tell.rs`), with its row in `FOLLOWED` (`verbatim-protocol/src/peer/tell/event_source.rs`), its name in `of_change` and the property that a rule names it by in `UiaFollowedEvent::for_rules` (`uia_events.rs` in Core).
- **The change of a property, in Core:** a variant of `ChangedProperty`, its event's name in `row` and its arm in `of_change` (`machinery/commands_and_events/event_names.rs`); `impl Changing` and its type, as `NameChange` (`event_data.rs` there); its list in `features/events.rs`; its read in `presented_after` (`machinery/object.rs`); what was last said, a field of `Reported` (`features/announcement.rs`); and the default handler, `value_change` under its own name, with `impl SaidAlone` (`default.rs` under `announcement/`).
- **Tests:** under `verbatim-core/src/tests/events/`; for a new kind also its test in the matrix, which alone hears a real event as that kind: a module of its own, or for an event that UI Automation gives the listener from the whole desktop, a row of `raised` (`verbatim-api-matrix/src/uia/event_uia_desktop.rs`).

A property that is read as an event is handled, such as the effect of a drop, is both this kind and a property that is read and not kept: its line in `properties!`, its row and its matrix test, then the event's files, with the handler and its `property_set!` in its object, such as `control_behaviours/uia.rs`. No function yet reads a set of one's own of whatever control an event is about, or of the focus's ancestors: the first handler to need one adds it for all, beside `presented` in `machinery/object.rs` or in `machinery/focus.rs`.

## A command

- **Its feature:** the script, its keys, its row in the feature's `COMMANDS` and its tests, in `verbatim-core/src/features/<feature>.rs`. A new feature has its lines in `features.rs` ([the map](map.md), "The layout"); a script added to a feature that is there needs none.
- **What it says:** messages, as above.
- **What it asks of Windows that another program can hold:** its line under `held` in `works!` (`machinery/jobs/work.rs`), and the call in the shell, `verbatim-core-shell/src/held.rs`, which reaches its wrapper through `held` in `verbatim-core-live/src/lib.rs`. The clipboard's text is there already.
- **Tests:** `verbatim-core/src/tests/<feature>.rs`, named in `tests.rs`, and a scenario in the feature's `scenarios/`.

## A behaviour of the focus

- **Declared:** a variant of `Is` (`verbatim-core/src/control_behaviours/behaviours.rs`): a line of `behaviours!`. The docs of `Is` name its other places.
- **What chooses it** is a rule's `add-behaviours` wherever a class, a role or another fact that a rule can name decides it: its word is in `Behaviour` (`verbatim-rule-types/src/names.rs`), and `Is::named` maps the two. Any other choice, such as one by a role that means the same in every program, is in `choose` there, or in that of the module of the API whose class it is in NVDA. A fact it is chosen by that is not read yet is a field of `ClassFacts`, or of `UiaFacts` where UI Automation alone answers it; one that the control holds already is taken from there by `ClassRead::of_control`.
- **Its handlers and what it says** are in its feature, each named in its event's list as `entry!(Behaviour => handler)` (`features/events.rs`).
- **What it holds between events** belongs to the focus's record, so that the next focus drops it: a file of its own under `machinery/focus/record/`, as `selection.rs` is, with its field in `Watched` (`ancestry.rs` there), and its start in `machinery/focus/commit.rs`.
- **Example:** what the caret's move selected, `features/editable_text/selection.rs` with `machinery/focus/record/selection.rs`.

## A property that a behaviour overrides

NVDA's `_get_` functions of an overlay class, where no rule can say what the class says ([the rule for each](extensions.md#from-nvdas-pattern-to-a-rule)). The class itself is declared and chosen as [a behaviour](#a-behaviour-of-the-focus), of any control and not the focus alone.

- **Its override:** a function of `&mut Presented` in the module of its class (`verbatim-core/src/control_behaviours/`), and its line in `PRESENT` (`control_behaviours/behaviours.rs`), below those of the more general classes, since a later line wins. What is in `Presented` as it runs is what NVDA's `super()` gives. Example: a web page's switch, `switch` in `control_behaviours/iaccessible/web.rs`.
- **One that needs a read of its own class:** the read is a property with a rule of its own ([A property of a control](#a-property-of-a-control)). The reader answers it only where the object passes the class's own test, so that no other pays for the call, and answers what the application says: role, value and words that follow from the class are Core's to make, because rules add and remove behaviours there (Claude, 2026-12-31). Core chooses the class by the answer, or gives it to the override in `Presented`. Example: a generic client with no children, `verbatim-reading/src/facts/client_child_count.rs`, then `is_generic_client` and `generic_client` in `control_behaviours/iaccessible.rs`.
- **One whose class depends on the parent:** what is asked of the parent is in `ParentRead` (`features/reads.rs`) for a control outside the focus's ancestry, and is kept of each control in it. `ClassRead::under` (`control_behaviours/behaviours.rs`) gives it, today its automation id alone, to the choice, which is made again once the parent is known, and a parent that was not read chooses nothing. Example: an item of a list of suggestions, `is_suggestion` in `control_behaviours/uia.rs`.
- **One that a setting changes:** the job reads the setting with `Core::setting`, never the reader. One that decides what is read goes in the request, as `ReportFormats` does in `focus_text` (`machinery/focus/text.rs`). An override sees no setting yet: the first to need one has the job pass it to `Presented::of`, and `Override` take it.

## A setting

- **Declared:** its row in the section of the settings file it belongs to (`verbatim-settings/src/lib.rs`; `reader_settings!` for one of the reader's), with its type, default and how it stands to NVDA's. Core's own reader settings are made from the same rows. The default again in `verbatim-settings/src/defaults.toml`, and a test compares the two.
- **Its type:** `bool`; a `Bounded` number, whose type holds its range; or a choice, declared with `choices!` (`verbatim-model/src/settings.rs`).
- **Read** by the feature it changes. A job reads one of the reader's by its type, `cx.read(Core::setting::<SimpleReviewMode>)`, where it decides by it, and again after a wait; it gets the value of the profiles in force. A command changes one with `cx.set_setting`, as `toggle_simple_review_mode` does (`features/review/navigator.rs`). No test can tell that something reads it. One that nothing reads yet ends its row with `until` and the work that will read it, and Core makes no key of such a row of `[reader]`.
- **Its control:** a line of its page in `verbatim-settings/src/pages.rs`, and its label in `verbatim.ftl`. One that is read and has no control is listed in `NO_CONTROL` there with the reason, and one marked `until` has neither; a test asks for exactly one of the three.
- **Documented:** `books/dev/src/reference/settings-format.md`, which a test holds to have every setting.

## A fact that a rule can name

Whether it may be added comes first: [the rules of extensions](../design/extension-rules.md#what-stops-this-becoming-a-programming-language) say what a new one needs and which were refused. The same holds for an action.

- **Of a window:** its field in `RawWindow` (`verbatim-model/src/window.rs`), its read in `verbatim-window-facts/src/answers.rs`, and its row in `window_facts!` (`verbatim-rule-types/src/further.rs`), whose docs say what a fact told by the program or by Windows itself needs. It then serves a rule on a window and one on a control.
- **A text of a control:** its row in `texts!` (`verbatim-rule-types/src/texts.rs`), in the group of who has it. A rule file can set and clear one under `Spoken` with no more, and its row says whether UI Automation gives it for every control, where `missing` is then refused. One under `Listener` is judged by the listener with no more; `source` (`verbatim-core/src/machinery/settings_apps_and_rules/rules/source.rs`) says where Core gets a fact, and at which moments; `done` there, what Core does for a rule, which the code that does it matches on. The property that holds it is a row in `verbatim-model/src/property/table.rs`. A text that UI Automation's events bring, `Event` in its row, is in `UIA_CACHED` (`verbatim-protocol/src/peer/tell/event_kinds.rs`), which a test compares, and a field of `ElementFacts` (`uia_events.rs` in Core), which answers it in `ElementFacts::answer` (`event_judging.rs` beside it). That list is not added to for an extension, since a changed registration fails every recording: a text that is not there is known at the event's `Turn`.
- **A yes or no of a control, or of an MSAA focus before it is accepted:** its row in `flags!` (`verbatim-rule-types/src/flags.rs`), under `Control` or `Focus`, and what answers it. Its words say what it says of the control, `Asks` for one read on demand, and for a control's also when each interface has it; every one of a focus is known by the one read before the focus is accepted. `source` asks where Core gets a control's, and a rule that names one with no source is refused by its name. A built-in refusal that names one is judged by Core, not the listener, unless `by_msaa` or `by_uia` (`verbatim-extension-rules/src/early.rs`) says otherwise, and neither is asked about a new one.
- **A fact that only an event has:** its name and its type of test in `verbatim-rule-types/src/event_facts.rs`; what the parser knows of it in `verbatim-extension-rules/src/event_facts.rs`, which also says which kinds of event have it; what the event says in `verbatim-rule-matcher/src/happened.rs`; where the listener takes it from in `verbatim-reading/src/event.rs`, or `verbatim-reader-process/src/win_event.rs` for an MSAA event; `source`; and its answer in `RuleEvent::answer` or `happened` (`verbatim-core/src/machinery/commands_and_events/event_judging.rs`), by which an event tells a rule everything, as it arrives and at its turn. The compiler asks for each.
- **Any other fact of a control:** its row in `facts!` (`verbatim-extension-rules/src/names.rs`), whose words say when it is known and what it says of the control; and its type of test, a variant of `ObjectFact` (`verbatim-rule-types/src/rule.rs`). The compiler then asks how it is parsed, how it is asked and answered, and where Core gets it, in `source`.
- **Tests and documents:** a good and a bad file in `verbatim-extension-rules/tests/integration/cases/`; `books/extensions/src/reference/matchers.md`; and [the rules of extensions](../design/extension-rules.md), "What can be matched".
- **Example:** the window's control id, `WindowControlId` in `window_facts!` and `control_id` elsewhere.

## A property that a rule can correct

- **Named:** its field in `Changed` (`verbatim-rule-types/src/rule.rs`) and its key and value in `verbatim-extension-rules/src/action.rs`. One that `clear` alone can empty is a word of `Cleared` there, and its field a flag. For one that can copy a text, nothing asks for two places: `copies` (`verbatim-rule-matcher/src/lib.rs`), which has the text read and puts it in `Copied`, and without which the rule loads and does not make that change; and `copy_is_identified` (`rule_parser.rs` of `verbatim-extension-rules`), which refuses a copy from another control in a rule that does not say which controls it is about.
- **Corrected:** its variant of `Makes` (`verbatim-core/src/machinery/focus/rule_rounds/controls.rs`), which `made` there has to make of the field, since it takes `Changed` apart by name; the matches of `Makes` ask for what it makes of the control and what a report tells of it; and how `Presented` takes it (`verbatim-core/src/features/announcement.rs`).
- **Told by a report:** its variant of `PropertyChange` (`verbatim-control-protocol/src/state.rs`), with its line in `src/pinned.rs`, `PROTOCOL_VERSION` raised, for which nothing asks, and its words in `verbatim-inspect/src/report.rs`.
- **Tests and documents:** a good and a bad file in `verbatim-extension-rules/tests/integration/cases/`; a row in `verbatim-core/src/tests/rules/controls.rs`; `books/extensions/src/reference/rules.md`.
- **A text** is less: its row in the first group of `texts!` (`verbatim-rule-types/src/texts.rs`), which gives it a variant of `SpokenText`, and then `rule_rounds/controls.rs`, the protocol and the report, as above. The parser and the matcher take it with the others.

## An action on an event or a window

**On an event:**

- **Named:** its word in `EventWord` (`verbatim-extension-rules/src/action.rs`), or a key of `EventKey` there for one with a value of its own, such as `redirect-focus`; and a variant of `EventAction`, or of `FocusAction` for one on a focus alone (`verbatim-rule-types/src/rule.rs`).
- **Checked as it loads:** the compiler asks how it is parsed (`rule_parser.rs`), for which kinds of event it is (`only_for` in `kinds.rs`) and at which moment it is judged (`Moment::latest` in `moment.rs`). It does not ask for a limit to one backend or to Verbatim's own rules, which `use-inner-window` has in `rule_parser.rs`. Nor, for a key, for the read of its value in `event` or for its place in `Action::all` (both in `action.rs`): without the first a rule that uses it is refused as saying nothing to do, without the second as not supported.
- **Carried out:** `done` (`verbatim-core/src/machinery/settings_apps_and_rules/rules/source.rs`) says what Core does by it at each moment, a variant of `Does`; at a moment with none, a file that uses it is refused as not supported. One done as an event arrives is a field of `Matched` (`machinery/commands_and_events/event_judging.rs`), which `rules` there takes apart by name. For any other, the matches of `Wanted` (`machinery/focus/rule_rounds.rs`) ask which rules are tried for it, and the code of its moment tries them: `machinery/focus/candidate.rs` for the object of a focus, `rule_rounds/changes.rs` for a change, `rule_rounds/controls.rs` for the turn that commits a focus. Clippy refuses a `Wanted` that nothing tries.
- **Told by the log:** its variant of `Ruled` (`machinery/reducer/decisions.rs`), noted where it is carried out, for which nothing asks.
- **Example:** `use-inner-window`, `UseInnerWindow` and `UsesInnerWindow` in the code.

**On a window:**

- **Named:** its key in `WindowKey`, what it does in `OnWindow` and its value in `WindowAction` (`action.rs`), and a variant of `WindowRule` (`rule.rs`). Nothing asks for the read of the value, in `window` there: without it a rule that uses the key is refused as saying nothing to do.
- **Carried out:** `verbatim-rule-matcher/src/windows.rs`, whose matches take each rule apart by name; and whether it may name the program's version, which its reader then waits for, in `verbatim-reading/src/platform/seen.rs`. Its key also goes in the list of a window's actions in `Core::supported` (`machinery/settings_apps_and_rules/rules.rs`), for which nothing asks: without it every file that uses it is refused as not supported.

**Tests and documents of both:** a good and a bad file in `verbatim-extension-rules/tests/integration/cases/`; the moment's file under `verbatim-core/src/tests/rules/`, or `verbatim-rule-matcher/src/tests/windows.rs`; `books/extensions/src/reference/rules.md`; "Actions" in [the rules of extensions](../design/extension-rules.md#actions); and the NVDA pattern it stands for in [the table](extensions.md#from-nvdas-pattern-to-a-rule). Nothing asks for a document.

## A step that reads text

- **Declared:** its row in `steps!` (`verbatim-protocol/src/peer/batch.rs`), with what it is asked, what it answers and what it needs. A point that later steps can start from is a variant of `PointOf` there. An answer of a new type has its type beside the others', in `text_answers.rs` or `fields.rs`. A step marked `by_hand`, whose answer's type depends on what the job reads, also has the form a job asks it in in `verbatim-protocol/src/peer/questions/step.rs`.
- **Run by calls, and planned for a remote program:** `verbatim-reading/src/execute/steps.rs`, a file of its own under `execute/` for a longer one. What each of these files asks of a step, and the one thing there that the compiler does not ask, is in `programs/table.rs`, "Adding a kind".
- **As a remote program:** its shape and answer in `verbatim-windows-calls/src/api/program.rs`, and the program in `verbatim-reader-live/src/program/steps.rs`. One that no remote program does leaves these two out.
- **Tests:** its shape in `verbatim-reader-live/src/program/tests.rs`; its rules in `verbatim-protocol/src/peer/tests/steps.rs`; its row in `verbatim-protocol/matrix.txt`; and `verbatim-api-matrix/src/contract/step_<step>.rs`, which compares the program with the calls, by an arm in `contract/mod.rs`. One that no remote program does joins those with no shape in the first, and has `verbatim-api-matrix/src/uia/step_<step>.rs` in place of the last.

A new kind of step is a change to Core's protocol, which Dickson decides first.

## A call of Windows'

These are the files of a call that replayed code makes. One that no replayed code makes takes fewer: [What a developer writes](../../books/dev/src/explanation/design/replay.md#what-a-developer-writes).

- **Declared:** its line in the `api!` list of its API (`verbatim-windows-calls/src/api.rs` or the module of the API under `api/`), with whether it reads or acts. Recording and replay are made from the line. A call about a process joins `ProgramApi`, in `api/others.rs`, if it may wait for the disk: a callback has `ProcessApi` and not that.
- **Made:** for a call about windows or processes, in `verbatim-win32/src/system.rs`, which `forward!` in `verbatim-reader-live/src/lib.rs` passes on and so names again; in `verbatim-reader-live`, `src/lib.rs` for `ProgramApi` and the `WinEvent` hook's, `src/uia.rs` for UI Automation's, and `src/msaa.rs` for MSAA's and IAccessible2's; and in `verbatim-core-live/src/shell.rs` for the shell's. The unsafe call itself is in its wrapper's crate, such as `verbatim-win32`.
- **Scripted:** in each stand-in that implements the API, among them `verbatim-windows-calls/src/api/desk.rs` and `verbatim-scenario-replay/src/world/tests.rs`. The compiler names them, but not the readers' scripted windows, `verbatim-reading/src/scripted/windows.rs`, which answer each call made for every window.
- **Example:** `control_id` of `WindowsApi`.

## A request of the control protocol

- **Declared:** in `verbatim-control-protocol`, the client's request and its reply in `src/lib.rs`, with `PROTOCOL_VERSION` raised and what the version adds in its docs, for which nothing asks; the types of a report in `src/state.rs`; what travels to Core, in `Asked` (`src/asked.rs`); and the pinned text of both in `src/pinned.rs`.
- **Passed to Core:** `verbatim-control/src/plane/serving.rs`, then `verbatim-core-shell-logic/src/items.rs` for one that steps Core, or, for one that only reads its records, `verbatim-core-shell/src/control.rs`, by a method of `Steps` (`verbatim-core-shell-logic/src/serve.rs`).
- **Answered:** in Core, `ControlInput` in `machinery/reducer/harness.rs` and the code that does it; what the client is told is said by the answer's own type (`ForClient`).
- **Asked by a developer:** `verbatim-inspect`.
- **Documented:** `books/dev/src/reference/control-protocol.md`, and `books/dev/src/how-to/inspect.md` for what `verbatim-inspect` shows.

The control protocol is a public contract, so Dickson decides its change first.

## A request to the test agent, or an action of a scenario

- **The agent's:** its variant in `verbatim-agent/src/protocol/request.rs`, with `AGENT_PROTOCOL_VERSION` raised, for which nothing asks; its answer in `reply.rs` beside it if it has one of its own; its arm in `server.rs`, and the work in the module it belongs to. The client sends one that is only carried out by `done` (`verbatim-e2e/src/agent_client.rs`); one with an answer has its method under `agent_client/`.
- **A scenario's:** its line in `actions!` (`verbatim-scenario/src/scenario/action.rs`), with its word and how what follows it is read; what a scenario with it must hold, in `verbatim-scenario/src/scenario.rs`; and what it does, in `verbatim-e2e/src/scenario_file.rs`, with the work under `verbatim-e2e/src/scenario/`. A fault's word is a line of `faults!` in the first of them; a new fault of Core's is also raised by Core, and named in what asks it to.

## How a job speaks or stays silent

- **Words of your own:** `cx.say([Span::message(Message::…)])`. [Composing speech](speech.md#composing-speech) has the other spans. An example is `say_item_count` (`control_behaviours/iaccessible/sys_tree_view32.rs`), a whole handler.
- **A control, or one property of it,** as NVDA's `speakObject` and `speakObjectProperties`: `speak(cx, on, presented, Reason::…)` (`features/announcement.rs`), which also remembers what was said, so that the next change is compared with it. For a control known by its number, such as the navigator object, `speak_object` there reads it and says it.
- **Speech that is stale once the focus leaves:** `cx.say_about(&focus, …)`. `speak` chooses it by its reason.
- **A theme's sound or words:** `cx.indicate(Earcon::…)`, as `goes` does (`features/review/navigator.rs`). The theme decides which; the job never does.
- **Nothing:** return, `Ok(())` from a command and `Ok(Verdict::Pass)` from a handler. `Verdict::stop(Because::Overridden(Is::…))` also keeps the handlers after it, the default among them, from speaking, as `value_change` does (`features/progress_bar.rs`).
- **Which key cuts it:** any key that cuts speech, pressed after the job joined the queue, even while it waits. There is nothing to write for this. A theme's sound is cut by none. `cx.stop_all_speech()` stops what others said.

## How a job asks about a control

- **One fact of the focus:** `cx.one(&node, Read::<Set>::of).await?`, where `Set` is declared with `property_set!`; copy `say_item_count`. A command is given the node by its scope. A handler takes it from `On::Focus(focus)` with `focus.node()`, which is `None` when there is none to ask. A property in the answer has its own result: `.or_empty()` takes a failed one as none, as most of NVDA's getters do.
- **Several facts that one decision needs:** one plan, since every request is a trip to another process and back, and separate answers may be of different moments. Start with `focus.plan()`, add steps, `cx.ask_node(plan).await?`, then `got.get(…)` for each; copy the start of `caret` (`features/editable_text.rs`). One unit of text is `cx.one_text(focus.plan(), at, unit)`.
- **Another control, whole and corrected:** `object::presented(cx, on)` for the one an event is about, and `presented_now(cx, number)` for one kept by its number, both in `machinery/object.rs`. An element that an event brought, with a set of your own for it and its parent: `cx.read_event::<Set, ParentSet>(element)`.
- **Which program a control is of,** NVDA's `processID`: the focus's is `core.focus().focused()?.program()`, and a UI Automation event's of the desktop's its `program_key()` (`uia_events.rs`). Each is the process that serves the element, which differs from the window's for a web page in a host, and in a console window the one that owns the window. Copy `SpokenIn::has_focus` (`event_data/carrying.rs`), read by `cx.read_for`, for NVDA's `self.appModule != api.getFocusObject().appModule`. A focus that an outpost read, and no UI Automation event told, has its window's owner, since no answer says which process serves the element. The process in an event's `told_in()`, and a window's `process`, are for asking a reader alone.
- **A window:** `cx.ask(&window, step)` with its `NodeWindow`.
- **Parents, children or siblings:** one step that the reader walks whole, as `path` in `machinery/navigator/moves.rs`. Ask in a loop only where Core must judge each answer before the next, as `text_of` does (`machinery/object/dialogs.rs`).

The steps there are, in `steps!` (`verbatim-protocol/src/peer/batch.rs`). What a reader may decide is in [the page on readers](readers.md#what-a-reader-may-decide).

## What a wait gives when it fails

No failure ends a job by itself. The wait returns an error, and `?` makes it a `GaveUp`, which ends the job with nothing said, its key sent on and a line logged. In a handler that also ends the event, so the handlers after it do not run. Where NVDA goes on after a failed read, use `.or_empty()` or `match`, not `?`.

- **`Unanswered`** (`verbatim-protocol/src/peer/failure.rs`) is for a whole request. `NotThere`: the control or its program is gone. `NotResponding`: its time is up, or its window hangs. `ReaderEnded`: the process that asks for Core ended. `Left`: the user has gone on to another window while the wait held up something newer. `Malformed`: a defect of ours.
- **`StepFailed`** there is for one step of an answer, as when a call into the application failed. `NotRead`, which `cx.one` gives, is either of the two.
- **To tell the user,** copy `moved` (`machinery/navigator/moves.rs`) and its caller `goes`: a program that does not respond has the theme's `AppNotResponding`, one that is gone is as no object, and the rest stay errors. `Left` is never spoken of. Events say nothing of a failure; commands do where NVDA does.

## Whether it is still the same control

- **The focus:** keep the `FocusHandle` or `FocusNode` and ask `cx.is(&focus)` after each wait, NVDA's `==` with the focus object. It is true again when the same control is focused again. Ask anew each time and never keep the answer: in tests and replays, and in them alone, Core logs as a defect a job that acts after a wait on what it read before it.
- **A place in one focus's ancestry** means nothing in the next: ask `cx.still(&kept)`.
- **Before speaking** of the focus no check is needed with `cx.say_about`. A plain `cx.say` after a wait has none, which is right wherever NVDA has none.
- **Two controls,** neither of them the focus: `Identity::same`, never their names or node numbers.

The test to read is `a_kept_focus_is_the_focus_while_its_control_is_and_still_only_in_its_commit` (`tests/focus/kept.rs`).

## What the rules of extensions have corrected

- **Use `Presented`** for what is said or decided of a control: `change.presented()` in a change's handler, or what `object::presented` and `presented_now` give. It is what was read, then what behaviours override, then what the rules correct (`Presented::of`, `features/announcement.rs`). A handler never asks about rules.
- **A read of your own is not corrected:** what `cx.one`, `cx.ask` and `cx.read_event` answer is the application's word. Do not say a name or a role from one.
- **A change that a rule refuses** never reaches its handlers.

## What is kept of a control

- **Kept:** the focus, its ancestors, the foreground and the navigator object, in one table (`machinery/tracked_controls.rs`). Each has what was last read, the rules' corrections, what was last said and its node. A foreground that was read apart from the focus has its identity and its window alone. It goes when the last of those leaves it; its node goes earlier if its reader ends. The read of a change of the focus or of an ancestor updates that one property, and the role too for its states, and a failed read leaves each as it was.
- **Not kept:** any other control that an event is about. It is read for that event, and goes with the job.
- **A fact of your own about the focus,** kept between events: see "A behaviour of the focus". A `ControlNumber` keeps nothing alive, so a lookup by one can find nothing. Other records are in [the page on state](state.md).

## How a unit test of Core is written

Tests are in `tests/`, with `Rig` (`tests/rig.rs`) as Windows, the readers and speech. Each call gives what Core did, as lines, all of which a test must expect: `["say new"]`, `["ask 40 Read"]`, `["play AppNotResponding"]`, or `.nothing()`. A message shows as its variant's name, and 40 is the application `APP`.

- **UI Automation:** copy `a_change_says_what_the_control_is_as_it_is_handled` (`tests/events/changes.rs`). `first` focuses control 1, `rig.last(APP)` is its watch, and `property_now` (`tests/events/values.rs`) tells a change and answers its read. `gains` (`tests/inputs.rs`) focuses another; `rig.heard_pumped` there tells an event of the whole desktop.
- **MSAA:** copy `an_item_focused_again_after_its_change_is_told_says_the_change_alone` (`tests/msaa/items.rs`), with its `item`, which makes the control, `focused_as` and `states_told`.
- **A command:** copy `a_move_says_the_object_there_or_that_there_is_none` (`tests/navigator.rs`), which also has each way an answer fails.
- **An answer:** `rig.answer(APP, answered([StepOutcome::Done(…)]))`, a control made by `identified(number, window, answers::<Set>([has(PropertyId::…, …)]))`.
- **A failure:** of one property, `property_read` with `Err(AppFailure::TimedOut)`; of a step, `StepOutcome::Failed`; of the whole request, `Outcome::NotResponding` or `Outcome::NotThere`.
- **A setting:** `describing` (`tests/descriptions.rs`).

## Which test and recording notice a change

- **Which kind of test** is for which fault: [the testing standard](../../books/dev/src/reference/testing.md#each-kind-of-fault-has-one-home).
- **Unit tests:** search `tests/` for your handler's event or command, and for the words, as `"say …`. To be sure that one notices, break the rule on purpose and run them.
- **Recordings:** each scenario has its folder under `features/<feature>/scenarios/`, with what Verbatim says in `snapshot.txt` and NVDA in `nvda.txt`. Search the snapshots for the words, then run `cargo xtask scenario replay <name>`. `cargo xtask check` replays all of them when Core or a reader changed.
- **One more, one fewer or a different question to an application** fails the replay of every recording where it is asked, though the speech is the same. Say so in the report: [those are recorded again](../../books/dev/src/explanation/design/recording.md#what-a-changed-build-is-tested-on).
