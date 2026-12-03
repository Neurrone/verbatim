# verbatim-world

The world server: it answers accessibility reads from a recorded world at a simulated time. The rewrite's simulator links it, and a harness that runs NVDA headless loads it through its C interface, so both readers meet one implementation of Windows' semantics. It is platform-neutral, holds only original code, and depends on no other Verbatim crate. What it is for is in the rewrite's design ([The replayed Windows](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md#the-replayed-windows)).

## The world

A world is JSON Lines. `crates/verbatim-world/src/format.rs` defines it, one type per line kind, and is the reference for a recorder. `World::load` refuses a line it does not know, a field left out, an unknown field, another format version, and a text whose offsets do not fit it.

What a recorder must get right, since the server's answers rest on it:

- A read or a text sample that an event caused begins at the event's arrival (`t0`, or a text's `t`). The server serves the newest snapshot that began by the read, and `element_read_ends` and `object_read_ends` say when that snapshot was complete, so a reader that reacts to an event reads what the recorder read for it, and never the state before it (Claude, 2026-12-04).
- The newest snapshot of a thing answers alone: a fact it leaves out is a miss, even where an older snapshot had it.
- A key line's `passed` is when the reader that ran let the key reach the application, and an `act` line is anything else that reader did to it.

## Reads

Each read is a method of `Server` that takes the simulated time and answers, or refuses: `Gone` is Windows' own "not available", and `Miss` is a fact the world does not hold. Every miss is logged with the read and its arguments. The one list in `crates/verbatim-world/src/reads.rs` defines each read's name, its method, its logging and its call through C.

- A property has a value for each access path: an ordinary read, one that ignores the default, and a remote program.
- A cache is a value the caller keeps and passes back. It answers from the time it was built, and one that came with an event answers first from the values that arrived with it. Reading what its request did not ask for is a miss.
- A tree walk looks no further than it must, so an unread part of the tree that cannot change the answer is no miss.
- A range is offsets into the text it was made on. When the text has changed before the range's end, what becomes of the range is the provider's own, so using it is a miss.

## Events, keys and the reader's own actions

`next` releases events, keys and the scenario's markers one at a time, in order, and `next_due` says when to come back. The caller delivers an event only where its reader registered for it.

The caller reports with `did` everything its reader does to an application: each key press or release it passes, each focus set, invocation, selection, click and foreground change. Within a step, the recording runs up to the first thing the recorded reader did, and stands still there until this reader does the same:

- A key's reaction then keeps its recorded delays from the key, so a reader that holds a key longer sees the caret move later.
- Any other action's reaction keeps its recorded times, and the action is too late once the reaction's first event was due.
- A different action, a late one, or none is a miss. The reaction is never released, its events are dropped, and the next step begins at its recorded time with the state recorded there. A key's miss fails every later step too.

`finish` logs what was never done by the end.

## The C interface

Four functions (`crates/verbatim-world/src/c.rs`): `verbatim_world_open`, `verbatim_world_call`, `verbatim_world_free` and `verbatim_world_close`. A call is JSON, such as `{"read": [1010000, {"property": {"element": "details", "name": "Name", "access": "plain"}}]}`, and so is its answer, so a new read needs no new function. A build makes `verbatim_world.dll` beside the other outputs. The library takes its own lock, so threads may share a server.

`crates/verbatim-world/tests/conformance.rs` makes every read through Rust and through C over one world and requires equal answers, and fails when a read is missing from it.

## Limits

- Text is UI Automation's only. Text through IAccessibleText, an edit control or the text object model has no line yet; a window's recorded messages are served.
- Finding text, a point's range, a range's rectangles, and finding elements by condition are not served.
- A foreground change the recording does not hold is a miss: the design's model of forcing the foreground after a popup waits for the recording its rule must name.
- `GetParent`'s documentation says it fails for a window whose owner is a pop-up; the server gives the owner.
