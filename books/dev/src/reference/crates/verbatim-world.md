# verbatim-world

The world server: it answers accessibility reads from a recorded world at a simulated time. The rewrite's simulator links it, and a harness that runs NVDA headless loads it through its C interface, so both readers meet one implementation of Windows' semantics. It is platform-neutral, holds only original code, and depends on no other Verbatim crate. What it is for is in the rewrite's design ([The replayed Windows](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md#the-replayed-windows)).

## The world

A world is JSON Lines. `crates/verbatim-world/src/format.rs` defines it, one type per line kind, and is the reference for a recorder. `World::load` refuses a line it does not know, a required field left out, an unknown field, another format version, and a text whose offsets do not fit it.

A capture reads the same properties of every element each time, so the header may hold the value of those of an event's cache left out (`defaults`), and a long text may have its units in one part only. The few fields a line may leave out are listed at the top of `format.rs`.

The format is at version 3, in which a step that holds a key reads nothing until it ends, and a `resumed` line says when the recorder's read at its end began. `cargo xtask worlds` loads every world in the tree, and `cargo xtask worlds --convert` moves each world of version 2 to version 3 one way: it changes the header's version and writes a `resumed` line after each held step's `end`, at the `end`'s time, since the recorder of version 2 read throughout a held step and made no read at its end.

An element is named by its runtime id. One with no runtime id has a name of its own, and one that raises events under its window's runtime id is named by its class too. One that took the runtime id of an element that went is named by that id and a number, and the server still gives the runtime id of the element that went, as UI Automation does. `of` says which element a window's handle gives.

What a recorder must get right, since the server's answers rest on it:

- A read of any kind that an event caused begins at the event's arrival (`t0`). Of the reads begun by now, the server serves the one that ended last, and `element_read_ends` and `object_read_ends` say when a reader's own read of it ends, which takes no longer than the recorder's calls did (`began`), so a reader that reacts to an event reads what the recorder read for it, and never the state before it (Claude, 2026-12-04).
- A read that spans a key press or an action this reader has still to take does not count yet, and the read before it answers. That answer is a `stale` miss when the thing raised an event after that earlier read began: after its calls did (`began`), for an element or an MSAA object.
- In a step that holds a key (`Step::reads_nothing`), the recorder reads nothing until the step ends (Dickson, 2026-12-05), so while such a step runs a read counts unless its thing raised an event after it, and what raised an event in the step, or after its `end` and before the recorder's read at the step's end, is a `stale` miss until that read begins, which its `resumed` line dates, in the next step too, which the driver can begin before that read does; what that read found unchanged has no line, and its read before the step answers from then on (`World::held`). A held step with no `resumed` line held to the recording's end, and a `resumed` line of a step that held no key is refused.
- An event that says only what the earlier read found makes nothing stale: a selection event of an element read as selected, or a focus event of the element that a read found to have the focus. For a read that found the focus, whether the focus read or an element's `HasKeyboardFocus`, another element's focus event is news, and one function (`focus_left` in `reads.rs`) decides that for both.
- A text read counts from the first event during it that says its caret moved, the latest that the caret can have moved: the element's own event that its selection changed, or a move of the caret Windows shows in the element's window, which can come first, as Notepad's comes about 10 ms before its own event (Claude, 2026-12-06).
- A window read as gone that was read before exists, hidden, until the event that says it was destroyed.
- The snapshot served answers alone: a fact it leaves out is a miss, even where an older snapshot had it, but for a property an element's line names `unread`, which its read did not ask for. That one is the value of the element's read that ended last before this one ended, whatever its date, since each line's values are what its read found when it ran; with none, or with one that does not have it, it is a miss. A line whose `unread` names a property it also has, or a header default, does not load.
- A key line's `passed` is when the reader that ran let the key reach the application, and an `act` line is anything else that reader did to it. Its `event` is when the action's target first raised an event after it, which ends the time a reader has to do the same.
- A `say` line is speech the recorded reader requested, before its speech dictionaries and symbol processing reword it: when, its number in the run, and its text. A `speech` line is an utterance the recorded reader gave its synthesizer, with when it was given, the request it was made from (`of`: `{"ends": n}` for the utterance that holds the end of request n, `{"say": n}` for another of its utterances, or `"no_say"` for speech with no text, such as the end of NVDA's say-all), its text, and when its end was heard, `null` when it was cut off first. One request becomes any number of utterances: spelling splits it, an utterance more urgent speech interrupted is given again, a cancel can stop it before its end is given, and a focus's expired speech is dropped before any. A world whose utterance names a request it has no line of, or whose requests repeat a number, does not load. The world serves no read of either; `World::says` and `World::speech` give them in order. Headless NVDA's speaker times each utterance by the recorded one with its words, since it rewords its own text as NVDA does; the scenario replay times each of Verbatim's utterances by the request with its words, for as long as that request's heard utterances took, and only if its end was heard.
- What arrived with a UI Automation event is written on the event. The recorder's later read never stands in for it.
- A message's `sent` is the structure its pointer names, with the pointers inside it written as 0, and a reader's call passes the same.

## Reads

Each read is a method of `Server` that takes the simulated time and answers, or refuses: `Gone` is Windows' own "not available", and `Miss` is a fact the world does not hold. Every miss is logged with the read and its arguments. The one list in `crates/verbatim-world/src/reads.rs` defines each read's name, its method, its logging and its call through C.

- A property has a value for each access path: an ordinary read, one that ignores the default, and a remote program.
- A cache is a value the caller keeps and passes back. It answers from the recorder's read that answered when it was built, and one that came with an event holds only what arrived with it. Reading what its request did not ask for is a miss.
- A tree walk looks no further than it must, so an unread part of the tree that cannot change the answer is no miss.
- A recorded fact that names something gone since, or a list of children that a later read contradicts, is stale, and reading it is a miss.
- A window's `EM_GETSEL` answer is stale once the window has said, after it was read, that its text's selection changed, because an edit control can close before the recorder reads the new one. Other messages are not, since a recorder writes an answer again only when it changed.
- A range is offsets into the text it was made on. When the text has changed before the range's end, what becomes of the range is the provider's own, so using it is a miss.

## Events, keys and the reader's own actions

`next` releases events, keys and the scenario's markers one at a time, in order, and `next_due` says when to come back. The caller delivers an event only where its reader registered for it.

The caller reports with `did` everything its reader does to an application: each key press or release it passes, each focus set, invocation, selection, click and foreground change. One rule covers them all: a recorded change comes its recorded delay after each press and action recorded before it in the step, so the latest of them counts, and it waits while one of them is undone (Claude, 2026-12-04).

- A reader may do them in any order. It must pass each key's release too, but nothing waits for a release.
- A step ending `until next` and the step after it count as one.
- An action is too late once its target's first event after it would have come.
- An action the recording does not have, a late one, or none is a miss. What waits for it is never released, its events are dropped, and the next step begins at its recorded time with the state recorded there. A key's miss fails every later step too.

`finish` logs what was never done by the end.

## The C interface

Four functions (`crates/verbatim-world/src/c.rs`): `verbatim_world_open`, `verbatim_world_call`, `verbatim_world_free` and `verbatim_world_close`. A call is JSON, such as `{"read": [1010000, {"property": {"element": "details", "name": "Name", "access": "plain"}}]}`, and so is its answer, so a new read needs no new function. A build makes `verbatim_world.dll` beside the other outputs. The library takes its own lock, so threads may share a server.

`crates/verbatim-world/tests/conformance.rs` makes every read through Rust and through C over one world and requires equal answers, and fails when a read is missing from it.

## Limits

- Text is UI Automation's only. Text through IAccessibleText, an edit control or the text object model has no line yet; a window's recorded messages are served.
- Only elements and MSAA objects have `began`, so an event between the one that caused a read and the read's calls can still make a right answer about text, a window, the foreground, the focus or a message a `stale` miss.
- When a window gives a new element, the recorder writes the old one's last properties again with a new `began`, so an old answer can look fresh.
- The `review_word` recordings hold no text lines, since their text box is an edit control, whose text has no line (the first limit above), so no review feature can be replayed over them.
- Finding text, a point's range, a range's rectangles, and finding elements by condition are not served.
- A foreground change the recording does not hold is a miss: the design's model of forcing the foreground after a popup waits for the recording its rule must name.
- `GetParent`'s documentation says it fails for a window whose owner is a pop-up; the server gives the owner.
- A reaction to a key's release, as a button pressed with Space has, comes at its recorded delay from the press, whenever the reader passes the release.
- Every change after an action waits for it, unrelated ones included, since a recording cannot tell them apart.
- An action whose target raises no event, as a menu item that closes its menu may not, has until its step's end.
- What a recording can lose between two actions is in the design's limits of [world capture](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md#world-capture).
- `switching_windows`' recordings were made before the held-step rule, by a recorder that read throughout its held step, so their replays miss there: `verbatim-scenario-replay`'s `tests/replay.rs` pins those misses (`HELD_STEP_MISSES`).
- `switching_windows`' recordings name recorder commit a12fca7dc, which is on no branch, and were made with a since-removed rule that judged a child's read against the last line written; they stay until Core's focus job stops carrying its window's verdict across its read (`machinery/focus.rs`, `native`), which stops the replay of the scenario's new recordings, kept in commit 13ec3e71d for that fix to restore.
