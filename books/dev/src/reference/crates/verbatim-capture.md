# verbatim-capture

World capture: it reads, at each event, everything a world needs, and writes it as `verbatim-world`'s lines ([its guide](verbatim-world.md)). What is read is the design's snapshot policy ([World capture](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md#world-capture)). The library is for every process that captures. Its executable, `verbatim-recorder`, is the recording-only process that runs beside another screen reader, with no speech, no Core and no keyboard hook. It is Windows-only.

It makes raw calls of its own, never through `verbatim-uia` or `verbatim-ia2`, and writes what each answered, so that a misreading in Verbatim's parse is found at replay rather than recorded.

## The recorder

`verbatim-recorder record --output <file> --commit <commit>` records every application until its standard input ends. Once it records, it prints `{"ready":{"origin":<count>,"frequency":<hertz>}}`: a time in the world is the microseconds since that count of the high-resolution clock, which every process reads alike. Whatever drives the run then writes it a line of JSON for each marker, before doing what the marker says:

- The world's own `step`, `end`, `reader`, `key` and `act` lines. The recorder fills in an `act` line's `event`. A click is refused, since its target is not recorded.
- `{"helper":<pid>}`, when the reader's in-process helper registered in a process.

`--seconds <n>` records for that long with no driver.

When it ends, it checks the recording as `verbatim-recorder check <file>...` does: a world holding a path into somebody's profile folder, a password field's text or clipboard text the steps did not type may not join the corpus. It exits with 1 and says why for such a world, and for anything it could not record. `cargo xtask ci` makes the same check of every world in the repository.

## How it works

- `capture.rs` has one round: the events that arrived, the reads for all of them together, and the lines for what the world does not say yet. One thread makes every round and waits for applications. The event handlers only stamp the time and pass the event on, so events keep their times however long a read takes.
- `elements.rs`, `objects.rs` and `text.rs` are the policies for UI Automation's tree, MSAA's objects and the focused text, each over a trait, so that their tests need no application. `uia.rs`, `msaa.rs`, `edit.rs` and `desktop.rs` make the calls.
- An element is read with its children in one call that caches every property. The header holds the properties an element nearly always leaves unsupported, as the desktop's own element has them.
- While a step runs, the focused text is looked at every 5 ms by its visible text and selection, and read whole when they changed. The starts of its units and its formats are read again only when the text changed. A text longer than 2,000 UTF-16 units has them where it is visible.

## Limits

- Changes of an element's place on the screen and of scroll positions are not asked for, and an MSAA object that only moved is not read again, the caret apart, since applications raise one for each frame (Claude, 2026-12-04).
- UI Automation's text-edit and annotation-change events are not recorded, nor the range an active text position event brings.
- An MSAA object that only its application knows, which has no window's address, is left out, and the list it is in is incomplete.
- IAccessible2, and the window messages of rich edit controls, tree views and list views, which need memory in the application, are not recorded: a reader that asks for them has a miss.
- A process that Windows does not let the recorder open has no line.
- The texts of the units and formats take several calls each, so a long visible text holds the application for longer at each change.
