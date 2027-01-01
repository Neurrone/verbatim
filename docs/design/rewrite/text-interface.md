# The text interface

How Core's features and extensions read and move through text in the rewrite: NVDA's `TextInfo` (ranges, units, the caret and the selection, endpoints, comparison, formatting) over the batch's text steps. It is the skeleton phase's first design, done before the prototype's caret key, review key and say-all ([the skeleton](../../roadmap.md#skeleton)). Every choice here is Claude's (2026-12-04) unless marked otherwise; the new step, the new point and the removals it needs are approved, as "Steps" lists. The rewrite's own rules, which this design follows, are [ADR 0007](../../../books/dev/src/reference/adr/0007-the-rewrite.md)'s, above all "Values that go stale across a wait", "Where state lives" and "How Core asks the readers", and [Asking the readers](../../porting/readers.md), "Ids in answers".

NVDA is cited at the pinned commit `732d1ce2f`; a path is under `nvda/source/`.

## The model

- A range in Core is a value, never a live object: `TextInfo`, its object and its two endpoints. Every read of text, every move and every comparison the provider must make is a step of a batch to the object's reader, as every question is.
- An endpoint is one of two things: a position the outpost holds (an anchor, an id of its own kind released by held views like a node, plus a byte offset into the text of the chunk that anchor started, the protocol's `Point::Held`), or, inside a batch not yet sent, a point an earlier step of that batch will answer (today's `Point::Of`). The start and end of the object's text are points a step answers, like any other (the operations table).
- NVDA's operations split in two. Those that only rearrange endpoints (`copy`, `collapse`, `setEndPoint`, reading `start` and `end`) are local: they change the value and send nothing. Those that need the provider (`makeTextInfo`, `expand`, `move`, `text`, `getTextWithFields`, `compareEndPoints` across anchors, `updateCaret`, `updateSelection`, `find`, `pointAtStart`) each add steps to the batch being built and return a handle to the answer.
- A job builds every read one decision needs into one batch, sends it with one `cx.ask`, and then decides, in NVDA's order, from the answers. After the answer, every endpoint resolves to a held position, so the range can be kept in a record or used in the next batch.
- So a range is both: a position value, whose anchors are ids held like any element. Nothing in the outpost stands for a range; the outpost holds anchors only.

## The types

In Core's `machinery/text.rs`, GPL tier:

```rust
pub struct TextInfo { obj: TextNodeRef, start: Endpoint, end: Endpoint }                   // a job's range
pub enum Endpoint { Held(TextPos), Planned(StepRef, PointOf) }
pub struct TextPos { anchor: CoreRef<Anchor>, offset: u32 }                            // an anchor, and an offset in its chunk
pub enum Position { Caret, Selection, First, Last, All }                            // NVDA's POSITION_* constants
pub enum Which { StartToStart, StartToEnd, EndToStart, EndToEnd }                    // compareEndPoints' and setEndPoint's `which`
pub enum Order { Before, Same, After }                                               // a comparison's answer

pub struct HeldRange { start: TextPos, end: TextPos }                                // a record's range, its node held beside it
pub enum Column { Kept(u32), OfRange }                                               // the review cursor's column, below
pub struct Rebuild { route: Route, chars: u32 }                                      // where a lost review position is found again: the node's route and the start's character offset
```

- Units are the model's `TextUnit` (character, word, line, sentence, paragraph, page, and document for NVDA's story). NVDA's reading chunk is not a unit a reader sees: Core resolves it to sentence, paragraph or line from the say-all setting and the provider's units, as NVDA's `_resolveReadingChunkUnit` does (`textInfos/__init__.py` 427 to 436).
- A question about a range is asked about the node beside it, which says the reader that answers: its outpost, or the focus listener's plain worker for a plain node.
- `Rebuild`: when a review press sets the navigator's range, its plan asks the range start's character offset from the start of the node's text with `info.char_offset(t)`, answered with the range in the same request: the offset counts code points, one unit for every source: an offset source (the edit control, IAccessible2, the basic text) counts them in the text it reads, since its own offsets may count UTF-16 units; UI Automation's source counts the code points of the text from the start to the position in the outpost, in the same program. Only the review position needs it, since only it is read again from its old place after a loss; say-all ends with its generation and the start marker is set again. The offset's field on the steps that resolve a range is approved.
- `HeldRange` keeps no node: the record that keeps a range names its node beside it, as the navigator's `Review { node, point }` and say-all's `node` do, so the node is not held twice ([the state plan](../../porting/state.md)).
- A chunk's end resolves to its start anchor and its text's length. A chunk cut at 64 KB (`MAX_CHUNK_BYTES`) has no end Core can hold, so resolving a range that ends there answers the named miss `Truncated`; the outpost still resolves the same point exactly inside a batch, where it holds the provider's range.

### How a job holds anchors

A reference is the one handle kind, typed by what it names: `CoreRef<Anchor>` for an anchor, `TextNodeRef` for an element read for its text. It can be copied, and the reader keeps the anchor while any copy lives (books/dev/src/reference/adr/0007-the-rewrite.md, "Where state lives").

- `copy()` copies a range's references and makes no call, as NVDA's copies make none.
- A job that asks in a loop, as NVDA's `getTextInChunks` does (`textInfos/__init__.py` 642 to 660), keeps its position and drops the answer before it, so that it holds at most two answers' anchors at any time.
- A job hands a range to a record through the record's transition inside `cx.change`, and reads one from a record with `cx.read`.
- The bound this gives: the anchors a reader holds are those of Core's records (the navigator's range, the start marker's, say-all's reader position) plus those of its marks' jobs, for the units not yet reached, and those of running jobs, at most two answers in a loop. That keeps the count of objects Core holds of a reader under a fixed figure (`most_held`, `crates/deterministic/verbatim-core/src/machinery/processes/links/out.rs`), for any length of text. A loop that keeps every answer passes it, which Core logs.

## The operations

Each NVDA operation, its method and what it sends. A method that sends adds its steps to the job's `Plan`, the one batch type (books/dev/src/reference/adr/0007-the-rewrite.md, "How Core asks the readers"), and returns a typed handle into the answers `cx.ask` returns, `got.get(handle)`, whose result names every miss ([Asking the readers](../../porting/readers.md)).

| NVDA | Verbatim | Step |
|---|---|---|
| `obj.makeTextInfo(POSITION_CARET)`, `POSITION_SELECTION` | `t.make_text_info(obj, Position::Caret)`, `Position::Selection` | `Caret`, whose caret or selection ends become the endpoints; with no caret the step answers "not there" |
| `makeTextInfo(POSITION_FIRST)`, `POSITION_LAST` | `Position::First`, `Last` | `Move` by `Document` from `Point::Start` toward the start, or from `Point::End` toward the end, whose landing is the edge held |
| `makeTextInfo(POSITION_ALL)` | `Position::All` | the two moves above |
| `makeTextInfo(bookmark)` | `cx.read(..)` of the record's range | none |
| `api.getReviewPosition()` | `held.review_position(t)`, after `cx.read` of the navigator | none when the navigator holds a range; otherwise NVDA's make-from-object path (below), a `Caret` step; it also says which |
| `info.copy()`, `info.bookmark` | `info.copy()` | none |
| `info.collapse(end)` | `info.collapse(end)` | none |
| `info.setEndPoint(other, which)` | `info.set_end_point(&other, which)` | none |
| `info.expand(unit)` | `info.expand(t, unit)`: the chunk handle; the range becomes the chunk's start and end | `ReadText`, one unit |
| `info.move(unit, n)` on a collapsed range | `info.move_(t, unit, n)`: the count's handle; the range collapses at the landing | `Move` |
| `info.move(unit, n, endPoint="end")` from a collapsed range | `info.move_end(t, unit, n)`: the handle of the chunks and NVDA's delta | `ReadText`, `n` units from the point |
| `info.compareEndPoints(other, which)`, `info.start <= other.start` | `info.compare_end_points(t, &other, which)`: the order's handle | none when both endpoints are held positions on one anchor; otherwise `ComparePoints` |
| `info.isCollapsed` | `info.is_collapsed(t)` | as `compare_end_points`, start to end |
| `info.text` | `info.text(t)` | none when the range lies in a chunk the batch reads (below); otherwise `ReadRange` |
| `info.getTextWithFields(formatConfig)` | the chunk `expand` or `move_end` read, with its controls and formatting | `ReadTextWithFormatting`, the formatting asked chosen from the settings ([how it works](../../../books/dev/src/explanation/design/text-with-formatting.md)) |
| `info.updateCaret()` | `info.update_caret(t)` | `Select` of the start, two equal points |
| `info.updateSelection()` | `info.update_selection(t)` | `Select` |
| `info.find(text, caseSensitive, reverse)` | `info.find(t, ..)` | `FindText` |
| `info.pointAtStart` | `info.point_at_start(t)` | `Locate` |
| the visible text (`POSITION_ALL` bounded to the screen) | `t.visible(obj)` | `Visible` |
| `speech.speakSelectionChange(old, new)` | the selection feature's comparison | `CompareSelection`, Core's only |
| the caret wait, `_hasCaretMoved` | the caret key's wait, a loop in Core | `Caret` and `ComparePoints` each pass |
| the edit control's sentence move | the sentence keys | `MoveBySentence`, Core's only |

Rules, each with its reason:

- One way per read. The plan writes `Position::Caret` as a `Caret` step, never as a wire point, so NVDA's one read of the caret is one step whose anchor every later step shares; NVDA code that catches the caret's failure (`try` around `POSITION_CARET`) matches on the step's "not there", and on its failure, since NVDA raises for a `GetSelection` that fails too (`NVDAObjects/UIA/__init__.py` 488 to 496). Reading a range's text is `expand` or `move_end` when it is a unit or a run of units, and `text` otherwise. The plan writes `ReadText` only at a point with no movement and not `whole`, and every move as `Move`; `ReadText`'s `movement` and `whole` serve today's terminal reads alone, and stay or go with the terminal design.
- An edge is held like any point. `Position::First` and `Last` add the one `Move` that holds the edge, so a range made at an edge can be kept in a record (review top and bottom, `globalCommands.py` 1913 and 2112 to 2113) and reads the same place on the next press even if the text has grown since. Reason: an endpoint that meant "the end as it is when read" would move with new output, where NVDA's range stays.
- `api.getReviewPosition()` is NVDA's (`api.py` 235 to 244): the navigator's range when it holds one; otherwise `review.getObjectPosition` of the navigator's node (`review.py` 19 to 38), the node's caret, or the text's start when it has none, the basic text's source standing for `NVDAObjectTextInfo` in an object with no text interface. The caret is in the same batch as the press's other reads. When it is "not there" or failed, the job asks again with `Position::First`, as `getObjectPosition` does, and only if that is "not there" too is the object gone. `ask_at_review` (below) does this for every review command. Report caret location also asks for the text's start, and so does a terminal's read, which must still give its text.
- A range cut from a chunk the same batch reads costs no step. NVDA's new-line script expands to the line and sets its end to the caret (`editableText.py` 221 to 226); here the line's chunk carries the caret's offset, so the cut is made on the answer. `text` reads with `ReadRange` only when the range's two ends are not points of one chunk.
- A comparison of two held positions on one anchor is made in Core by their offsets; any other comparison is the provider's, since only it knows its order (a UI Automation range compares only through `CompareEndpoints`).
- `move_` moves from the range's start and collapses the range there: every move in the prototype's NVDA code is made on a collapsed range. NVDA code that moves an uncollapsed range is written `TODO(port): moves an uncollapsed range` until a phase needs it.
- `move_end`'s delta is read from its answer. The read answers the unit holding the point and the units after it; the one point whose unit ends at the point itself is the text's end, where the read answers the last unit with the point at its end (`Point::End`; `read_units` in legacy:old/verbatim-reader-rules/src/text/mod.rs). So the delta is 0 when the first chunk's offset is its text's length, and otherwise the number of chunks read. Reason: NVDA's say-all ends on `delta <= 0` (`speech/sayAll.py` 271 to 272), and a read that always answered at least the last unit again would repeat it.
- The batch condition `Test::NotAfter` stays for gating a later step of the same batch on a comparison (the terminal's mark search); `ComparePoints` is for a comparison Core decides on. Each has one job.
- Where NVDA reads, decides, and reads again on one branch, both branches' reads go in the one batch when the second read needs no answer of the first beyond a point (NVDA's next-character script expands either the moved character or the old position, `globalCommands.py` 2351 to 2378). A read that depends on a value decided from an answer, which no condition or point can carry, is a second `cx.ask`, as the state idioms' walk pattern allows, under the loop rule above.
- The lowering of an operation to its step and to the points it leaves is written once, in the model crate beside the steps, generic over how a held position is named, so Core's `TextInfo` and the extension interface's text calls cannot disagree.

## How a feature reads

GPL-tier feature code keeps NVDA's names, order and control flow: each `TextInfo` call becomes the method of the same name in the same place, the reads of one decision are gathered before the `cx.ask` that sends them, the decisions follow in NVDA's order, and a `try` around a read becomes a match on that step's outcome. NVDA's review-next-line script (`globalCommands.py` 2001 to 2031):

```rust
/// Asks what a review command reads from `api.getReviewPosition()`, which `reads` adds to a plan.
/// review.py 19 to 38, getObjectPosition: the caret, or the text's start with no caret
async fn ask_at_review<R>(cx: &mut Cx, held: &Review, reads: impl Fn(&mut Plan, TextInfo) -> R) -> Result<(R, Answers), NotRead> {
    let mut t = Plan::new();
    let (info, from_caret) = held.review_position(&mut t);                // the kept range, or the node's caret, and which it is
    let asked = reads(&mut t, info.copy());
    let got = cx.ask(held.node(), t).await?;
    match got.held(&info) {                                              // uses no answer up, so a command can still keep the position itself
        Err(StepFailed::NotThere | StepFailed::Failed) if from_caret => {}    // no caret: what `reads` asked from it has no answer either
        Err(why) if from_caret => return Err(why.into()),
        _ => return Ok((asked, got)),                                    // a kept range that is lost is the command's to judge
    }
    let mut t = Plan::new();
    let info = t.make_text_info(held.node(), Position::First);
    let asked = reads(&mut t, info);
    Ok((asked, cx.ask(held.node(), t).await?))
}

pub async fn script_review_next_line(mut cx: Cx) -> Result<(), GaveUp> {
    let held = cx.read(|core| core.features.navigator.review_position());   // the navigator's node, and its range and column if it holds one
    let asked = ask_at_review(&mut cx, &held, |t, info| {
        let mut orig_info = info.copy();
        orig_info.collapse(false);
        let column = held.column(t, &orig_info);                          // the ruled column, below
        let mut info = orig_info.copy();
        let res = info.move_(t, TextUnit::Line, 1);
        let mut new_line = info.copy();
        let new_line_text = new_line.expand(t, TextUnit::Line);
        let line_at = new_line.char_offset(t);                             // the rebuild offset's base, below
        let back = new_line.compare_end_points(t, &orig_info, Which::StartToStart);
        (column, res, new_line_text, line_at, back)
    });
    let ((column, res, new_line_text, line_at, back), mut got) = match asked.await {
        Err(NotRead::Unanswered(Unanswered::NotThere)) => return review_missed(cx, held).await,   // an ended generation, answered unsent: rebuilt below
        asked => asked?,                                                     // no answer: the job says nothing
    };
    let (res, back) = match got.get(res).and_then(|res| Ok((res, got.get(back)?))) {
        Err(StepFailed::NotThere) => return review_missed(cx, held).await,   // a lost anchor, or a text whose start is not there either
        moved => moved?,
    };
    if res == 0 || back != Order::After {
        cx.say(Span::message(Message::ReviewBottom));                    // "Bottom"
    } else {
        let column = got.get(column)?;
        let landed = got.at_column(&new_line_text, &column);             // uses no answer up; the kept column, not the line's start
        let rebuild = got.rebuild(line_at, &landed);                     // the route, and the line's offset plus the landing's characters in the chunk
        let (held, kept) = (got.held(&landed)?, column.kept());
        cx.change(move |core| core.features.navigator.set_review_position(held, kept, rebuild));
    }
    // TODO(port): objectBelowLockScreenAndWindowsIsLocked (globalCommands.py 2021), with the lock screen's port
    speak_text_info(&mut cx, got.get(new_line_text)?, TextUnit::Line, Reason::Caret).await
}
```

The review cursor's column. The ruled difference ([review parity](../../parity/review.md), "Review cursor columns") needs a column the range cannot carry, so the navigator's text point keeps it beside the range: `Column::Kept(n)`, the goal column a line or page move keeps, counted in grapheme clusters, or in cells in a terminal; `Column::OfRange`, the range start's own column, which every other move sets. `held.column` answers a kept column from the record with no step, and for `OfRange` adds one `ReadText` of the original position's line to the same batch, its column the graphemes or cells before the position. A line move lands at the kept column in the new line's chunk, or on its last character when the line is shorter, and keeps the column, so the next longer line returns to it. In a terminal the column is exact: a kept column past a row's text is the blank cell there, the range resting at the row's end, and the character keys read it "blank".

When a review press misses (`review_missed`), the review position is rebuilt and read from its old place, as NVDA's range, still live, reads from there. Two misses take this path: a held anchor the outpost no longer has, lost with an abandoned worker, whose step answers `StepFailed::NotThere`, and a node of an ended outpost generation, whose request Core answers `Unanswered::NotThere` unsent. A text with no caret is neither, since the job first asks for its start. The navigator's text point keeps, beside its range, `Rebuild { route, chars }`: the node's route (its window and runtime ids, as the batch's `Subject::Route` names an element) and the range start's character offset from the start of the node's text, both answered with the range in the request that set it ("The types"). The press runs once more, in one more ask: the element found again by its route in the application's current outpost, its position by a `Move` of `chars` characters from the text's start, and from there the reads NVDA's script makes, with the column the point keeps. Only when the route finds no element does the navigator's transition drop the range (`Point::Object`) and the press speak as a dead object, its text empty (as NVDA's review of a dead object says it: "blank", and "Bottom", "blank" for next line, `globalCommands.py` 1975 to 1990). A navigator that follows the focus is on the new generation's node already, by the re-take.

The caret key, NVDA's `_caretMovementScriptHelper`, `_hasCaretMoved` and `_caretScriptPostMovedHelper` (`editableText.py` 70 to 192), is a starting read, the key and the caret wait's passes, since Core's process sends every key (books/dev/src/reference/adr/0007-the-rewrite.md, "How Core asks the readers"): the starting read, `make_text_info(Position::Caret)` and, for Delete, its word expanded; then, in the step that read is applied, the key sent by Core from its unsent keys, and the caret wait run in Core as NVDA's loop, each pass one request comparing the caret with the starting point, the last read expanded to the key's unit and spoken. A key behind it in the queue, NVDA's `isScriptWaiting` (166), ends the wait silently. A focus pending, where NVDA's wait answers `(True, None)` (99 to 101), ends the wait at the next pass, and the unit at the caret is said (165 to 179); Backspace's own speech then is [text parity](../../parity/text.md)'s. The answer's one transition clears the typed word (`clearTypedWordBuffer`, 174) and moves the review position to the caret (`review.handleCaretMove`, 175), as below.

The review position following the caret, NVDA's `review.handleCaretMove` (`review.py` 159 to 190): with the follow-caret setting on and the navigator on the caret's node in object review (165 to 176), NVDA sets the review position to the caret. In Verbatim the navigator's transition sets its point to `Point::Object`, NVDA's unset review position, so the next review press reads the caret as the outpost finds it, as `api.getReviewPosition()` above. It holds no anchor and costs no read. Three paths make it, each in its own job's one transition: a caret key's answer (`editableText.py` 175); a caret tell, NVDA's `event_caret` for the focus with no focus pending (`NVDAObjects/__init__.py` 1423 to 1428); and caret say-all's unit reached (`speech/sayAll.py` 436 to 437). A navigator that follows the focus has no range and needs none. NVDA sets the review position to the whole unit there and to the collapsed caret at the caret event that follows; every review script reads from the range's start, which is the caret in both.

Say-all, NVDA's `_TextReader` (`speech/sayAll.py` 217 to 446), is one `SayAllRead` job per read, stage `say_all.read`, with the reader's state in the say-all record: its node, its reader position as a `HeldRange`, the units speaking without pauses holds back, and the tickets of its utterances not yet spoken. Each read is one unit, `reader.move_end(t, unit, 1)` from the reader position, NVDA's `move(UNIT_READINGCHUNK, 1, endPoint="end")` (271), ending say-all when its delta is 0 (272 to 280); the unit is spoken without pauses as today, the reader position moves to its end (its `collapse(end=True)`, 289), and each unit's range is in the job of its speech mark, as NVDA's `lineReached` callback is one per unit (323 to 349), so a sentence running from one line to the next in one utterance still moves the caret to each line as its words start (NVDA's `SpeechWithoutPauses`, `speech/speechWithoutPauses.py` 30 to 178). At a unit's mark, NVDA's `lineReached` (372 to 380) is a job: caret say-all makes `update_caret` of the unit's start and reads the caret back for the next selection baseline, one request, and moves the review position to the caret as above; review say-all moves the unit's range from the job into the navigator as its point, column `OfRange` (444 to 445), which sends nothing. Its first position is the caret (419 to 423) or `api.getReviewPosition()` (441 to 442). The next read is pushed as NVDA's `nextLine` is called (Claude, 2026-12-04, matching `MAX_BUFFERED_LINES`, 238, and `nextLine`, 355 to 370 and 378 to 381): after a read whose unit speaking without pauses holds back whole, the job pushes the next read at once while fewer than 10 units are held back, as NVDA queues `nextLine` (366); at 10 it speaks what is held (369); otherwise the next read is pushed by the mark job of the last unit read. The count of units held back is computed from the record, not kept beside it.

## Backends

Each object's text is answered by one source in its reader, a `TextSource` (today's trait in legacy:old/verbatim-reader-rules/src/text/mod.rs) whose algorithms both executors share; a new backend is a new source, never a new step.

| Backend | Source | NVDA | Phase |
|---|---|---|---|
| UI Automation's text pattern, by plain calls | the outpost's UI Automation source | `UIATextInfo` (`NVDAObjects/UIA/__init__.py` 92 to 1141) | skeleton |
| UI Automation's text pattern, by remote programs | the same steps, a run of fusable steps run as one program by `crates/verbatim-uia-rops` (books/dev/src/reference/adr/0007-the-rewrite.md, "The processes") | none: NVDA makes each call | skeleton |
| The console host and Windows Terminal | the UI Automation source with NVDA's console range rules (`NVDAObjects/UIA/winConsoleUIA.py` 39, 130 and 450) | `ConsoleUIATextInfo`, `_WinTerminalUIATextInfo` | skeleton |
| Edit and rich edit controls' window messages | the edit control's source | `EditTextInfo` (`NVDAObjects/window/edit.py` 166 to 668) | built for an `Edit` control's caret, selection, line, word, character, document and range (`crates/deterministic/verbatim-reader-rules/src/edit.rs`); the review phase for moves and selecting, the text phase for formatting; a rich edit control's messages only once a program needs them, since its object model reads it |
| Scintilla's window messages; a rich edit control's object model | sources of their own; the object model's handle a `Backing::ObjectModel` element | `ScintillaTextInfo`, `ITextDocumentTextInfo` | text |
| IAccessible2's text interface | a source over `IAccessibleText`, by offsets | `IA2TextTextInfo` (`NVDAObjects/IAccessible/__init__.py` 233 to 512) | events and objects |
| An object with no text interface, MSAA or UI Automation | a source over the object's basic text, its name, value and description, by offsets | `NVDAObjectTextInfo` (`NVDAObjects/__init__.py` 54 to 79) | focus |
| The terminal's own model in Core | not a text source: it serves the terminal's output reads only, and review and the caret in a terminal go through the provider's steps as in NVDA | `Terminal`, `LiveText` | terminals |

- An object with no text interface is answered by the outpost, as any text is, replacing today's flat text that Core answers itself, so Core has one path for every review press. It changes nothing users hear: the text is NVDA's basic text, as today's.
- Which source answers an object is the outpost's, from the element's own interfaces, in NVDA's default order: a text pattern, the edit control's messages by window class, `IAccessibleText`, otherwise the basic text. It is not a judgement of a fact Core owns: the backend of each window is Core's choice already, carried by how the node was minted, and the outpost reports the source's kind in the focus read for Core's rules, such as whether the text has sentences. An application module that gives an object another source is the office phase's text provider hook ([the office phase](../../roadmap/office-second-set.md)).
- Documents (browse mode's buffers), the display model's screen review and control fields are not sources this design adds: the browse phase extends the interface to documents ([the browse phase](../../roadmap/browse.md)), and screen review is [the display model's](../../roadmap/display-model.md).

## Extensions

- An extension reads text through the same operations, sent as a `Wants` batch and checked against its capabilities ([the extension system](../extensions.md), "Text, tables, web documents, packages"): the steps of the operations table but `CompareSelection`, `MoveBySentence` and `ReadColours`, which serve Core's hot path. `ComparePoints` and `PointOf::ChunkEnd` are open to extensions.
- The anchors an extension's text call returns are held by that call's job and released when the call ends, as any object a `Wants` read returns (books/dev/src/reference/adr/0007-the-rewrite.md, "Where state lives"). A range an extension keeps past its call is moved into its lane's record, which holds a bounded number per instance, the bound decided with the extension interface. So an add-on that reads the line at each caret move holds no anchor between moves.
- A range is two points held by the guest, so NVDA's `collapse`, `copy` and `setEndPoint` cost no call. One request holds several steps, and a step can start from a point an earlier one answered.
- Selecting is the one write, `updateCaret` when both points are equal and `updateSelection` otherwise. The install dialog shows it as "moves the caret in it".
- NVDA's add-ons read the formatting of a range. `ReadRangeWithFormatting` gives it, with browse mode ([text read with its controls and formatting](../../../books/dev/src/explanation/design/text-with-formatting.md)); until then it is read by units. An extension gets the same flat list as Core, and the SDK's view of it as a tree, written as the SDK's own code. A control's start gives a node handle and its properties, corrected by default and raw on request, and the formatting is a record whose fields are each absent or present.
- They also use a case-insensitive `FindText`, which is NVDA's default (`textInfos/__init__.py` 582) and needs an addition, Dickson's. Table, row, column, cell, story, reading chunk and offset units are not offered.
- The guest-side form of the operations, and how many ranges a lane keeps, are part of the extension interface, a public contract, Dickson's in the extensions phase; it lowers through the same model code as Core's `TextInfo`.

## What the prototype needs, and what the later phases add

The prototype (the skeleton phase): `TextInfo` with `make_text_info`, `copy`, `collapse`, `set_end_point`, `expand`, `move_`, `move_end`, `compare_end_points`, `is_collapsed`, `text` and `update_caret`; the review position's lowering; `HeldRange` and `Column` in the navigator and say-all records; the UI Automation source by plain calls and remote programs, with the console's range rules; and the steps `Caret`, `ReadText`, `ReadRange`, `Move`, `Select`, and `ComparePoints` with `PointOf::ChunkEnd`.

Built since: the edit control's source, as [Backends](#backends) says, `CompareSelection` and the selection's reads.

The phases that port the NVDA code each is for:

- [Text](../../roadmap/text.md): the basic text's source; Scintilla's and the object model's sources; `MoveBySentence`; and formatting read in review and say-all through `ReadTextWithFormatting` ([how it works](../../../books/dev/src/explanation/design/text-with-formatting.md)), with NVDA's formatting memory, which is kept in the record of the object whose text it is ([the text phase](../../roadmap/text.md#text-with-controls-and-formatting)).
- [Review](../../roadmap/review.md): `Move` and `Select` by the edit control's source, `update_selection` for the copy commands, and `point_at_start` with `Locate` for the location commands.
- [Terminals](../../roadmap/terminals.md): `Visible`, `FindText` and `ReadColours`.
- [IAccessible2 and the injection helper](../../roadmap/ia2-helper.md): IAccessible2's source.

Later phases, each deciding its step when it ports the NVDA code that needs it, Dickson's then: control fields and table units (the browse and office phases); the object at a range's start, NVDA's `NVDAObjectAtStart`, for document and screen review; a range from a screen point, for the mouse; the case-insensitive `FindText`, for browse mode's find. For the object at a range's start, the children of the first character's range are asked for before its enclosing element, and a single child is the answer; without this, review and the mouse name the paragraph and not the picture or check box in Word and Edge (`nvda/source/NVDAObjects/UIA/__init__.py:553`).

## Performance

Requests are messages to a reader and back; calls are UI Automation calls in the application. NVDA's counts are from `UIATextInfo`'s methods (`NVDAObjects/UIA/__init__.py` 474 to 579 and 1037 to 1139): a caret range is `GetSelection`, `GetElement`, `Clone` and the collapse's `MoveEndpointByRange` (488 to 498), a bookmark is a `Clone`, an equality test is `Compare` (532), and each of `copy`, `collapse`, `move`, `expand` and `compareEndPoints` is one call. Its `getTextWithFields` is counted as at least one call, `GetText`; it makes more for formatting.

| Sequence (UI Automation) | Verbatim | NVDA |
|---|---|---|
| Review next line | 1 request: `Move`, `ReadText`, `ComparePoints`, one remote program; with no range held, a `Caret` step more, and a second request if the text has no caret; with no kept column, the original line's `ReadText` | `copy`, `collapse`, `copy`, `move`, `copy`, `expand`, the comparison, the review position's `copy`, and the text: at least 9 calls |
| Review current character | 1 request of 1 step | `copy`, `expand` and the text: at least 3 calls |
| Review next or previous character | 1 request of 5 steps, one remote program: the line, the review position's character, the `Move` from its start, `ComparePoints` with the line's end or start, and the character reached; "Right" or "Left" speaks the second | at least 9 calls |
| A caret key | 1 request: `Caret` and the unit before; then, after Core sends the key, 1 request a pass, the caret read and compared with the starting point, and the unit after | before the key, the caret range and its bookmark, 5 calls; each poll a caret range, its bookmark and a comparison, 6 calls, every 10 ms; after, the review position's `copy`, `expand` and the text: at least 14 calls with one poll |
| Say-all, per unit | 1 request per unit (`ReadText` of 1), and in caret say-all 1 more per unit reached (`Select` and `Caret`): 2 requests | the move of the end, the bookmark, the text, the collapse, and at the line's mark the bookmark's range and `updateCaret`'s `copy`, `collapse` and `Select`: at least 8 calls |

- A job's text work costs no wake and no call beyond its requests: every local operation runs in Core on values.
- Inside a remote program each step costs calls in the application's process only, so a batch of three steps is one crossing; by plain calls (a program failed, or an edit control's messages), each call is a crossing, as in NVDA.
- These counts are from source.

## Records, lifecycles and states

Added and changed, in the state plan's form:

- `HeldRange { start: TextPos, end: TextPos }` and `Column`: the navigator's text point becomes `Point::Text { range: HeldRange, column: Column, mode: ReviewMode, rebuild: Rebuild }`, since NVDA's review position is a range, not a point (say-all's review reader sets it to a whole unit, `speech/sayAll.py` 444 to 445); `Point::Object` is NVDA's unset review position, made from the node when a press needs it. The start marker holds `HeldRange`s; say-all's record holds its node, its reader position and its utterances' tickets.
- In the outpost, each `Element`'s `Text` keeps its source and the anchors Core may name, as today's text facts do.

The navigator's text point, its one rule per input:

| Point | Caret followed (a caret key's answer, a caret tell, caret say-all's unit reached) | A line or page move | Any other review move; review say-all's unit reached | Its anchor or node missed |
|---|---|---|---|---|
| `Object` | stays | `Text`, the column `Kept` from the original line | `Text`, `OfRange` | stays; the press spoken as a dead object |
| `Text { range, column, mode, rebuild }` | `Object` | `Text`, the column still `Kept` | `Text`, `OfRange` | `Text` rebuilt from `rebuild`, the press asked again from its old place; `Object`, and the press spoken as a dead object, when the route finds no element |

Removed:

- The outpost's forgetting of anchors once 64 newer were minted for a node, and Core's separate list of held anchors (`HeldAnchors`): anchors are released by held views, one rule for every id, and a job's as it drops its answers.
- The batch's `spare` field, which kept a caret key's starting point held while another request was out: the caret key's job has a reference to the point across its two requests.
- Today's flat text answered in Core: the basic text's source answers it.
- Today's review-text states beside the range (`ReviewText::Caret`, `Point`, `Flat` and `Unknown`, legacy:old/verbatim-core/src/state.rs 190 to 214): `Point::Object` and `Point::Text` replace them, with the column in `Column`.
- The callers of the wire's caret and selection points, each mapped to the plan: the caret's location (`caret_location.rs`), report current object's line at the caret (`navigator.rs`), say-all's start (`say_all.rs`) and the review presses (`review_text.rs`) become `Position::Caret`; the selection's text (`editing.rs`) becomes `Position::Selection`; the terminal model's (`terminal_model/review.rs`) goes with the model's review, which the provider's steps replace (the backends table).

The design adds no lifecycle, no waiting state, no message, no timer and one copied fact: a range in a job is a value read for one decision, a range in a record is that record's own, and the column and the rebuild offset live only in the navigator's point: the anchor is the reader's handle to the review position, and the offset is a copy of that position taken at the press, replaced with the anchor and used only once the anchor is gone, when text edited above it may have moved it. It adds one state with rules, the navigator's point, in the table above.

Decisions made outside Core: the reader resolves each point and orders two points by the provider's own answer, and chooses the source from the element's interfaces, as above; neither judges a fact Core owns.

## Speech

Each prototype sequence speaks what NVDA's code above speaks, through the same reads in fewer requests, and keeps today's rulings (the review columns, "Bottom", "Top", "Left" and "Right" at the edges, and the review following the caret as the outpost finds it), except:

- Formatting: NVDA's `speakTextInfo` speaks the fields its default formatting settings enable; the prototype reports no formatting, so the claim holds where the slice's scenarios carry none.

The scenarios of the slice's caret key, review key and say-all (the skeleton phase's) check it: Verbatim's replay of its recordings of them against NVDA's speech in their live reference runs.

## Size

Against NVDA's lines for the behaviour, estimates:

| Part | Verbatim | NVDA |
|---|---|---|
| `TextInfo`, its endpoints and lowering, the review position's lowering and column, resolving answers to held ranges | 500 | `TextInfo` and `TextInfoEndpoint`, `textInfos/__init__.py` 344 to 994 and 1017 to 1083, with `api.getReviewPosition` and `review.getObjectPosition`: about 750 |
| `ComparePoints` and `ChunkEnd` in the model, the shared executor and the remote program | 150 | the comparisons in each `TextInfo` class, counted above |
| The basic text's source | 120 | `NVDAObjectTextInfo`, 26, on `OffsetsTextInfo`, which the edit control's source already ports |
| IAccessible2's text source | 350 | `IA2TextTextInfo`, 280 |

The interface itself is about 0.67 times NVDA's (its 500 lines against about 750); the sources are about 1.25 times theirs, the rest of today's text executors reused.

## Steps

The steps the interface uses, against today's (legacy:old/verbatim-model-old/src/batch.rs):

- Covered by today's steps: `Caret`, `ReadText`, `ReadRange`, `Move`, `Select`, `Locate`, `Visible`, `FindText`, `CompareSelection`, `MoveBySentence`, `ReadColours`, and the condition `Test::NotAfter`.
- New, approved:
  - `ComparePoints { subject, point, than }`, answering whether `point` lies before, at or after `than` in the subject's text, by the provider (UI Automation's `CompareEndpoints`, an offset comparison in the offsets sources), with the named miss of a point no longer held. It is NVDA's `compareEndPoints`, which the prototype's review keys need for their edges ("Bottom" when the next line does not start after the review position, `globalCommands.py` 2012; "Left" and "Right" by the line's ends, 2273 and 2358). No step covers it: `Test::NotAfter` only skips a later step, and its skip cannot be told from a skip for another reason; `CompareSelection` compares only selections. The executors already compare two points for `Test::NotAfter`, so the step reuses that code.
  - `PointOf::ChunkEnd`, the end of a `ReadText`'s first chunk, a new variant of an existing field: a later step of the same batch names an expanded range's end (the next-character script compares the moved character with the line's end, `globalCommands.py` 2358). No point covers it: `ChunkStart` names only the start, and the start of the next unit differs from this unit's end at the text's end.
- Removals, approved: the wire's `TextPoint::Caret`, `SelectionStart` and `SelectionEnd`, which the plan never writes (it reads the caret with a `Caret` step); the batch's `spare` field; and `ReadText`'s `movement` field if the terminal design, which uses it, does not keep it.

## Open

- Whether `ReadText`'s `movement` and `whole` fields stay, decided by the terminal design.

## Options weighed, for the ADR

- A range as a held object in the outpost, named by an id: rejected, since every local operation (`copy`, `collapse`, `setEndPoint`) would become a request, and a held range is a second owner of what a record's value says.
- A range as Core's own offsets, with text read whole into Core: rejected, since units are the provider's (Core never splits lines or words itself) and a document cannot be read whole.
- Each NVDA operation as its own request: rejected, since a review key would cost three to five round trips where one batch, one remote program, does the work.
- Answers kept as handles a job reads by place, with no `TextInfo` above them, as today's Core writes them: rejected, since feature code would no longer read line by line against NVDA's.
- Handles to anchors and text objects of their own kind, copyable and kept until the job ends: rejected, since a job asking in a loop would hold every anchor it read and send them all in each held view.
- An endpoint meaning "the text's start or end as it is when read": rejected, since a range kept at the end would follow new output where NVDA's stays.
- The review position read from the caret at every caret event, as NVDA's `handleCaretMove` does: rejected, since an unset position read at the press costs no call per caret move and reads the caret the outpost finds, today's ruled behaviour.
