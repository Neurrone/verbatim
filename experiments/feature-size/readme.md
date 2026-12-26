# What a feature costs in lines

How many times NVDA's source lines three features built in the skeleton phase cost, for [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md)'s target of two. Counted at commit 3d022c166 against NVDA at 732d1ce2f, by reading only (2026-12-26). Paths, names and line numbers here and in the lists are those of these two commits. The target is of what a feature adds to the code that exists; what is counted here is all the code that only the feature uses.

The first feature is to be counted again before anything is built on its figures: UI Automation's told values, 662 lines with some tests, were deleted the same day (d6c3919fc), after which a UI Automation change is read as Core handles it.

## Result

No feature meets the target on the code that is its own. The own code is 3.6 to 7.4 times NVDA's. Counted with everything shared, the first two are near 2 to 2.5, because NVDA's shared code there is 9 and 17 times its own part, and hides it.

- A change on a focused classic control. Own: 767 lines against 103, 7.4 times; without what goes beyond NVDA 729, 7.1 times. With the shared part: 4,526 against 1,835, 2.5 times; without beyond 4,408, 2.4 times.
- A selection's changes in an edit field. Own: 930 against 155, 6.0 times; without beyond 623, 4.0 times. With shared: 3,622 against 1,583, 2.3 times; without beyond 3,160, 2.0 times.
- The table and headers of a focused cell. Own: 433 against 68, 6.4 times; without beyond 245, 3.6 times. With shared: 1,058 against 173, 6.1 times; without beyond 657, 3.8 times. Nothing of it is spoken yet, so this is the cost of half a feature.

## The rule

- A code line is a line that still holds something after comments, docs and docstrings are taken out. Attributes, decorators and lines of brackets alone count. Imports and module declarations are not in the lists, on either side. A line in two lists of one feature counts once, in the first.
- Own means code that exists only for this behaviour, in every crate. Where a behaviour's code serves both UI Automation and MSAA, it is own on both sides.
- Shared means another feature runs it now: the way in of any WinEvent, running an event, reading a control's properties, a control's words, reading a selection and a text.
- Left out on both sides, as each process's infrastructure: pipes and serialization, the queue's loop and async jobs, the workers and the step loop of a batch, building and running a remote operation, recording and replay, registering events, making a focus and its ancestors, the synthesizer; in NVDA core's pump, comtypes, `watchdog`, the automatic property getters, configuration. Of recording, only the declarations of the calls are counted, as beyond NVDA.
- NVDA's lines for what Verbatim does not do are taken out (class N below): braille, vision, a progress bar's beeps and words, the selected item of a controlled list, tables, details, placeholder and error message.
- There is no C++ helper on any of the three paths in NVDA.
- Classes in the lists: O own; OX own and beyond NVDA; S shared; SX shared and beyond NVDA; N not in Verbatim; SAID spoken by NVDA and not by Verbatim.

## What the definitions leave open, and the reading taken

- ADR 0007 does not say how to count a line. Rust's formatter gives closing brackets lines of their own. With bracket-only lines dropped on both sides, own: first feature 585 against 100, 5.9 times; second 744 against 155, 4.8 times (488, 3.1 times, without beyond); third 351 against 66, 5.3 times (196, 3.0 times, without beyond).
- It does not say whether NVDA's lines for missing behaviour count. Putting back the 53 own lines of braille, vision, beeps and the controlled list gives the first feature 767 against 156, 4.9 times.
- "The feature's home" is not defined for code in `machinery/` or in the readers. Homes here are folders of `features/` and `objects/`; `machinery/focus/cells.rs` is taken as the third feature's home.

## A change on a focused classic control

Verdict: misses the target clearly, whichever way it is classified.

What the lines beyond two times are for:

- A type for each change, its accessors and its trait implementations (`machinery/what.rs:153` to 179, 225 to 235, 308 to 422, 440 to 506). NVDA passes the object itself. `NameChange`, `ValueChange` and `DescriptionChange` have the same shape and differ by the field they compare; only `ValueChange::states` is extra.
- Finding which kept control an event is about, from a record in place of NVDA's table of live objects: `machinery/focus/record/named.rs`, `machinery/events.rs:824`, `Focus::node_at`, `Foreground::is_named_by`, `met_again`. NVDA does it by one lookup in `liveNVDAObjectTable`. These lines keep NVDA's choice where two objects have the same ids.
- Reading only the property that changed and putting it into what is kept (`machinery/object.rs:183`), since Core holds no live object. NVDA's getters read on demand.
- Eight lists of what runs for an event (`features/events.rs:46` to 128), 61 lines, for eight handlers. NVDA finds the method by name.
- Whether a change was already said is worked out twice: once for hooks (`features/announcement.rs:393` to 422 and `diff` in `machinery/what.rs`), and once as it is spoken (647 to 667). `NameChange::heard`, `ValueChange::heard`, `DescriptionChange::heard` and `StateChange::lost` are read by tests alone today; they are for extension hooks and are counted beyond NVDA, 38 lines.

What could be simpler with the same behaviour: declaring the three alike changes by one macro, as `machinery/what/run.rs` declares how each is made. The three bodies are the same but for the field, so nothing changes. It would take perhaps 50 lines out (an estimate, not a count), which leaves the ratio above 6.

Only what a classic control needs, leaving out what UI Automation changes also run, is 337 lines against 78, 4.3 times (`v1c.txt`, `n1c.txt`).

## A selection's changes in an edit field

Verdict: misses the target. Without the remote program and the handling of hangs it is 4.0 times.

What the lines beyond two times are for:

- The remote program that compares and reads in one crossing: registers, instructions, their decoding, their shape as a recorded call (`verbatim-live/src/program/emit.rs:817`, `verbatim-live/src/program/mod.rs:251`, `verbatim-reader-rules-rewrite/src/programs/read.rs:180`, `SelectionAnswer`). This is most of the 307 lines beyond NVDA. The rest is a program that hung as it got the focus, and a later key's cut.
- The comparison exists in three forms: the program, separate UI Automation calls (`verbatim-reader-rules-rewrite/src/selection.rs:124`), and an edit control's offsets (`execute/edit_text.rs:238`). The choice of parts is one function for all three (`selection.rs:66`), but the program has to repeat it in instructions, since it decides inside the other process. That repeat is needed for one crossing; the calls are the fallback the rules require.
- The held selection as one state value in Core, and the job (`machinery/focus/record/selection.rs`, `features/editable_text/selection.rs`), 275 lines. NVDA has three fields and `speakSelectionChange`.
- The step's own message types, arms and rules in the protocol crate, about 25 lines: cheap, as the ADR allows.

No simplification is proposed: none was found that keeps both the single crossing and the fallback.

## The table and headers of a focused cell

Verdict: cannot be passed yet, and misses the target on what exists. The headers and the table are read before the focus is said, and Core drops the answers (`machinery/focus/cells.rs:122` and 123, `map(drop)`). `docs/parity/focus-announcement.md` line 31 says they are not said until the table port, and `docs/roadmap/focus.md` line 91 holds that work. NVDA's 56 lines that say them (`speech/speech.py` 2085 to 2152) are therefore not in the ratio. Including them would give 433 against 124, 3.5 times, which would flatter.

What the lines beyond two times are for:

- Many headers read by one program, each once (`values/table_facts.rs:37` to 96, `verbatim-live/src/program/elements.rs:243` to 372, `Platform::headers`), 188 lines beyond NVDA.
- Declaring three properties in five places: 21 lines in `property/table.rs`, and arms in `property.rs`, `props.rs`, `api_reads.rs` and `uia_values.rs`. NVDA's getter is the declaration.
- Asking for the focus and for each entered cell in one request, with each failure named (`machinery/focus/cells.rs`).
- NVDA writes the row's and the column's getter twice, 15 lines each; Verbatim has one (`header_text`).

The reads of the grid and the headers also run for the cells in a line of text, in both programs, so by the strict rule they are shared. They are counted as own because they are what the feature is. Taken as shared on both sides, own is 95 lines (`cells.rs` 72, `features.rs` 17, `focus.rs` 3, `object.rs` 2, `decisions.rs` 1) against 15 (`speech/speech.py` 794 to 799 and 1000 to 1009), 6.3 times: the verdict stays.

`cells.rs` also reads whether the focus is the only selected item, another feature. Its lines are apart where they can be; `Cells::read` and `ask` serve both and are counted here.

## The measure of a change

Files that hold own code. Shared declarations are lists or enums every feature adds a line to.

- Changes on a classic control: 23 files in 4 crates against 9 files in NVDA. In its homes (`features/announcement`, `features/progress_bar.rs`, `features/editable_text.rs`, `objects/iaccessible`) 8; shared declarations 5; outside 10, nine of them in Core's `machinery/`.
- Selections: 32 files in 8 crates against 6. In its home (`features/editable_text`) 2; shared declarations 11; outside 19.
- Cells: 20 files in 5 crates against 2. In its home 1; shared declarations 9; outside 10.

## Docs and tests, apart

Docs and comment lines beside the own code, Verbatim then NVDA: changes 143 and 13; selections 238 and 39; cells 84 and 1.

Tests: code lines the features' main commits wrote in test code and still there, by `git blame` (`blame.py`): changes 382 in 11 files, selections 1,769 in 36, cells 580 in 16. They include the API matrix, mockapp and scripted answers, and leave out scenarios and recordings, tests that existed before, and tests of later corrections, so each is a lower bound. NVDA's tests were not counted. One of its unit test files, `tests/unit/test_NVDAObjects_UIA.py`, names one of the functions searched for.

## How far to trust it

- The own lists were checked against `git blame` of the features' main commits: one for changes, eight for selections, four for cells. The product lines those commits wrote that no list holds are 21 for changes, 196 for selections and 73 for cells. The 196 are mostly the keys' record, reworked in 0cfc5f197, and the caret keys' code; the 73 mostly the headers of a text line's cells. If every one were own, selections would be 1,126 against 155, 7.3 times. The lists err low, in Verbatim's favour.
- The shared lists are a judgement about where a path ends, and are less exact than the own lists.
- Counted by one agent and not reviewed.

## Repeating the count

In this folder, with the `nvda` submodule of the main checkout at 732d1ce2f:

- `python -I count.py lists v1.txt n1.txt v2.txt n2.txt v3.txt n3.txt` prints each list's totals by class. With `-v` it prints each item too, with its lines.
- `python -I count.py outline <path>` prints the items of a file with their lines, to write a list from.
- `python -I blame.py` prints the check against `git blame`.

Another commit is counted by changing `REV` in [`count.py`](count.py), and the lists' line ranges with it. [`blame.py`](blame.py) names the features' commits.

The lists, each line a class, a file and its functions, types or line ranges:

- Changes: [Verbatim's](v1.txt) and [NVDA's](n1.txt); what a classic control alone needs, [Verbatim's](v1c.txt) and [NVDA's](n1c.txt).
- Selections: [Verbatim's](v2.txt) and [NVDA's](n2.txt).
- Cells: [Verbatim's](v3.txt) and [NVDA's](n3.txt).
