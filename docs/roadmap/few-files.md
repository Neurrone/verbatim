# Changes in few files

The codebase prepared so that a change which adds one thing touches few files: a property, an event, a setting, a command, a request, a rule. It comes before the rest of [rules-only extensions](rules-only-extensions.md) (Dickson, 2026-12-29).

## The cause

Where one small thing crosses many layers, most of the files it changes hold nothing of it: each layer keeps its own list of the kinds of thing that pass through it, even where it only passes them on. This has four forms, and the phase removes each wherever it stands, not only for the kinds of change listed below (Dickson, 2026-12-29):

- **One list written again in each layer.** One declaration generates every layer's form of it.
- **What is so of a kind, asked in a `match` far from it.** The kind's declaration answers it, once, and the compiler still asks its author.
- **Code that only passes things on, naming what it carries.** It carries one whole value and names nothing inside: facts that belong together are one type, and an act travels as itself.
- **Tests that spell out what they do not test.** They start from defaults, and one builder for each machine makes it, so that a type replaced or a constructor changed edits no test of something else.

A wide change is not always this: most of a wide change's files hold its own logic and tests, and some changes, such as a new lifecycle or a trait that every saved type must have, are rightly wide once.

The easy way to add a thing is then the right one, so nothing measures or polices it: no scan and no report (Dickson, 2026-12-29).

## Rules

- The aim is about 5 product files for a change that adds one thing, with its tests and documents reported beside them, and at most 15 files in all (Dickson, 2026-12-29). One file is not reachable, since Windows' code and the logic are in separate crates. Each file holds something of the change; none only passes it on or repeats it, and no test of something else changes.
- A kind of change is judged by adding one, whole and working, before and after its preparation: real work of the phases to come, nearest first, with the reads, conditions, order and tests that it needs, and nothing made up (Dickson, 2026-12-29). A count made by reading alone has been wrong by three times. For a design, its data types and function signatures are compiled alone, and the files the compiler names are counted; then the tests are run, since one that states today's list or rule fails only there, and documents are added by hand.
- A lower count never costs the architecture's invariants or the crates' boundaries: where it could fall only by bending one, the count stays, and the reason names the invariant (Dickson, 2026-12-29).
- That nothing on the roadmap needs a kind of change yet is no reason to leave it wide, since rules and later code serve applications nobody has thought of (Dickson, 2026-12-29).
- Speech, calls into applications and the messages to readers stay as they are. An invalid state stays impossible to write, and each fact has one owner.
- A test that is changed still catches every fault its old form caught: each is listed and tried.

## The work

Each item lands by itself.

### A property

- [x] Tests of a focus's facts start from an empty set, so that a new fact edits none of them.
- [x] A property's row says how UI Automation reads it, and MSAA where one plain call answers.
- [x] MSAA's texts are one read that names its text, in place of a variant for each and two copies of the list of texts (Dickson, 2026-12-29).
- [x] What is said of a property is stated once: its words in the list of those said plainly, and its place in NVDA's order in Core. Properties said with no words of their own have a form too.
- [x] A plain read in the real-API matrix is a row of a table, for each API, and needs no line in `matrix.txt`; mockapp's plain answers come from its fixture. Each row keeps its named tests.
- [x] Tests of the matrix that repeat another's check are merged into it.

### Other kinds

- [x] What Core does outside its thread, and what comes back, travels whole from its declaration to the place that does it: the replay and the tests name no single act, effect told or answer that they only pass on, and the shell's logic names one only to say its route, which Core may not name, and makes one itself, the end of a strayed child.
- [x] What the replay keeps of Core's state a second time is found, and each copy goes or has its reason.
- [x] The code between a control's record and the handle that outlives a wait (`Control` and `ControlRef`, `crates/deterministic/verbatim-core/src/machinery/`) names none of the facts that both hold.
- [x] A setting is declared once: its field, default, key and NVDA's name, then its range check. The settings file's format does not change. The box in the dialog stays in the pages' table.
- [x] What Core does with each of NVDA's events is one row (`nvda_events!`, `crates/deterministic/verbatim-core/src/machinery/commands_and_events/event_names.rs`): its name, the rule of `shouldAcceptEvent` that is its own, and the list of handlers run for it. A kind's row says which of the names it goes by, whether NVDA tests it, and whether its handlers are run yet.
- [x] Rules are asked about a window, as it was read, not about its class and control id apart, so that a new fact edits no caller that holds a window as it was read. The name of the window's program is still given beside it: it chooses which modules' rules are asked, before any is judged, and it is read from the process, not the window.
- [x] What a rule can name of a window as Windows tells it is one type that travels whole (`RawWindow`, `crates/deterministic/verbatim-model`), and the rules' format states each fact beside the classes in one row (`window_facts!`, `crates/deterministic/verbatim-rule-types`).
- [x] What Windows tells of a control's window is one property (`RawWindow`), so that a new fact of a window is its field, its read and its row, for a rule on a window and on a control alike.
- [x] A kind of reading step is declared once: what it needs is stated there, and each crate has the code of the steps in one place. A text read and then its controls and formatting are one mechanism, for a unit and for a range.
- [x] A request of the control protocol travels whole from the plane to what answers it, as one type of the protocol's crate (`Asked`), and what Core answers says itself what the client is told. The protocol's form does not change.
- [x] A text that a rule can name of a control is one row (`texts!`, `crates/deterministic/verbatim-rule-types/src/texts.rs`), and every other fact's row says when it is known and what it says of a control, so that none is left out unseen.
- [x] A yes or no that a rule can name of a control or a focus is one row (`flags!`, `crates/deterministic/verbatim-rule-types/src/flags.rs`), which also says whether it is read on demand, and it is asked and answered by its name. What one more fact of an event needs of the parser is in one file, and so is what it needs of the matcher.
- [x] The faults injected for tests have one list (`faults!`), and so have a behaviour of a control (`behaviours!`), a scenario's action (`actions!`) and the roles.
- [x] Measured, then narrowed the same way: a kind of event already told that comes to be spoken; a command of Core's with held work. The clipboard's report is an extension's, so what it takes is counted once the extension host is there.
- [x] What every event carries (its time and trace) is one value, and so is the head of every request (its number, trace and deadline).

### Tests and documents

- [x] Core's tests name each child and each request by whose it is, so that no test depends on which numbers Core minted, and a press has a helper with defaults (`Key`, `crates/deterministic/verbatim-core/src/sim.rs`).
- [x] A test covers the readers that have not answered when a waiter's time runs out (`outstanding`, `crates/deterministic/verbatim-core/src/machinery/reducer/harness.rs`).
- [x] The prediction of what each rule reads went: only tests called it, and the matcher knows what it asks. The moment each rule is judged at stays. The warning on a `refuse` with `not` was never built: it belongs to the lines that the log is to say as rules load.
- [x] No document holds a number or a remark that every later change must edit: a page names the declaration or the test that holds it.
- [x] What each kind of change touches is written once, beside the porting map, as the files an author opens ([the page](../porting/changes.md)), with what neither the compiler nor a test asks for.

### Left as they are

Dickson chose on 2026-12-30 that these repetitions stay, since each is rare or costs more to join than to repeat:

- A Windows call about a window or a process, named again where `verbatim-reader-live` passes it on.
- The four stand-ins of the shell's calls (`ShellApi`), until the review phase's click, with which they become one.
- A tree's directions, which four types name.
- Core's faults for tests, which each place that carries one names.
- The mixer's store, where a sound is added, started, dropped and released in separate places.
- The number, trace and deadline of a request, in `RequestHead`, `Ask` and `Ping`.
- The names of the recording's levels, in `verbatim-protocol` and `verbatim-scenario`.
- A sample window, in the tests of the matcher and of the protocol.
- What a UI Automation event brings, in a fact's row and in `UIA_CACHED`; a test compares them for the texts.

These kinds of change stay above about 5 product files, and within 15 in all where the whole was counted, since each file holds a part that is its crate's own (Dickson, 2026-12-30): a request to Core, 7 and the files of the facts it brings; a step that reads text, 7; a behaviour that holds something of the focus, 8; an action of a scenario with its request to the test agent, 8; an event new to the protocol, about 9, by reading alone. The first fact of a control that is a number takes about 8, and makes the list that later ones join.

## Verification

- For each kind, the real work added after its preparation, with its files by name.
- `cargo xtask check`, the whole real-API matrix, and the live scenarios for what the shell does.

## Exit

- Each kind above takes about 5 product files and at most 15 files in all, or Dickson has ruled on the reason it does not.
