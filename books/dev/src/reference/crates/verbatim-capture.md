# verbatim-capture

World capture: it reads, at each event, everything a world needs, and writes it as `verbatim-world`'s lines ([its guide](verbatim-world.md)). What is read is the design's snapshot policy ([World capture](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md#world-capture)). The library is for every process that captures. Its executable, `verbatim-recorder`, is the recording-only process that runs beside another screen reader, with no speech, no Core and no keyboard hook. It is Windows-only.

It makes raw calls of its own, never through `verbatim-uia` or `verbatim-ia2`, and writes what each answered, so that a misreading in Verbatim's parse is found at replay rather than recorded.

## The recorder

`verbatim-recorder --output <file> --commit <commit>` records every application until its standard input ends. With `--nothing` it prints its ready line and reads nothing, for a run of NVDA alone. Once it records, it prints `{"ready":{"origin":<count>,"frequency":<hertz>}}`: a time in the world is the microseconds since that count of the high-resolution clock, which every process reads alike. Whatever drives the run then writes it a line of JSON for each marker:

- The world's own `step` lines before it does what they say, `act` lines as the reader does what they say, and its `key`, `end`, `reader` and `speech` lines once that has happened. The recorder fills in an `act` line's `event` from the events written since the step began, so an act told after its target answered still has the answer, and gives its element the recorder's name for that runtime id, which a later element can have taken. A click is refused, since its target is not recorded. In NVDA's recording runs, NVDA's capture tells each of NVDA's own acts before NVDA does it, and a run fails when one could not be named (`crates/verbatim-e2e/nvda/verbatimCapture.py`).
- `{"helper":<pid>}`, when the reader's in-process helper registered in a process. A process that has already exited has no line in the world.

`--seconds <n>` records for that long with no driver.

It exits with 1 and says why when there is something it could not record. Whatever drives it must check that, because a recording that was cut short between two lines loads as a whole one.

It writes everything it captures, of every application.

## How it works

- `capture.rs` has one round: the events that arrived, the reads for all of them together, and the lines for what the world does not say yet. One thread makes every round and waits for applications. The event handlers only stamp the time and pass the event on, so events keep their times however long a read takes.
- `said.rs` dates every kind of line and decides whether it is written. A read is dated from the arrival of the first event that named what it read, or from its own start when none did, to its own end.
- `elements.rs`, `objects.rs`, `text.rs`, `facts.rs`, `controls.rs` and `clipboard.rs` are the policies for UI Automation's tree, MSAA's objects, texts, Windows' own facts, the focused control's messages and the clipboard. They read through four traits, which `uia.rs`, `msaa.rs` and `desktop.rs` implement, so that their tests and those of a round need no application.
- An element is read with its children in one call that caches every property. The header holds the properties an element nearly always leaves unsupported, as the desktop's own element has them.
- A runtime id that comes back with another name, automation id, class, control type or list is checked by one read of the element that had it. If that element is gone, the new one gets a name of its own, the id and a number, because File Explorer gives new items the ids of destroyed ones ([the fault](../uia-bugs.md#file-explorer-reuses-a-destroyed-elements-runtime-id)). The read costs one call into the application for each such change.
- The texts read are the focused one and those of the foreground window's own element and its children, by which NVDA judges a console, that of the focused window's element, and those that raised an event of their text. Each is read when it appears and at its own events. While a step runs, the focused one is also looked at every 5 ms by its visible text, selection and caret, and read whole when they changed. The starts of its units and its formats are read again only when the text or its format changed. A text longer than 2,000 UTF-16 units has them where it is visible.
- The clipboard is opened only at the start and at a step's end, when its sequence number has changed, because NVDA checks what it copied by opening the clipboard again at once, and fails if another program has it open. Of several changes in one step only the last one's text is known, and the others are written as unrecorded. A recording whose last change could never be read is refused (Claude, 2026-12-04).

## Limits

- A new element that takes a destroyed one's runtime id and is like it in all the properties compared is recorded as the same element, as is one whose id a text's embedded elements name.
- Changes of an element's place on the screen and of scroll positions are not asked for, and an MSAA object that only moved is not read again, the caret apart, since applications raise one for each frame (Claude, 2026-12-04).
- UI Automation's text-edit and annotation-change events are not recorded, nor the range an active text position event brings.
- An MSAA object that only its application knows is left out, and the list it is in is incomplete.
- IAccessible2, MSAA's `accNavigate` and `accSelection`, and the window messages of rich edit controls, tree views and list views that need memory in the application are not recorded: a reader that asks for them has a miss. NVDA reads the desktop's icons by MSAA and asks their list only what is recorded. Where its startup still misses, a replay can start NVDA at the time of the recording's ready `reader` line and count the misses from the first step on.
- Of NVDA's own acts, only its selections through UI Automation's text, which move its caret, and the focus it sets are told; its default actions, clicks and foreground changes are not, so a replay that does one has a miss. An act told while no step runs is matched only with the events written after it is told.
- Reads are ordinary calls, with no remote program, and the recorder's own: none goes through the reads Verbatim uses, whose mistakes a replay is to find. What NVDA's helper inside an application would tell it is not recorded: the text an application draws and an input method's state.
- A call that did not return and an application's thread that stopped answering have no line of their own: the read's end shows only how long it took. Nor has a failed read of a whole element or object.
- In a text with more than 100 embedded elements they are not read, and a text that changes while it is read has its caret, selection and units at the next read. Until then each is a miss.
- Reading the clipboard makes an application that puts its text there only when asked do so.
- Of a process that Windows does not let the recorder open, only its name and the refusal are written, and its exit is not.
- The children of the desktop's window and of the parent of message-only windows are not listed, since they are every application's.
- The texts of the units and formats take several calls each, so a long visible text holds the application for longer at each change.
