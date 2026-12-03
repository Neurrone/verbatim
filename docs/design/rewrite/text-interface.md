# The text interface

How Core's features and extensions read and move through text in the rewrite: NVDA's `TextInfo` (ranges, units, the caret and the selection, endpoints, comparison, formatting) over the batch's text steps. It is the skeleton phase's first design, done before the prototype's caret key, review key and say-all ([the skeleton phase](../../roadmap/skeleton.md)). Every choice here is Claude's (2026-12-04) unless marked otherwise; the new steps it needs are Dickson's, listed under "Steps for Dickson's approval". The rewrite's own rules, which this design follows, are [design.md](design.md)'s: above all "Core's state", "Core's queue and its async rules", "What Core may ask" and "Release by held views".

NVDA is cited at the pinned commit `732d1ce2f`; a path is under `nvda/source/`.

## The model

- A range in Core is a value, never a live object: `TextInfo`, its object and its two endpoints. Every read of text, every move and every comparison the provider must make is a step of a batch to the object's reader, as every question is ("What Core may ask").
- An endpoint is one of three things: a position the outpost holds (an anchor, an id of its own kind released by held views like a node, plus a byte offset into the text of the chunk that anchor started, today's `TextPosition`); the start or end of the object's text, which the reader finds when the step runs; or, inside a batch not yet sent, a point an earlier step of that batch will answer (today's `Point::Of`).
- NVDA's operations split in two. Those that only rearrange endpoints (`copy`, `collapse`, `setEndPoint`, reading `start` and `end`) are local: they change the value and send nothing. Those that need the provider (`expand`, `move`, `text`, `getTextWithFields`, `compareEndPoints` across anchors, `updateCaret`, `updateSelection`, `find`, `pointAtStart`) each add one step to the batch being built and return a handle to its answer.
- A job builds every read one decision needs into one batch, sends it with one `cx.ask`, and then decides, in NVDA's order, from the answers. After the answer, each planned endpoint resolves to a held position, so the range can be kept in a record or used in the next batch.
- So a range is both: a position value, whose anchors are ids held like any element. Nothing in the outpost stands for a range; the outpost holds anchors only.

## The types

In Core's `machinery/text/`, GPL tier:

```rust
pub struct TextInfo { obj: ObjRef, start: Endpoint, end: Endpoint }   // a job's range; not Clone: copy() is the one way
pub enum Endpoint { Held(TextPos), Edge(Edge), Planned(StepRef, PointOf) }
pub enum Edge { Start, End }
pub struct TextPos { anchor: AnchorRef, offset: u32 }                 // Copy
pub enum Position { Caret, Selection, First, Last, All }              // NVDA's POSITION_* constants
pub enum Which { StartToStart, StartToEnd, EndToStart, EndToEnd }     // compareEndPoints' and setEndPoint's `which`
pub enum Order { Before, Same, After }                                // a comparison's answer

pub struct HeldRange { start: HeldPos, end: HeldPos }                 // a record's range, its node held beside it
pub struct HeldPos { anchor: Named<Anchor>, offset: u32 }
```

- Units are the model's `TextUnit` (character, word, line, sentence, paragraph, page, and document for NVDA's story). NVDA's reading chunk is not a unit a reader sees: Core resolves it to sentence, paragraph or line from the say-all setting and the provider's units, as NVDA's `_resolveReadingChunkUnit` does (`textInfos/__init__.py` 427 to 436).
- `info.peer()` is the reader that answers the range's object, its outpost, or Core's plain answerer for a plain node.
- `HeldRange` keeps no node: the record that keeps a range names its node beside it, as the navigator's `Review { node, point }` does, so the node is not held twice ([the state plan](../../porting/state.md)).
- `ObjRef` and `AnchorRef` are a job's handles to a node and an anchor in the running entry's ids record. Unlike `IdRef` they are `Copy`, and the ids record keeps every anchor and every text object a job has named until the entry ends; `cx.let_go` does not take them. Reason: NVDA copies text ranges in nearly every script, copies share anchors, and an anchor costs the outpost one kept range for one job's life.
- `cx.hold(|core| ..)` brings a range a record keeps into a job: the closure returns the record's node and `HeldRange`, and `cx.hold` registers their ids in the running entry's ids record and returns a `TextInfo` of `ObjRef` and `AnchorRef`s. A job therefore keeps its anchors even if a later job moves the record on, which a copied anchor value would not. A job hands a range to a record through the record's transition inside `cx.apply`, which turns each `AnchorRef` into a `Named<Anchor>`.
- A chunk's end resolves to its start anchor and its text's length. A chunk cut at 64 KB (`MAX_CHUNK_BYTES`) has no end Core can hold, so resolving a range that ends there answers the named miss `Truncated`; the outpost still resolves the same point exactly inside a batch, where it holds the provider's range.

## The operations

Each NVDA operation, its method and what it sends. The plan, `TextPlan`, is a batch: it implements the model's `Batch` as the tuples of typed steps do (design.md, "Parsing at the boundary"), its steps the same typed text steps, and `cx.ask` returns its answers, `TextAnswers`. A method that sends returns a typed handle into those answers, `got.get(handle)`, whose result names every miss ([Asking the readers](../../porting/readers.md)).

| NVDA | Verbatim | Step |
|---|---|---|
| `obj.makeTextInfo(POSITION_CARET)`, `POSITION_SELECTION` | `t.make_text_info(obj, Position::Caret)`, `Position::Selection` | `Caret`, whose caret or selection ends become the endpoints |
| `makeTextInfo(POSITION_FIRST)`, `POSITION_LAST`, `POSITION_ALL` | `Position::First`, `Last`, `All` | none: `Edge::Start` and `Edge::End` |
| `makeTextInfo(bookmark)`, `api.getReviewPosition()` | `cx.hold(..)` of the record's range | none |
| `info.copy()`, `info.bookmark` | `info.copy()` | none |
| `info.collapse(end)` | `info.collapse(end)` | none |
| `info.setEndPoint(other, which)` | `info.set_end_point(&other, which)` | none |
| `info.expand(unit)` | `info.expand(t, unit)`: the chunk handle; the range becomes the chunk's start and end | `ReadText`, one unit, no movement |
| `info.move(unit, n)` on a collapsed range | `info.move_(t, unit, n)`: the count's handle; the range collapses at the landing | `Move` |
| `info.move(unit, n, endPoint="end")` from a collapsed range | `info.move_end(t, unit, n)`: the chunks' handle | `ReadText`, `n` units |
| `info.compareEndPoints(other, which)`, `info.start <= other.start` | `info.compare_end_points(t, &other, which)`: the order's handle | none when both endpoints are held positions on one anchor; otherwise `ComparePoints` (new) |
| `info.isCollapsed` | `info.is_collapsed(t)` | as `compare_end_points`, start to end |
| `info.text` | `info.text(t)` | none when the range lies in a chunk the batch reads (below); otherwise `ReadRange` |
| `info.getTextWithFields(formatConfig)` | the chunk `expand` or `move_end` read, with its `TextDetails` | the same `ReadText`, its details chosen from the settings |
| `info.updateCaret()` | `info.update_caret(t)` | `Select` of the start, two equal points |
| `info.updateSelection()` | `info.update_selection(t)` | `Select` |
| `info.find(text, caseSensitive, reverse)` | `info.find(t, ..)` | `FindText` |
| `info.pointAtStart` | `info.point_at_start(t)` | `Locate` |
| the visible text (`POSITION_ALL` bounded to the screen) | `t.visible(obj)` | `Visible` |
| `speech.speakSelectionChange(old, new)` | the selection feature's comparison | `CompareSelection`, Core's only |
| the caret watch, `_hasCaretMoved` | the caret key's watch | `WaitForCaret`, Core's only |
| the edit control's sentence move | the sentence keys | `MoveBySentence`, Core's only |

Rules, each with its reason:

- One way to build each batch. A batch whose steps name another step's points is built by the plan, since NVDA's code builds it by changing ranges in place; a batch of steps that name no other step's points is a tuple of typed steps. Reason: a tuple fixes its steps and their references at compile time, which `expand` and `collapse` changing a range's endpoints cannot write, and the plan's handles give the same typed answers.
- One way per read. The plan writes `Position::Caret` as a `Caret` step, never as the wire's `TextPoint::Caret`, so NVDA's one read of the caret is one step whose anchor every later step shares. Reading a range's text is `expand` or `move_end` when it is a unit or a run of units, and `text` otherwise.
- A range cut from a chunk the same batch reads costs no step. NVDA's new-line script expands to the line and sets its end to the caret (`editableText.py` 221 to 226); here the line's chunk carries the caret's offset, so the cut is made on the answer. `text` reads with `ReadRange` only when the range's two ends are not points of one chunk.
- A comparison of two held positions on one anchor is made in Core by their offsets; any other comparison is the provider's, since only it knows its order (a UI Automation range compares only through `CompareEndpoints`).
- `move_` moves from the range's start and collapses the range there: every move in the prototype's NVDA code is made on a collapsed range. NVDA code that moves an uncollapsed range is written `TODO(port): moves an uncollapsed range` until a phase needs it.
- The batch condition `Test::NotAfter` stays for gating a later step of the same batch on a comparison (the terminal's mark search); `ComparePoints` is for a comparison Core decides on. Each has one job.
- Where NVDA reads, decides, and reads again on one branch, both branches' reads go in the one batch when the second read needs no answer of the first beyond a point (NVDA's next-character script expands either the moved character or the old position, `globalCommands.py` 2351 to 2388). A read that depends on a decided value no condition or point can carry is a second `cx.ask`, as the state idioms' walk pattern allows.
- The lowering of an operation to its step and to the points it leaves is written once, in the model crate beside the steps, generic over how a held position is named, so Core's `TextInfo` and the extension interface's text calls cannot disagree.

## How a feature reads

GPL-tier feature code keeps NVDA's names, order and control flow: each `TextInfo` call becomes the method of the same name in the same place, the reads of one decision are gathered before the `cx.ask` that sends them, the decisions follow in NVDA's order, and a `try` around a read becomes a match on that step's outcome. NVDA's review-next-line script (`globalCommands.py` 2001 to 2031):

```rust
pub async fn script_review_next_line(cx: Cx) -> Ended {
    let orig_info = cx.hold(|core| core.navigator.review_position()).await;   // api.getReviewPosition()
    let mut t = TextPlan::new();
    let mut orig_info = orig_info.copy();
    orig_info.collapse(false);
    let mut info = orig_info.copy();
    let res = info.move_(&mut t, TextUnit::Line, 1);
    let mut new_line = info.copy();
    let new_line_text = new_line.expand(&mut t, TextUnit::Line);
    let back = new_line.compare_end_points(&mut t, &orig_info, Which::StartToStart);
    let Ok(got) = cx.ask(stage!("review.next_line", ends_on: [LaterKey]), info.peer(), t).await else { return Ended::Done };
    // the lock-screen check reads Foreground, as NVDA's objectBelowLockScreenAndWindowsIsLocked
    let (Ok(res), Ok(back)) = (got.get(res), got.get(back)) else { return review_missed(cx, got).await };
    if res == 0 || back != Order::After {
        cx.apply(|core| core.say(msg!("review-bottom", "Bottom"))).await;
    } else {
        cx.apply(|core| core.navigator.set_review_position(got.held(&info))).await;
    }
    speak_text_info(&mut cx, got.get(new_line_text), TextUnit::Line, Reason::Caret).await
}
```

The ruled column difference (Dickson, 2026-10-06; [review parity](../../parity/review.md), "Review cursor columns") changes only the position kept: the landed line's chunk is in the answer, so the column is a local offset into it, with no further step.

The caret key's text reads, NVDA's `_caretMovementScriptHelper` and `_hasCaretMoved` (`editableText.py` 70 to 192): `make_text_info(Position::Caret)` and, for Delete, its word expanded, before the key; the watch, `WaitForCaret`; and after it, `make_text_info(Position::Caret)` expanded to the key's unit and spoken. How the held key and the watch's starting point ride in the outpost's one request is the product phase's keys design (index, "Undecided"); until it is built, the prototype's caret key is two requests, a start and a watch, as today.

Say-all, NVDA's `_TextReader` (`speech/sayAll.py` 217 to 446): the say-all record keeps the reader's position as a `HeldRange`. Each read is `reader.move_end(t, unit, READ_AHEAD)` from the position, the chunks spoken without pauses as today, the position moved to the last chunk's end (its `collapse(end=True)`), and each unit's start kept per utterance in the record's `spoken` map. NVDA's `lineReached`, at a unit's index mark, is a job that makes `update_caret` of the unit's start and reads the caret back for the next selection baseline, one request, or sets the review position for review say-all, which sends nothing. Reading 20 units ahead where NVDA reads one is a performance idiom, kept from today's say-all and marked `PERF(port)`.

## Backends

Each object's text is answered by one source in its reader, a `TextSource` (today's trait in `crates/verbatim-reader-rules/src/text/mod.rs`) whose algorithms both executors share; a new backend is a new source, never a new step.

| Backend | Source | NVDA | Phase |
|---|---|---|---|
| UI Automation's text pattern, by plain calls | the outpost's UI Automation source | `UIATextInfo` (`NVDAObjects/UIA/__init__.py` 92 to 1141) | skeleton |
| UI Automation's text pattern, by remote programs | the same steps, a run of fusable steps run as one program by `crates/verbatim-uia-rops` (design.md, "Reader reducers and workers") | none: NVDA makes each call | skeleton |
| The console host and Windows Terminal | the UI Automation source with NVDA's console range rules (`NVDAObjects/UIA/winConsoleUIA.py` 39, 130 and 450) | `ConsoleUIATextInfo`, `_WinTerminalUIATextInfo` | skeleton |
| Edit and rich edit controls' window messages | the edit control's source | `EditTextInfo` (`NVDAObjects/window/edit.py` 166 to 668) | product |
| Scintilla's window messages; a rich edit control's object model | sources of their own; the object model's handle a `Backing::ObjectModel` element | `ScintillaTextInfo`, `ITextDocumentTextInfo` | product |
| IAccessible2's text interface | a source over `IAccessibleText`, by offsets | `IA2TextTextInfo` (`NVDAObjects/IAccessible/__init__.py` 233 to 512) | product |
| An object with no text interface, MSAA or UI Automation | a source over the object's basic text, its name, value and description, by offsets | `NVDAObjectTextInfo` (`NVDAObjects/__init__.py` 54 to 79) | product |
| The terminal's own model in Core | not a text source: it serves the terminal's output reads only, and review and the caret in a terminal go through the provider's steps as in NVDA | `Terminal`, `LiveText` | product, the terminal design |

- An object with no text interface is answered by the outpost, as any text is, replacing today's flat text that Core answers itself, so Core has one path for every review press. It changes nothing users hear: the text is NVDA's basic text, as today's.
- Which source answers an object is the outpost's, from the element's own interfaces, in NVDA's default order: a text pattern, the edit control's messages by window class, `IAccessibleText`, otherwise the basic text. It is not a judgement of a fact Core owns: the backend of each window is Core's choice already, carried by how the node was minted, and the outpost reports the source's kind in the focus read (today's `TextProvider`) for Core's rules, such as whether the text has sentences. An application module that gives an object another source is the office phase's text provider hook ([the office phase](../../roadmap/office.md)).
- Documents (browse mode's buffers), the display model's screen review and control fields are not sources this design adds: the browse phase extends the interface to documents ([the browse phase](../../roadmap/browse.md)), and screen review is [the display model's](../../roadmap/display-model.md).

## Extensions

- An extension reads text through the same operations, sent as a `Wants` batch and checked against its capabilities (extensions-design.md, section 12): the steps of the operations table but `CompareSelection`, `WaitForCaret`, `MoveBySentence` and `ReadColours`, which serve Core's hot path. `ComparePoints` and `ChunkEnd`, if approved, are open to extensions.
- An extension's ranges name anchors that the instance's record in Core names, so held views keep them until the instance or the outpost ends.
- The guest-side form of the operations is part of the extension interface, a public contract, Dickson's in the extensions phase; it lowers through the same model code as Core's `TextInfo`.

## What the prototype needs, and what the product phase adds

The prototype (the skeleton phase): `TextInfo` with `make_text_info`, `copy`, `collapse`, `set_end_point`, `expand`, `move_`, `move_end`, `compare_end_points`, `is_collapsed`, `text` and `update_caret`; `cx.hold`; `HeldRange` in the navigator and say-all records; the UI Automation source by plain calls and remote programs, with the console's range rules; and the steps `Caret`, `ReadText`, `ReadRange`, `Move`, `Select`, `WaitForCaret`, and `ComparePoints` with `ChunkEnd`.

The product phase: the edit control's, Scintilla's, the object model's, IAccessible2's and the basic text's sources; `update_selection`, `CompareSelection` and the selection's reads; `MoveBySentence`; `point_at_start` with `Locate` for the location commands; `Visible`, `FindText` and `ReadColours` for the terminal; formatting read in review and say-all through `ReadText`'s details, with NVDA's formatting memory (below).

Later phases, each deciding its step when it ports the NVDA code that needs it, Dickson's then: control fields and table units (the browse and office phases); the object at a range's start, NVDA's `NVDAObjectAtStart`, for document and screen review; a range from a screen point, for the mouse; the case-insensitive `FindText`, for browse mode's find.

## Performance

Requests are messages to a reader and back; calls are UI Automation calls in the application. NVDA's counts are from `UIATextInfo`'s methods (`NVDAObjects/UIA/__init__.py` 474 to 579 and 1037 to 1139): a caret range is `GetSelection`, `GetElement` and `Clone`, and each of `copy`, `collapse`, `move`, `expand` and `compareEndPoints` is one call. Its `getTextWithFields` is counted as at least one call, `GetText`; it makes more for formatting.

| Sequence (UI Automation) | Verbatim | NVDA |
|---|---|---|
| Review next line | 1 request: `Move`, `ReadText`, `ComparePoints`, one remote program | `copy`, `collapse`, `copy`, `move`, `copy`, `expand`, the comparison, the review position's `copy`, and the text: at least 9 calls |
| Review current, next or previous character | 1 request of 3 to 4 steps, one remote program | at least 9 calls |
| A caret key | 2 requests until the keys design, then 1: `Caret` and the unit before, `WaitForCaret`, `Caret` and the unit after, the polls inside the outpost | the caret range and its bookmark, 5 calls; each poll a caret range and a comparison, 5 calls, every 10 ms; after, `expand` and the text: at least 12 calls and 5 per poll |
| Say-all, per unit | 1 request per 20 units (`ReadText` of 20, one remote program), and 1 per unit reached (`Select` and `Caret`): about 1.05 requests | the move of the end, the bookmark, the text, the collapse, and at the line's mark the bookmark's range and `updateCaret`'s `copy`, `collapse` and `Select`: at least 8 calls |

- A job's text work costs no wake and no call beyond its requests: every local operation runs in Core on values.
- Inside a remote program each step costs calls in the application's process only, so a batch of three steps is one crossing; by plain calls (a program failed, or an edit control's messages), each call is a crossing, as in NVDA.
- These counts are from source; the prototype's live step measures calls, wakes and latency per review key, caret key and say-all unit against `pre-rewrite` (design.md, "Cost per focus").

## Records, lifecycles and states

Added and changed, in the state plan's form:

- `HeldRange { start: HeldPos, end: HeldPos }` and `HeldPos { anchor: Named<Anchor>, offset: u32 }`: the navigator's text point becomes `Point::Text { range: HeldRange, mode: ReviewMode }`, since NVDA's review position is a range, not a point (say-all's review reader sets it to a whole unit, `speech/sayAll.py` 444 to 445); the start marker and say-all's positions hold `HeldRange`s. Each derives `NamesIds`.
- The running entry's ids record keeps the anchors and text objects a job named until the entry ends: a rule, no new state.
- In the outpost, each `Element`'s `Text` keeps its source and the anchors Core may name, as today's text facts do.

Removed:

- The outpost's forgetting of anchors once 64 newer were minted for a node, and Core's separate list of held anchors (`HeldAnchors`): anchors are released by held views, one rule for every id.
- The batch's `spare` field, which kept a caret key's starting point held while another request was out: the key's entry's ids record names it.
- Today's flat text answered in Core: the basic text's source answers it.

The design adds no lifecycle, no waiting state, no message, no timer and no fact held twice: a range in a job is a value read for one decision, and a range in a record is that record's own. It adds no state table, since it adds no state with rules.

Decisions made outside Core: the reader resolves each point and orders two points by the provider's own answer, and chooses the source from the element's interfaces, as above; neither judges a fact Core owns.

## Speech

The design changes no speech. Each prototype sequence speaks what NVDA's code above speaks, through the same reads in fewer requests, and keeps today's rulings (the review columns, "Bottom", "Top", "Left" and "Right" at the edges). The NVDA recordings of the slice's caret key, review key and say-all (the skeleton phase's scenarios) check it.

## Size

Against NVDA's lines for the behaviour, estimates:

| Part | Verbatim | NVDA |
|---|---|---|
| `TextInfo`, its endpoints and lowering, `cx.hold`, resolving answers to held ranges | 450 | `TextInfo` and `TextInfoEndpoint`, `textInfos/__init__.py` 344 to 994 and 1017 to 1083: about 720 |
| `ComparePoints` and `ChunkEnd` in the model, the shared executor and the remote program | 150 | the comparisons in each `TextInfo` class, counted above |
| The basic text's source | 120 | `NVDAObjectTextInfo`, 26, on `OffsetsTextInfo`, which the edit control's source already ports |
| IAccessible2's text source | 350 | `IA2TextTextInfo`, 280 |

The interface itself is about 0.6 times NVDA's (its 450 lines against about 720); the sources are about 1.25 times theirs, the rest of today's text executors reused.

## Steps

The steps the interface uses, against today's (`crates/verbatim-model/src/batch.rs`):

- Covered by today's steps: `Caret`, `ReadText`, `ReadRange`, `Move`, `Select`, `Locate`, `Visible`, `FindText`, `CompareSelection`, `MoveBySentence`, `WaitForCaret`, `ReadColours`, and the condition `Test::NotAfter`.
- New, approved (Dickson, 2026-12-04):
  - `ComparePoints { subject, point, than }`, answering whether `point` lies before, at or after `than` in the subject's text, by the provider (UI Automation's `CompareEndpoints`, an offset comparison in the offsets sources), with the named miss of a point no longer held. It is NVDA's `compareEndPoints`, which the prototype's review keys need for their edges ("Bottom" when the next line does not start after the review position, `globalCommands.py` 2012; "Left" and "Right" by the line's ends, 2273 and 2358). No step covers it: `Test::NotAfter` only skips a later step, and its skip cannot be told from a skip for another reason; `CompareSelection` compares only selections. The executors already compare two points for `Test::NotAfter`, so the step reuses that code.
  - `PointOf::ChunkEnd`, the end of a `ReadText`'s first chunk, a new variant of an existing field: a later step of the same batch names an expanded range's end (the next-character script compares the moved character with the line's end, `globalCommands.py` 2358). No point covers it: `ChunkStart` names only the start, and the start of the next unit differs from this unit's end at the text's end.
- Removals, approved (Dickson, 2026-12-04): the wire's `TextPoint::Caret`, `SelectionStart` and `SelectionEnd`, which the plan never writes (it reads the caret with a `Caret` step); the batch's `spare` field; and `ReadText`'s `movement` field if the terminal design, which uses it, does not keep it.

## Open

- Where NVDA's formatting memory lives, its per-object `SpeakTextInfoState` (`speech/speech.py` 1494 to 1523), decided with formatting in review and say-all in the product phase; the prototype reports no formatting.
- Whether `ReadText`'s `movement` field stays, decided by the terminal design.

## Options weighed, for the ADR

- A range as a held object in the outpost, named by an id: rejected, since every local operation (`copy`, `collapse`, `setEndPoint`) would become a request, and a held range is a second owner of what a record's value says.
- A range as Core's own offsets, with text read whole into Core: rejected, since units are the provider's (Core never splits lines or words itself) and a document cannot be read whole.
- Each NVDA operation as its own request: rejected, since a review key would cost three to five round trips where one batch, one remote program, does the work.
- Answers kept as handles a job reads by place, with no `TextInfo` above them, as today's Core writes them: rejected, since feature code would no longer read line by line against NVDA's.
