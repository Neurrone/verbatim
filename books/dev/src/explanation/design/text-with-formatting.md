# Text read with its controls and formatting

How Verbatim reads text together with the controls it is in and its formatting, as NVDA's `getTextWithFields` does (`nvda/source/textInfos/__init__.py:449`). The types are in [`fields.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-protocol/src/peer/fields.rs) of the protocol crate and [`format.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-model/src/format.rs) of the model crate, the read by calls in [`execute/formatted.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-reader-rules/src/execute/formatted.rs) of the readers' rules, and the remote program in [`program/fields.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-live/src/program/fields.rs) of `verbatim-live`.

Only the text is spoken so far. How the controls and formatting are corrected, compared with what was last spoken and said is the work of [the text phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/text.md), "Text with controls and formatting".

## The model

- **One request.** Core asks `ReadTextWithFormatting` for units of an element's text, naming the formatting its settings report and the properties it wants of each control. UI Automation alone answers it today.
- **One flat list.** Each unit's answer is its text and a list of pieces in reading order: a control starts, a run of text, a stand-in for a control that has no text, a control ends. An end closes the last control still open, so it names none.
- **Runs hold no text of their own.** A run is a place where the text's formatting changes, and has the whole formatting up to there. The chunk's text is the one copy, so runs cannot overlap or leave a gap. Controls are pieces of the list and not byte ranges beside the text, since a picture with no text would be an empty range, whose order among what touches it would need a rule of its own.
- **The list is checked once,** when it is made or decoded: balanced, in order, within its limits. Code that holds one never tests that again.
- **Raw facts.** The formatting is what the application says, such as a size in hundredths of a point, and a control's properties are read as those of any object. The reader never corrects or words them: corrections need rules, and wording depends on the user's language, and Core has both.
- **Two ways to read, one list.** A remote program reads a line in one crossing into the application, and goes on in another when it runs out of room. Separate calls are the fallback. Both give the same list, which the API matrix holds them to.

## Decided by Dickson, 2026-12-25

- **The answer is sent as a flat list, "but it should be consumed as a tree by our code and extensions, if needed".** A tree sent as one would fail for a page about 60 controls deep, since the message format stops at 128 levels; types in the component model's interface language cannot be recursive; and NVDA's speech, braille and browse mode all walk the list, some of them backwards.
- **The read with formatting is a request of its own,** and never a choice on `ReadText`. A request for a plain MSAA object's formatting, or one with the options that only terminals use, then cannot be written. A second, `ReadRangeWithFormatting`, comes with browse mode, which must read a whole link or table cell, and gives extensions the formatting of a range.
- **Core asks for controls and formatting before it speaks them,** so that the text phase needs no new recording of Notepad. This holds only while what is asked stays as it is, because a replay fails when a call asks for anything else. If the text phase finds a fact missing, Notepad's scenarios are recorded again then.
- **Reading with controls and formatting may cost more than a plain read.** What it adds is to be measured and reported to him; "Figures" says what was measured and what was not.
- **Corrections that only Word needs belong to Word's extension,** not to this read, which tests for no application.

## How each case is represented

For the line "Read the news today", where "the news" is a link and "today" is bold, the list is: a run to the end of "Read ", the link's start, a run to the end of "the news", the link's end, a run to the end of the next space, and a run to the end of "today", bold.

- **A range that starts inside a control.** Every control around the start comes first, outermost first, with the start edge `Earlier`. The object whose text it is is left out, as NVDA leaves out its root (`nvda/source/NVDAObjects/UIA/__init__.py:825`).
- **A range that ends inside a control.** The control is still ended, with the edge `Later`, so the list is always balanced. The edge `Unread` says that the source did not ask where the control ends.
- **Formatting changes.** Each run has its whole formatting, as each of NVDA's `formatChange` fields has. Core finds what changed. Neighbouring runs of equal formatting with no control's edge between them are one.
- **A character split between two runs.** A provider counts UTF-16 units, so formatting can change between the two halves of an emoji. The runs' texts are joined before they are decoded, and the whole character belongs to the later run.
- **A picture, or another control with no text interface,** is one piece, a `StandIn`, with its control and a run that marks its place. NVDA puts a space there and the name in the field's `content` (`nvda/source/NVDAObjects/IAccessible/ia2TextMozilla.py:324`); here the name is a raw property. UI Automation never gives one, since it does not say that a control has no text, so no source gives one yet.
- **A control whose range answers only itself,** such as a check box in UI Automation, is `LeafText`: its text is real and nothing else is inside. NVDA stops there too and still gives its text (`nvda/source/NVDAObjects/UIA/__init__.py:756` to 766), so a control with the text "OK" is spoken "OK".
- **A child that only touches the range** is left out, as in NVDA (`nvda/source/NVDAObjects/UIA/__init__.py:913` to 934). `GetChildren` also returns a child that ends where the range starts, or starts where it ends. So a control is answered only when some of its text is in the range, or when it is empty strictly inside it. An empty first or last child is dropped, as NVDA skips it.
- **Children that cannot be read.** One child that has gone while its parent still lists it makes `GetChildren` fail for the whole range. That range is then one run with its text whole and the failure as its formatting, inside the controls already open. The text is never lost; the controls inside that one range are, until the next read.
- **A control that goes during a read.** Its start and end are dropped and what is between them is kept. Of a stand-in, the run is kept.
- **Formatting that cannot be read.** One attribute that fails, is mixed or is not supported is `None`, as in NVDA. When all of them fail, the run's formatting is the failure itself, so that a failure is never taken for "no bold".
- **No text at all.** An answer always has a run: an empty document is one empty run.
- **Text that is too long.** A chunk is cut at the text limit of any chunk, at 2,048 controls or at 2,048 runs, whichever comes first. Ends are not counted, so the controls open at the cut can always be ended. A read of several units adds no unit once one of these is full.
- **Very deep text.** The controls that open a text take at most 1,024 places, so that there is room for the text. When there are more, the innermost are kept, the outermost are left out with their ends, and `outer_missing` is set.
- **A list that breaks a rule,** which would be a defect of the reader, is replaced by the unit's plain text in one run, and logged. No list can cost the text.

## Which text can be asked

- The step's subject and its controls are a `FormattedTextNodeRef`, an enum whose one variant is a UI Automation element. A plain MSAA object does not compile there, and another interface joins by adding a variant, with no change to the references a recording holds.
- `NodePlan::spoken_text` in Core (`machinery/control.rs`) is the one place that chooses. It asks `ReadTextWithFormatting` of an element and `ReadText` of a classic edit control, whose plain answer becomes one run with no formatting in no control. A feature gets the same type from both.
- It is asked for the unit spoken after a caret key and for the line at a focus. Text that is only compared, such as the line that each pass of a caret key's wait reads, stays plain, since otherwise every pass would pay. The selection at a focus, a dialog's text and a terminal's reads are plain too.
- `MoveBySentence` answers its sentence as bare text and asks for no formatting: the one planned user is an edit control's sentence keys, whose text has no controls.

## What is asked, exactly

- **Of each control,** the property set `TextControl` (`crates/deterministic/verbatim-core/src/features/reads.rs`): all that speech, braille and an extension's rule may name. So loading an extension changes no recorded call.
- **Its window's facts are in the set too,** all that Windows tells of the window that a rule can name, as one property, and the classes of its parent and top-level windows, because rules match on them and the control's reference holds none. Windows answers them with no call into the application. The window is the control's own, else that of the control around it, else the text's (Claude, 2026-12-25).
- **The set is the same for every UI Automation text.** Word and the browsers are to get sets of their own, which add to it, so that Notepad's request never changes for them. Core chooses the set, by the kind of the object whose text it is; the reader sees only the list it is sent.
- **Of the text,** a `FormatSet`, one bit for each setting of NVDA's document formatting that changes what any provider is asked. A source with no such formatting asks nothing and answers `None`, so the set that the settings give is the same for every text. The language is always asked. The theme gives the set, and NVDA's default where the theme has no switch.
- **Not asked:** settings that only change what is said, which Core will test on the answer.

## The remote program

**One loop with a stack of its own** walks up through the controls around the range, then through its children, reading the text before, in and after each. A stretch of text is read whole first and split by format, word and character only while a value is mixed. One whose whole answers an annotation is split by format too, because Word answers a part's annotation for the whole (`nvda/source/NVDAObjects/UIA/wordDocument.py:528`; Claude, 2026-12-25).

**A run stops before it runs out.** Windows ends a program that executes too many instructions. So the program charges itself the worst cost of each step before it takes it, and stops while there is room to finish its answer.

**The next run goes on from the state of the loop,** never from a place in the text. A run that stops answers each range whose children it was reading, with the place of the next child and how many there are, and how far the text is read. The next asks each range for its children again and goes on with the next one. A place in the text would not do: it does not tell which controls the walk had already passed (Claude, 2026-12-25).

- A page that now lists another number of children has changed. The run reads nothing, and the calls read the unit.
- A page that lists as many children, but others, moves the next place by one. A control may be passed over or met again empty, and no text is lost or doubled. This takes over 30 controls in a unit and a change within milliseconds, so it is accepted (Claude, 2026-12-25).
- Every run finishes its range, answers at least one piece, or leaves the unit to the calls. So no run repeats.

**The last work of a run is to read each element of its answer again,** and to put null in the place of one that has gone. Without this, one control that went would fail the whole run and every other step in it, the caret's read among them.

**A program's cache holds a property's default where a call says "not supported".** Taken as it is, every link would be a half-pressed toggle button. So the program also tells what each element lacks, and `ById::cached` in `verbatim-uia` is the one way to read such a cache.

**Calls read the unit instead** where a program cannot run, fails, reads nothing or is given an answer that it cannot hold, such as a list with a null child, and the log says why. They then have half of the time left. They start from the unit's beginning; what earlier runs read of it is dropped, since this is rare and joining two kinds of read is not worth its code (Claude, 2026-12-25).

**Why runs resume.** Sending long lines to the calls would save about 150 lines of code, by estimate. A line of 130 links takes 3 runs and about 20 ms over mockapp, against about 2,100 calls and 300 ms.

### What the program rests on

Each of these facts about Windows is pinned by a test under [`contract/facts`](https://github.com/Neurrone/verbatim/tree/main/crates/verbatim-api-matrix/src/contract) of the API matrix, over a page that answers as Edge was seen to:

- `RangeFromChild` runs in a program and gives the range that a call gives; a failure can be caught, inside a loop too (`a_childs_range_is_read_in_a_program`, `a_caught_failure_lets_the_run_go_on`).
- A runtime id's text tells its numbers, so it is a key for the control (`a_runtime_id_is_known_by_its_numbers`). Each program checks this first.
- An array kept inside another is the same array, not a copy (`an_array_of_children_is_kept_inside_another`).
- An element answered in an array keeps the cache that the program filled (`elements_answered_in_an_array_keep_the_cache_the_program_filled`), a cell's grid and headers among it (`a_cells_grid_and_headers_are_kept_in_a_runs_answer`).
- The children of a range that starts inside a link and goes past it include that link; a range wholly inside the link has the link around it and no child (`a_range_that_starts_inside_a_link_returns_the_link`).
- A mixed value, a single one and one not supported are told apart (`a_mixed_value_is_told_from_a_single_one`).
- No message of the application's own window is handled during a run, so nothing it does there takes an element away in the middle of one (`a_run_is_not_interrupted_by_the_windows_messages`). Nothing more guards against it: a cell's header that went then all the same would fail the run, and the calls would answer (Claude, 2026-12-25).

By calls, `GetChildrenBuildCache` is never used: when a child has gone it ends the calling process (`a_ranges_children_with_a_cache_end_the_process`, in `uia/facts.rs`).

## The bound on time

The outpost reads the clock before each later run and before each call of its own. Once less than half of the time between the step's start and the request's due is left, it reads no more controls and makes no more crossings. The rest of the unit is the plain text, which was read first, as a run whose formatting is the failure `TimedOut`; the controls open there end as `Unread`; no further unit is read; and it is logged. So the user hears the whole line, without its later controls and formatting.

- The line is lost only when the crossing under way passes the due, or when a first run does and a plain read would not.
- A run cannot read the clock, and the application answers it as one piece of its window's work. So on a line of very many controls in a slow application, a key can wait longer than for a plain read.
- A read that Core withdraws ends by the same bound, since the worker does not see the cancel.

## Not built

- **The list seen as a tree.** It is to be a view that borrows the list, in which a node is a place, so that no fact is held twice. It finds a node's children and parent by counting starts and ends along the list, so that depth costs steps and never stack. What must follow reading order walks the list: speech, braille, browse mode's backward search and the comparison with what was last spoken. The tree answers a question about one control, such as what a cell contains. It comes with its first user, with unit tests of the children and the parent of each node of a nested list, and of a list 1,024 levels deep, and the extension SDK gives the same view.
- **Speech, and the memory of what was last spoken:** [the text phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/text.md).
- **`ReadRangeWithFormatting` and web pages through the helper:** [browse mode](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/browse.md).
- **IAccessible2's text:** [IAccessible2 and the injection helper](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/ia2-helper.md).
- **Word's own formatting and controls, and Excel's:** [Word](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/office-word-outlook.md) and [Excel](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/office-excel.md). The read has not run in a real Word, which the development machine does not have.
- **The font family,** which has no field in `Format`: it comes with the sources that give it, Java and the old Internet Explorer engine.

## Limits

- What is heard differently from NVDA is in [the text parity entries](https://github.com/Neurrone/verbatim/blob/main/docs/parity/text.md), "A line whose controls cannot all be read" and "A line of a program that answers slowly".
- An edit during the read can leave the character offset a little out, never past the text or inside a character. The edit's own event follows.
- A quirk of NVDA is kept: when the walk up ends early, the last control found is still left out, taken for the root.
- An answer with a control's name of many megabytes could pass the limit of a message, and the step then fails, as any answer that large does.
- The recordings hold these reads in Notepad and for a web page in Edge, with NVDA's default settings. No scenario turns on other settings.

## Figures

What the read adds to a plain one is in [the performance page for Core](../../reference/performance/core.md), "From a key to its speech". The runs that a line of 1, 30 and 130 links takes are pinned by the step's case of the contract suite (`contract/step_read_text_with_formatting.rs`), and the instructions executed, against those charged, by `a_line_of_many_links_is_read_in_few_runs` (`contract/facts/fields.rs`). The instructions for lines of many table cells are not counted.

There is no measurement of the time added for a line in a table, or in a slow application.
