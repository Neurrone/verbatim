# Changes in few files

The codebase prepared so that a change which adds one thing touches few files: a property, an event, a setting, a command, a request, a rule. It comes before the rest of [rules-only extensions](rules-only-extensions.md) (Dickson, 2026-12-29).

Of 46 finished changes that added one thing, the median touched 24 files. About a fifth of their file edits held the thing; half only passed something on or repaired a test of something else.

## Rules

- The aim is about 10 files, and 15 at most, with tests and documents counted (Dickson, 2026-12-29). Each file holds something of the change; none only passes it on or repeats it, and no test of something else changes.
- A kind of change is judged by adding one: a made-up example, whole and working, before and after its preparation. A count made by reading alone has been wrong by three times. For a design, its data types and function signatures are compiled alone, and the files the compiler names are counted; then the tests are run, since one that states today's list or rule fails only there, and documents are added by hand.
- That nothing on the roadmap needs a kind of change yet is no reason to leave it wide, since rules and later code serve applications nobody has thought of (Dickson, 2026-12-29).
- Speech, calls into applications and the messages to readers stay as they are. An invalid state stays impossible to write, and each fact has one owner.
- A test that is changed still catches every fault its old form caught: each is listed and tried.

## The work

Each item lands by itself.

### A property

- [ ] Tests of a focus's facts start from an empty set, so that a new fact edits none of them.
- [ ] A property's row says how UI Automation reads it, and MSAA where one plain call answers.
- [ ] MSAA's texts are one read that names its text, in place of a variant for each and two copies of the list of texts (Dickson, 2026-12-29).
- [ ] What is said of a property is stated once: its text and its place in NVDA's order. Properties said with no words of their own have a form too.
- [ ] A plain read in the real-API matrix is a row of a table, for each API, and needs no line in `matrix.txt`; mockapp's plain answers come from its fixture. Each row keeps its named tests. Tests that repeat another's check merge then.

### Other kinds

- [ ] An act that Core hands to another thread goes through one method, which the shell, the replay and the tests each write once.
- [ ] A setting is declared once: its field, default, key and NVDA's name, then its range check. The settings file's format does not change. The box in the dialog stays in the pages' table.
- [ ] What Core does with a kind of event is one row: whom it is accepted from and what it becomes.
- [ ] Rules are asked about a window, not a program's name, so that a new fact of a window edits no caller.
- [ ] The further facts of a window, beside its class and control id, are one type that travels whole, and the rules' format states each fact it can name in one row. A new fact of a window that a rule can name takes 39 code files today; with the first of the two and the item above it, about 14, and a new Windows call and its rule come on top. The row is measured before either is built.
- [ ] What a kind of reading step needs is stated where the step is declared.
- [ ] A new Windows call is declared, made and scripted once each: a macro writes what `verbatim-live` only passes on, and the tests share one stand-in that still refuses a call nobody scripted.
- [ ] Measured, then narrowed the same way: a new event kind that is spoken; a request of the control protocol; a new kind of reading step; a command with its phrase.
- [ ] What every event carries (its time and trace) is one value, and so is the head of every request (its number, trace and deadline).

### Tests and documents

- [ ] Core's tests name the end of a process by one helper that looks its generation up: 84 tests write generation numbers today, and one more process at start-up would change them. `Press::new` has a helper with defaults.
- [ ] A test covers the readers that have not answered when a waiter's time runs out (`outstanding`, `crates/verbatim-core/src/machinery/harness.rs`).
- [ ] The prediction of what each rule reads (`crates/verbatim-extension-rules/src/reads.rs`) goes: only tests call it, and the matcher knows what it asks. The moment each rule is judged at, and the warning on a `refuse` with `not`, stay.
- [ ] No document holds a number or a remark that every later change must edit: the count in [the rules' readme](../porting/rules/readme.md), and what [the rules of extensions](../design/extension-rules.md) say Verbatim does "today", which moves to the code or goes.
- [ ] What each kind of change costs is written once, beside [the porting map](../porting/map.md), as the files an author opens.

## Verification

- For each kind, the made-up example added after its preparation, with its files by name.
- `cargo xtask check`, the whole real-API matrix, and the live scenarios for what the shell does.

## Exit

- Each kind above takes at most 15 files, or Dickson has ruled on the reason it does not.
