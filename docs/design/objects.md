# Object navigation

Scope: the Core lane's rows "base, MSAA, UI Automation and window objects" (2026-12-16) and "the navigator's record" (2026-12-20), with the review and navigation items of `docs/roadmap/product.md` that act on objects: parent, next, previous, first child, next and previous in flow, current object, location, activate, move focus, to focus, and the settings `simpleReviewMode` and `followFocus` with their toggles (lines 393 to 404, 431, 435 to 439, and 517). Review of an object's text is the review row's (2026-12-24); this design gives it the record it reads. Decision row: `docs/roadmap.md` line 217.

Every NVDA line cited is of the pinned source (`nvda/source/`, commit 732d1ce2f), and every claim about the rewrite was checked with a grep on 2026-12-09.

## Inventory first: the steps that exist

The rewrite's step list is `crates/verbatim-model/src/peer/batch.rs` (the `steps!` macro), not `src/batch.rs`, which is the old protocol's list (21 kinds, with `FocusRead` and `Follow`). The peer list has 21 kinds: Read, Test, Related, Ancestors, Descendants, IsOneOf, Activate, TakeFocus, Caret, ReadText, ReadRange, CompareSelection, Select, Locate, MoveBySentence, WaitForCaret, Visible, Move, FindText, ReadColours, ComparePoints. `TakeFocus` was approved on 2026-12-05.

Executors: `crates/verbatim-reader-rules-rewrite/src/execute.rs` (one arm per step) and `node.rs` (`related`, `parent`); `crates/verbatim-reader-windows/src/programs/table.rs` runs only the text steps in remote programs: "`Related` and `Descendants` run by calls until they gain rows" (its `PERF(port)` line 28). `Activate` and `Locate` reach `execute/text.rs`, which answers both as unsupported (217 to 233, "TODO(port): ... location ... and the default action").

Old code: `crates/verbatim-core/src/navigator.rs` did parent, first child, next and previous as one `Related` each, reading the announced set, and activate as one `Activate`; review of the navigator's text was `ReadRange` then `ReadText` at the caret. The old `verbatim-uia-rops/src/batch/` had `walk.rs` (a `Descendants` program, about 50 + 20 + the read's properties instructions per child, at most 60 children a run) and `object.rs` (`Read`, `Test`, `IsOneOf`, `Activate`, `Follow` by calls only; its `activate` refused an element with no action so that the dispatcher walked up the parents, 499 to 504). The old code had no simple review.

| Behaviour | NVDA (pinned source) | Existing step | Gap |
|---|---|---|---|
| Parent, raw | `NVDAObjects/UIA/__init__.py` 2136; `IAccessible/__init__.py` 1229, 2325; `window/__init__.py` 287 | `Related { Parent }`, with NVDA's API correction (`node.rs` `parent`) | executor: the parent of a gone element or of an object whose `accParent` fails, and the desktop as a parent; see "Executor changes" |
| Next, previous, first, last child, raw | UIA 2156 to 2210 (raw tree walker, `correctAPIForRelation`); IAccessible 1263 to 1370 (`accNavigate`, `AccessibleChildren` only as first or last child's fallback, descendant-window check); window 255 to 285 (`GetWindow`, `isUsableWindow`) | `Related { FirstChild, LastChild, NextSibling, PreviousSibling }` | executor only: `msaa_related` finds siblings and children by `AccessibleChildren`, not `accNavigate`; UIA siblings and children get no API correction; window objects' `GetWindow` walk is not there. Not a new kind |
| Simple parent | `NVDAObjects/__init__.py` 982 | `Related { Parent }` repeated, Core classifying each | none |
| Simple next, previous, first, last child | `_findSimpleNext`, 988 to 1018; `presentationType` 910 to 980, UIA 2121 (content and control element), IAccessible `WindowRoot` 2306 to 2323 (`WS_SYSMENU`) | `Related` repeated, Core classifying each node | see "The simple tree" |
| Next and previous in flow | `globalCommands.py` 4616, 4654: compose `simpleFirstChild`, `simpleNext`, `simpleParent` whatever the simple review setting | as the simple tree | as the simple tree |
| Speech of the object reached | `speech.speakObject(reason=FOCUS)`; position from `UIA` 2417 (`PositionInSet`, `SizeOfSet`, `Level`), IAccessible 1782 | `Read` (or `Related`'s `set`) with the announced set | the object speech itself is the announcement port's (`features/announcement.rs` 259 to 262, "TODO(port): the speech itself") |
| Object review text, no text interface | `NVDAObjectTextInfo`, `NVDAObjects/__init__.py` 54 | `Read` of name, value, description; Core builds the text | none |
| Object review text, with text | text interface | `Caret`, `ReadText`, `ReadRange`, `Move` | none |
| Location | `navigatorObject_currentDimensions` 1635 | `Read` of `Rect`; `Locate` for text | executor: `Locate` not ported; the desktop's rectangle is not readable |
| Activate | 1862 | `Activate` | executor: not ported |
| Move focus, then caret to review | 1694; `IAccessible` 1765 (`accSelect` take focus), UIA 1816 (`SetFocus`) | `TakeFocus`, then `Select` with equal points | none |
| To focus | 1668 | `Caret` and `Read` through the focus's plan | none |

Status bar commands (`api.py` 438, `objectFromPoint` at the foreground's bottom left) are review's row, not this one; they would need a point subject later, Say-all's object reading also walks by `simpleNext` (`speech/sayAll.py` 185), which this design's walk serves.

## The simple tree

Classification needs: states (invisible), role, name and description blank or whitespace, the UI Automation content-and-control flag (`IsContent`), a static text's whole text, what NVDA's presentation classes are chosen by ("The presentation classes" below), and the settings `reportLandmarks`, `reportTables`, `reportTableCellCoords`. `roleText` and `landmark` are NVDA's base `None` (`NVDAObjects/__init__.py` 503 to 511 and 1224 to 1228) for MSAA and UI Automation; only the web classes override them (`UIA/web.py` 410 and 420, `IAccessible/ia2Web.py` 194 and 226, `IAccessible/MSHTML.py` 756 and 1128), whose steps are a later decision.

Where the walk runs waits on Dickson. Both options are written here so that either answer can be built; option A is what is built until he answers.

**Option A, Core walks (built).** Core ports `_findSimpleNext` and classifies; each candidate is one batch, `Related<Classified>`, so a move visiting k objects costs k + 1 crossings ("The simple tree's walk in Core" below).

**Option B, the reader walks (recommended to Dickson by the coordinator).** One new step, `SimpleRelated`, runs the whole walk in the reader that keeps the subject, classifying each candidate there with the classification ported into `crates/verbatim-reader-rules-rewrite` (the GPL logic tier, where ported behaviour may live). Core sends the three settings the classification reads in the step, so no matcher form is needed, since the blank test and the steps of `presentationType` are code in the reader, not a pattern Core sends:

```rust
/// A move through NVDA's simple tree, walked and classified by the reader.
pub struct SimpleRelated<S> {
    subject: Subject,
    relation: SimpleRelation,
    formatting: Formatting,   // reportLandmarks, reportTables, reportTableCellCoords
    set: PhantomData<S>,      // what the object found is read with
}
pub enum SimpleRelation { Parent, Next, Previous, FirstChild, LastChild, NextInFlow, PreviousInFlow }
pub enum SimpleFound<S> {
    /// The content object the walk found, kept by this reader.
    Found(Found<S>),
    /// No object: the move's edge message.
    Edge,
    /// The walk reached a window another process serves ("Moving into
    /// another program"); `resume` names the walk's open frames, which this
    /// reader keeps until Core resumes or drops them.
    Crossed { handoff: Handoff, resume: IdRef<Walk> },
    /// The walk's open frames reached NVDA's depth ("The walk's depth").
    TooDeep,
}
```

The in-flow relations are in the step, so each command is one crossing within one program, as next in flow composes `simpleFirstChild`, `simpleNext` and the ancestors' `simpleNext` (`globalCommands.py` 4616 to 4642) in NVDA's process. A walk that crosses into another program continues there: Core asks the serving reader `SimpleRelated` with the handed-off object as its subject and the frame's stage as its relation (`Sibling` continues as `Next` or `Previous`, `Child` as `FirstChild` or `LastChild`, `Climbing` as `Parent` then `Next`), and when that answers `Edge`, Core asks the first reader to resume its frames (`SimpleResume { walk: IdRef<Walk> }`, answering as `SimpleRelated` does). A crossing costs one more crossing per program entered; a walk within one program costs one. The open frames are an `IdRef<Walk>` the reader keeps under the job's hold, dropped by `NodesHeld` as nodes are, so a job that ends drops them.

Costs of option B, against NVDA: the same calls NVDA makes (one walker or `accNavigate` call and the classification's reads per candidate), in the reader's process, with no pipe crossing per candidate; the classification's reads by calls, since the UI Automation remote programs run only text steps today (`programs/table.rs` line 28); a static text with a text pattern reads its document's text in the same step. It needs Dickson's approval as a new step kind (`TakeFocus` was approved the same way, 2026-12-05) and one more for `SimpleResume`.

What changes if B is chosen: `features/navigator/simple.rs` moves to `crates/verbatim-reader-rules-rewrite/src/simple.rs` with its unit tests unchanged; the Core job's walk loop and `Related<Classified>` go; `Classified` becomes the reader's own read; the rig tests of a simple move see one `ask 40 SimpleRelated`.

`Related` does not gain a filter parameter in either option, since a filter with `ControllerFor` or `FirstSelectedItem` would be an invalid combination and its answer cannot say "too deep".

### The walk's depth

NVDA's walk recurses: each layout or unavailable object it enters, and each parent it climbs to, is a new call of `_findSimpleNext` on that object (`NVDAObjects/__init__.py` 998, 1000, 1008, 1010 and 1015), and a sibling walk continues inside the call made for the previous sibling, so a run of layout siblings nests one call per sibling. NVDA sets no recursion limit (no `setrecursionlimit` under `nvda/source/`), so Python's default of 1,000 frames ends a walk whose open calls, with the frames beneath the script, reach it; the script then fails with `RecursionError` and nothing is said. Verbatim's frame stack is NVDA's open calls one for one (a frame is pushed exactly where NVDA calls `_findSimpleNext` and popped where that call returns), so the walk ends, logged with nothing said and the navigator unchanged, when its open frames reach NVDA's depth: 1,000 less the frames beneath a script's first `_findSimpleNext` in NVDA. That figure is measured once with `tools/nvda-headless/trace.py` over a simple-review move before the build, and written as a constant citing the trace. The 1,000-visit cut is removed: NVDA has no bound on the objects visited, only on the calls open.

## Decisions

- Both trees are ported: the full tree and simple review, chosen by `simpleReviewMode` with NVDA's name, simple review off by default where NVDA's is on; next and previous in flow use the simple tree in either setting, as NVDA's do (Dickson, 2026-12-09; [the parity entry](../parity/review.md), "Navigation tree shape").
- When object navigation reaches an object in a window another program serves, that program's outpost reads it, as the old code did (Dickson, 2026-12-09; "Moving into another program").
- Every difference from NVDA this design found is matched, not recorded as pending (Dickson, 2026-12-09); those that need a decision of his are under "Open for Dickson".
- Where the simple walk runs is his to decide; option A is built until he does (Dickson, 2026-12-09).
- `simpleReviewMode` and `followFocus` join the settings file with NVDA's names (Dickson, 2026-12-09).
- No new waiting request or queue hook: Core's reducer runs the navigator commands as event-queue jobs. The navigator below the lock screen rides on the pending lock-screen placement.
- This work is built from NVDA's pinned source with no captures or recordings; unit tests whose expected moves and speech cite NVDA's lines stand in for recordings (Dickson, 2026-12-09). The walk's depth is the one figure taken from a trace.

The decisions this design makes are Claude's, listed in "Claude's decisions" for Dickson to reverse.

## The navigator's record

NVDA keeps the navigator object as one global (`globalVars.navigatorObject`), written by `setNavigatorObject` (`api.py` 317 to 356), which also drops the review position (332 to 334); `setFocusObject` calls it for every focus while `followFocus` is on (189 to 190). NVDA starts with the desktop's object as its focus and its navigator (`core.py` 608 to 612). The review position belongs to the navigator: `getReviewPosition` makes one from the navigator when none is stored (235 to 244).

The navigator has its own record, `core.navigation` in `machinery/navigator.rs`, and the review position lives in it:

```rust
/// NVDA's navigator object (`api.py` 294 to 356), with the review position
/// in it, NVDA's `reviewPosition` (235 to 244).
enum Navigator {
    /// The desktop's object: at start, as NVDA's (`core.py` 612), and
    /// wherever NVDA's navigator would be the desktop.
    Desktop { review: Review },
    /// The committed focus. `instance` says which of NVDA's instances it
    /// is: the focus's own, or an equal one a move reached.
    Focus { review: Review, instance: Instance },
    /// An object a command reached, kept by the run serving its window.
    Object { object: Held, review: Review },
    /// An object whose reader ended, as NVDA keeps a dead object.
    Gone { object: Named, review: Review },
}
enum Instance { TheFocus, Reached }
/// A held object: its node, its nearest window and its identity, as the
/// read that reached it found them.
struct Held { node: IdRef<Node>, window: NodeWindow, identity: Option<Identity> }
/// An object no run keeps: its window and its identity, by which a new run
/// may find it again.
struct Named { window: NodeWindow, identity: Option<Identity> }
```

There is no `Unheld`: NVDA always has a navigator object (`core.py` 612; `api.py` 317 to 356 never clears it). Every command's "No navigator object" branch is NVDA's `not isinstance(curObject, NVDAObject)` (`globalCommands.py` 1517), which its start-up makes unreachable; Verbatim's commands have no such branch either.

`Instance` is NVDA's two instances of one object. A move onto the focus makes a new instance equal to the focus (`eventHandler.py` 196 to 211), whose speech cache starts empty (`speech/speech.py` 769 to 773) and which no event reaches, since events run on the focus's instance. So a navigator that is `Focus { instance: Reached }` speaks through `speak_object`, which writes no `Reported`, with `say_about`, since NVDA marks it as having had focus; one that is `Focus { instance: TheFocus }` speaks through `speak`, writing the focus's `Reported`, as current object on NVDA's focus instance writes its cache. The cache matters only to change speech (777 to 786), so this keeps a later value or state change of the focus from being judged against what current object said of another instance.

The `window` and `identity` in `Held` are the object's own facts, read with it and never changed, not copies of another record's: the window names the run that keeps the node ("Moving into another program") and the parent a hung application's fallback asks ("Failures"); the identity is what `Gone` keeps.

The transitions, each a method, each made only in a job at the front of Core's queue:

| Transition | NVDA | Who makes it |
|---|---|---|
| `followed()`: any variant becomes `Focus { review: Unset, instance: TheFocus }` | `setFocusObject` with `followFocus` on (`api.py` 189 to 190), `setNavigatorObject` dropping the review (332 to 334) | `Core::commit`, when `FollowFocus` is on |
| `left(old: Option<Held>, same: bool)`, with `FollowFocus` off: `Focus` becomes `Object` of the old focus, or `Gone` when the old focus had no node; then, whatever the variant, when the navigator's object is the new focus (`same`), it becomes `Focus { review, instance: Reached }` with its review position kept | `followFocus` off leaves the navigator (189); `handleCaretMove` then moves its review position whenever the navigator equals the object of the caret (`review.py` 174 to 176) | `Core::commit`, when `FollowFocus` is off, given the old focus before the commit replaces it and the equality the commit judged ("Follow focus off") |
| `moved(held, Reached)`: `Focus { review: Unset, instance: Reached }` when the reader found the object reached equal to the focus, else `Object { object: held, review: Unset }` | `setNavigatorObject(obj)` (317 to 334) | the navigator commands' jobs |
| `back_to_focus(review)`: `Focus { review, instance: TheFocus }` | `setNavigatorObject(focus)` then `setReviewPosition` at the caret (`globalCommands.py` 1669 to 1676) | to focus |
| `to_desktop()`: `Desktop { review: Unset }` | `setNavigatorObject(desktop)` | a move that reaches the desktop ("Moving into another program") |
| `ended(run)`: `Object` of the run becomes `Gone` with its window and identity, the review `Unset` when its range was the run's; `Focus` with a range of the run keeps `Focus` with the review `Unset` | NVDA keeps its object, alive when the program lives and dead when it ended; the review position's anchors were the run's, which no other run holds | the peers job (`machinery/peers.rs`), beside `focus.ended` |
| `found_again(held)`: `Gone` becomes `Object` with the same review | none: NVDA's object never left | a command that found a `Gone` object again in its window's new run ("A reader that ended") |
| `review_to(of, review)`: writes while `Focus`, either instance | `handleCaretMove` (`review.py` 159 to 190), which compares by equality, so a reached instance equal to the focus moves too | the caret job (`editable_text.rs`); the review row |

Later writers, each NVDA's call of `setNavigatorObject`, use `moved` or `back_to_focus` and are their own rows' work: say-all's object reading (`speech/sayAll.py` 193), the selection in a list the focus controls (`NVDAObjects/__init__.py` 1329), the lock's save and restore (`docs/porting/state.md` 189), the status bar (`globalCommands.py` 2997), the mouse (`globalCommands.py` 1440) and the application modules.

The review position's object kept apart from the navigator (`docs/roadmap/product.md` 517) is NVDA's pair of globals: `setReviewPosition` clears the navigator (`api.py` 275 to 278), and `getNavigatorObject` derives it from the review position (296 to 308). The review row adds that variant, `FromReview { range }`, with its first writer; this build has none.

### The focus Verbatim holds no node for

NVDA acts on its focus object whatever it is. Verbatim's committed focus can have no node: `Reach::Unfound` (its reader found no node for it) or `Now::Detached` (the reader holding its node ended). A command on `Focus` then names the focus to its window's reader again, by the identity the commit read: an MSAA identity as `Subject::Msaa { ids, redirect: None }`, a window's own object as `Subject::Window`, and a UI Automation element as `Subject::Element` ("Open for Dickson"); the reader answers its node, which the command uses and the record does not keep, since the focus is the focus record's. A focus whose identity is `None`, or whose window no process serves, is read by the line's read the commit holds, for speech, and each relation is its edge message, as NVDA's object whose calls fail answers `None` (`UIA/__init__.py` 2162 to 2164).

### A reader that ended

`Gone` is NVDA's object after the reader that kept it ended. NVDA's object lives on when only Verbatim's outpost ended, and is dead when its program ended. A command on `Gone` first names the object to its window's reader, as above; found, the navigator becomes `Object` again (`found_again`) and the command goes on; not found, or with no process serving the window, the command acts on a dead object as NVDA's does: a parent asks the window's parent ("Failures", the hung parent's fallback, NVDA's `super().parent`, `UIA/__init__.py` 2144 to 2145, `IAccessible/__init__.py` 1256 to 1258), every other relation says its edge, and current object speaks the last read, which needs the capture listed under "Open for Dickson".

### Follow focus off

NVDA leaves the navigator where it is, and its review position moves with the caret whenever the navigator equals the caret's object (`review.py` 174 to 176, NVDA's `!=` being `_isEqual`, `IAccessible/__init__.py` 906). Equality of two objects does not change, so Core judges it once, at the commit, rather than at every caret move: with `FollowFocus` off and the navigator `Object` held by the run that reads the new focus, the focus job adds one `IsOneOf { subject: the navigator's node, candidates: the new focus }` to the batch that reads the focus, and the commit passes its answer to `left`. Objects held by different runs are never equal ("Moving into another program"), so no step is added then. With `FollowFocus` on, the job adds nothing.

## Commands

Each is a global command (`Scope::Global`) in a new `features/navigator.rs`, with NVDA's gestures, the layout ones included, as `GestureId::as_str` spells them, and `Flags::safe_on_lock_screen` for the scripts in NVDA's safe list (`utils/security.py` 110 to 123: current, location, to focus, move focus, parent, next, previous, first child, next and previous in flow, activate). Each reads the navigator with `Cx::decide` at its first turn (design.md, "Core's queue and its async rules", rule 4), asks, then writes the navigator once from its answer. No command has a no-navigator branch, since NVDA's navigator always exists ("The navigator's record"); a `Desktop` navigator is asked as the desktop, a `Gone` one as "A reader that ended" says, and a focus with no node as "The focus Verbatim holds no node for" says. "No focus" (1700) is unreachable for the same reason: NVDA's focus is the desktop before any other (`core.py` 611).

| Command | NVDA | Gestures (NVDA's) | What the job does |
|---|---|---|---|
| Parent | 1738 to 1767 | `NVDA+numpad8`, laptop `NVDA+shift+upArrow` | `simpleParent` or `parent` by `SimpleReviewMode` |
| Next | 1769 to 1797 | `NVDA+numpad6`, laptop `NVDA+shift+rightArrow` | `simpleNext` or `next` |
| Previous | 1799 to 1826 | `NVDA+numpad4`, laptop `NVDA+shift+leftArrow` | `simplePrevious` or `previous` |
| First child | 1828 to 1860 | `NVDA+numpad2`, laptop `NVDA+shift+downArrow` | `simpleFirstChild` or `firstChild` |
| Next in flow | 4606 to 4642 | `NVDA+numpad3`, laptop `shift+NVDA+]`, and the 15 local layouts | simple tree always: first child, else next, else the nearest simple ancestor's next |
| Previous in flow | 4644 to 4675 | `NVDA+numpad9`, laptop `shift+NVDA+[`, and the 15 local layouts | simple tree always: previous then its deepest simple last child, else the simple parent |
| Current object | 1504 to 1563 | `NVDA+numpad5`, laptop `NVDA+shift+o` | press 1: object speech, reason `QUERY`; press 2: spelled; press 3: copied |
| Location | 1567 to 1665 | `NVDA+shift+numpadDelete`, laptop `NVDA+shift+delete` | press 1: the review position's point, else the object's edges; press 2: the object's edges |
| To focus | 1658 to 1683 | `NVDA+numpadMinus`, laptop `NVDA+backspace` | navigator to the focus, review at its caret, "Move to focus" and the focus spoken |
| Move focus | 1685 to 1730 | `NVDA+shift+numpadMinus`, laptop `NVDA+shift+backspace` | press 1: "Move focus" and `TakeFocus`; press 2: caret to the review position, the line spoken |
| Activate | 1852 to 1903 | `NVDA+numpadEnter`, laptop `NVDA+enter` | a click at the review position's start for an object in the foreground; else the navigator's default action, else its parents' |
| Toggle simple review | 1488 to 1502 | none | writes `SimpleReviewMode`, says the new state |
| Toggle focus moves navigator | 3402 to 3417 | `NVDA+7` | writes `FollowFocus`, says the new state |

The press count is `Core::press_count` (`core.rs` 113). Touch gestures and braille are not built; each `ui.reviewMessage` is speech only until braille is (`ui.py` 208 to 216).

### The speech in each sequence

Each line names the NVDA line that produces it. "Object speech" is the announcement port's `speakObject` of the object read, with the reason named.

| Sequence | Verbatim says | NVDA |
|---|---|---|
| A move from the desktop | parent: "No containing object"; next and previous: their edges; first child: the first top-level window, read by its program's outpost | `window/__init__.py` 255 to 293 |
| Parent found | object speech, reason `FOCUS` | 1757 to 1758 |
| Parent none | "No containing object" | 1748 to 1750 |
| Next found / none | object speech, `FOCUS` / "No next" | 1787 to 1788 / 1778 to 1780 |
| Previous found / none | object speech, `FOCUS` / "No previous" | 1816 to 1817 / 1807 to 1809 |
| First child found / none | object speech, `FOCUS` / "No objects inside" | 1847 to 1848 / 1838 to 1840 |
| Next in flow found / none | object speech, `FOCUS` / "No next" | 4638 to 4639 / 4629 to 4631 |
| Previous in flow found / none | object speech, `FOCUS` / "No previous" | 4671 to 4672 / 4663 to 4665 |
| A move's target below the lock screen while locked | "Action unavailable while Windows is locked" | 1760, 1790, 1819, 1850, 4641, 4674; `gui/blockAction.py` 62 to 66 |
| Current object, press 1 | object speech, reason `QUERY` | 1559 to 1560 |
| Current object, press 2 | spelled: the name, then the selection or else the line, for an object with a text interface; the name and value for one without; blank text says nothing | 1529 to 1555 |
| Current object, press 3 | copied, then "Copied to clipboard: " and the text, or the count of characters from 1024, or "Unable to copy" | 1557; `api.py` 399 to 425; `ui.py` 219 to 243 |
| Current object below the lock screen | "Action unavailable while Windows is locked" | 1522 to 1528 |
| Location, press 1 | "Positioned at x, y" for the review position's point; else the object's edges; else "No location information" | 1584 to 1585 and 1566 to 1572; `textInfos/__init__.py` 458 to 465 |
| Location, press 2 | "Object edges positioned l percent from left edge of screen, t percent from top edge of screen, width is w percent of screen, height is h percent of screen", each to one decimal; else "No location information" | 1595 to 1596, 1635 to 1640; `NVDAObjects/__init__.py` 650 to 672 |
| To focus | "Move to focus", then the focus's object speech, reason `FOCUS`; before any focus, the desktop's | 1682 to 1683; `core.py` 611 |
| To focus while locked below the lock screen | "Action unavailable while Windows is locked" | 1677 to 1679 |
| Move focus, press 1 | "Move focus", then the focus moves and its focus event speaks as any other | 1704, 1712 |
| Move focus, press 2 | the line at the new caret, reason `CARET`; with no caret, "No caret" | 1730 / 1726 |
| Activate on an object in the foreground with a point | the click, then "Activate" | `textInfos/__init__.py` 724 to 738; `globalCommands.py` 1872 to 1877 |
| Activate on an object in the foreground with no point | nothing, and nothing activated | `textInfos/__init__.py` 622 to 624; 1878 to 1879 catch only `NotImplementedError` |
| Activate's default action done | the action's name, else "Activate" when the name could not be read | 1886 to 1897 |
| Activate, nothing on the navigator or its parents | "No action" | 1903 |
| Toggle simple review | "Simple review mode on" / "Simple review mode off" | 1500 / 1496 |
| Toggle focus moves navigator | "focus moves navigator object on" / "... off" | 3415 / 3411 |
| A move whose relation call fails | as an edge: "No next" and the rest | NVDA's relations answer `None` on a failure (`UIA/__init__.py` 2162 to 2164; `IAccessibleHandler/__init__.py` 494 to 499) |

New messages: `MoveFocus`, `NoLocationInformation`, `WindowsLocked`, `SimpleReviewModeOn` and `Off`, `FocusMovesNavigatorOn` and `Off`; new phrases with values: the object's edges, the point, and the copy's confirmation. "No next", "No previous", "No containing object", "No objects inside", "No navigator object", "No focus", "Move to focus", "Activate", "No action", "No caret" and "Unable to copy" exist (`crates/verbatim-model/src/speech.rs` 300 to 357).

### Lock screen

NVDA refuses a navigator, review position or move target below the lock screen while Windows is locked (`utils/security.py` 155 to 199, `api.py` 330). Core has no lock state yet: `Gate::NOW` holds `Session::Unlocked` (`machinery/commands.rs` 410 to 423). The commands are marked safe on the lock screen as NVDA's are, and each job calls one check before it speaks or writes the navigator, a match on the gate's session: `Session::Unlocked` answers "not below"; `Session::Locked` is the lock's port's arm, which `Gate::NOW` never reaches until that port makes the session a fact, so the build writes it as `unreachable` with the lock's port named in its `TODO(port)`. The lock's port gives it its rule (`_isObjectBelowLockScreen`, `utils/security.py` 211 to 298), which judges the object's window by z-order; that placement is the pending decision the decisions above name.

## Moving into another program

NVDA reads every object in its own process. Verbatim reads each object in the outpost of the program that serves its window, so a move that leaves the program crosses to another outpost, as the old code did: the outpost's walk stopped at a window another process serves (`crates/verbatim-win32/src/provider.rs` 127 to 147, `parent_across_process_boundary`, used by `crates/verbatim-uia/src/client.rs` 661 to 672 and `crates/verbatim-outpost/src/outpost/read.rs` 451 to 464), each reached node carried its window, and the next command asked `Reader::Outpost(window.process)`, or stayed put when no process served the window (`crates/verbatim-core/src/navigator.rs` 1 to 14 and 196 to 214). A window's attention was judged by its process or by its being inside the foreground window, as Settings' content (`SystemSettings`) is inside `ApplicationFrameHost`'s frame (`crates/verbatim-core/src/event_queue/mod.rs` 238 to 246, `attends`).

The rule: **every node is kept by the run that serves its nearest window.** An executor never keeps an object whose nearest window another process serves.

Where a crossing happens. Every relation that leaves a program lands on a window's own object, by NVDA's own API correction: a window object's relations are `GetWindow` and `GA_PARENT` walks that answer windows (`window/__init__.py` 255 to 293); a UI Automation relation whose element is another window's root is rebuilt from that window (`UIA/__init__.py` 2130 to 2134; `window/__init__.py` 319 to 330); an MSAA window root's parent, next and previous are its window's (`IAccessible/__init__.py` 2325 to 2334); and an MSAA object whose `accParent` fails falls back to its window's parent (1256 to 1258). The raw view's parent across the boundary is the old code's: the parent window, or a top-level window's visible owner (`provider.rs` 150 to 175), which is how Settings' content window reaches `ApplicationFrameHost`'s frame. A UI Automation element of another process's window that is not that window's root, which NVDA keeps in UI Automation (`UIA/__init__.py` 2131 to 2133), is handed off at its nearest window's element by its runtime id ("Open for Dickson").

Which reader answers each move:

| The navigator | Asked of | Crossing |
|---|---|---|
| `Focus` | the focus's run, through the focus's plan | as below |
| `Object { object }` | the run its node is kept by, which serves `object.window` | as below |
| `Desktop` | the listener ("Open for Dickson"), with `Subject::Window { which: Handle(desktop) }`: its relations are `GetWindow` and `GetTopWindow` walks, which call into no application (`window/__init__.py` 255 to 285) | its first and last child, a top-level window, are always handed off |
| `Gone` | its window's serving run, after naming it again ("A reader that ended") | as below |

How a node reached across the boundary is handed to the serving outpost. `Related`'s answer gains one variant per object found, so that an executor never keeps a node outside its program:

```rust
pub enum Reached<S> {
    /// An object of this program, kept by this run.
    Here(Found<S>),
    /// An object of a window another process serves (or the desktop's): the
    /// window, which says its serving process, and which of its objects.
    Across(Handoff),
}
pub struct Handoff { window: NodeWindow, object: WindowObject }
pub enum WindowObject {
    /// The window's own object, in the API NVDA's `findBestAPIClass` gives
    /// it for the relation (`window/__init__.py` 319 to 330), chosen by the
    /// reader with Core's standing verdicts.
    Own { backend: Backend },
    /// A UI Automation element of the window that is not its root, by its
    /// runtime id ("Open for Dickson").
    Element { runtime_id: RuntimeId },
}
```

Core answers `Across` by asking the window's serving reader (`Thing::from(&handoff.window)`, which starts its outpost if none runs, `machinery/reducer.rs` 1201 to 1222): one batch, `Read<Announced>` of `Subject::Window { which: Handle(window), backend, visible: false }` (or the element's subject) with its node, and the `IsOneOf` against the focus when the focus is that run's. The navigator then becomes that object, kept by that run; a window whose `desktop` flag is set becomes `Desktop` (`to_desktop`). A cross move costs two crossings, one to each outpost, and the second outpost's start when it was not running.

When no outpost serves the window. `ServedBy::Unreadable`, a `ProcessKey::Unopenable` process (one Windows lets no one open, such as a higher integrity's), or a run that answers `NotThere`: the navigator stays where it was and nothing is said, logged, as the old code stayed put (`navigator.rs` 203 to 207). NVDA reads such a window (UIAccess lets it read a higher integrity's), so this is a limit of the trust boundary, not a choice of this design: "Open for Dickson".

The comparison with the focus. `candidates_beside` compares the object reached with the focus only when both are kept by one run. That stays, and is now exact rather than a limit: since every node is kept by the run serving its window, two objects kept by different runs are in windows of different processes, and an object belongs to one process, so they are never equal and NVDA's `==` would answer false; no step is spent. An object handed off to the focus's run is compared in the second batch, so a move from another program onto the focus leaves the navigator `Focus { instance: Reached }`.

Attention. A navigator command is the user's and acts in any window, the foreground's or not, as NVDA's do; `attends` judged events, not commands, and the rewrite's event judging keeps it where it is. A command's crossing therefore needs no attention rule.

## The tree moves and the batches they send

### The full tree

One batch per move, asked about the navigator: `Related<Announced> { subject, relation }`, and, when the navigator is an `Object` and the committed focus's node is of the same reader run (objects of different runs are never equal, "Moving into another program"), `IsOneOf { subject: Item { of: 0, index: 0 }, candidates }` conditioned on the `Related` having found a node. The focus's node is sealed (`FocusNode`'s fields are private, `focus.rs` 235 to 238; design.md 439), so the candidates come from a new sealed constructor, `FocusNode::candidates(&self) -> Candidates`, giving `Candidates::Equal(node, [])` (`peer/batch.rs` 595) without lending the node itself. A navigator on the focus is asked through the focus's plan (`FocusNode::plan`, `focus.rs` 1358), so the focus's subject stays sealed; it needs no comparison, since nothing one step from the focus is the focus. The answer's node becomes the navigator by `moved(node, Reached::TheFocus)` when the `IsOneOf` matched, else `Reached::Other`; an `Across` answer is read by the serving reader first ("Moving into another program").

`Announced` is the announcement's set (`ControlRead`, `features.rs` 39 to 52, with what the announcement port adds: position, keyboard shortcut and `TextSummary`, NVDA's text content, `speech/speech.py` 904 to 922), so a navigator object and a focus are presented from one read set.

Cost: one crossing; NVDA's calls (one relation call, the reads of the set) and one comparison (`node.rs` `same`, 732 to 738: UI Automation's `CompareElements`, or for two MSAA objects that are not one COM object up to the window, identity and three field reads, 754 to 777).

### The simple tree

This is option A, as built. Core ports `presentationType` and `_findSimpleNext` as a pure function and a stack machine in `features/navigator/simple.rs`. Each candidate is read by one batch, `Related<Classified> { subject, relation }`, and Core classifies the answer before choosing the next question. A candidate answered `Across` is read by its window's reader as a full move's is, and the walk goes on there, since Core keeps the frames.

`Classified` is the property set the classification reads: `Role`, `States`, `Name`, `Value`, `Description`, `HasTextPattern`, `IsContent`, and what the presentation classes are chosen by, below.

### The presentation classes

NVDA chooses an MSAA object's classes from the ids its instance carries, which its constructor takes from oleacc's identity of the object (`getIAccIdentity`, `IAccessible/__init__.py` 799 to 808), whether the object came from an event, a window or `accNavigate`: so an object a walk reaches has them too. Today's executor gives a walk-reached MSAA object no identity, and maps MSAA's client role to `Role::Pane`, so none of the five can be told apart, which is why the build left them out. What the readers must report, for every MSAA object they answer:

- Its identity with oleacc's ids (`IAccIdentity::GetIdentityString`, the window, object id and child id), `None` only when oleacc gives none, as NVDA's `Identity` is then `None` (801 to 802).
- Its raw MSAA role, a new property `MsaaRole` (`ROLE_SYSTEM_WINDOW`, `ROLE_SYSTEM_CLIENT`, or another), since the model's `Role` maps both away.
- Whether it is an IAccessible2 object, which NVDA never classes as a generic client (762 to 764): `Identity` already tells an IAccessible2 object.
- Its window's class (`WindowClass`, which exists), its child count (`ChildCount`, which exists, read only for a client object at child 0 with no other class, as NVDA asks it, 765 to 776), and, for a window object, `WS_SYSMENU` (the new `SystemMenu`).

With those, each class is a behaviour chosen by `behaviours::choose` from the read's `ClassRead`, as the focus's are:

The backends' presentation classes, which NVDA chooses before `presentationType` is asked and which override it, become behaviours. None exists today: `Is` has only `EditableText` and `TreeViewItem` (`features/behaviours.rs` 19 to 31), and `split` chooses nothing else. Each is added to `Is`, to `choose`, and to `ClassRead`, which gains `child_count`:

| Behaviour | NVDA | Chosen when | Presentation |
|---|---|---|---|
| `WindowRoot` | `IAccessible/__init__.py` 752 to 754, 2306 to 2323 | MSAA object at `OBJID_WINDOW`, child 0, `MsaaRole` window (at another object id, NVDA's `GenericWindow`, which changes only its text interface) | unavailable when invisible; layout when its window has no `WS_SYSMENU`; else content |
| `Desktop` | `window/__init__.py` 126 to 127, 409 to 413 | window class `#32769` | the name "Desktop"; the presentation of its MSAA object |
| `GenericClient` | `IAccessible/__init__.py` 760 to 777, 2288 to 2291 (`ContentGenericClient`) | MSAA object at `OBJID_CLIENT`, child 0, not IAccessible2, `MsaaRole` client, `ChildCount` 0, and no window class chosen | content; its role becomes `Unknown` |
| `ListviewPane` | `IAccessible/__init__.py` 2800 to 2805, map 2913 | window class `listview`, MSAA role client | content; its role becomes `List` |
| `Titlebar` | `IAccessible/__init__.py` 756 to 757, 2778 to 2785 | MSAA object at `OBJID_TITLEBAR`, child 0 | layout; its description becomes empty |

`LiveText` (`behaviors.py` 372 to 383) is content; Verbatim has no such behaviour until the terminal and live text port (`docs/roadmap/product.md` 114), which adds its rule to the classification's overrides.

The classification, NVDA's `presentationType` (`NVDAObjects/__init__.py` 910 to 980), in order:

1. `INVISIBLE` in the states: unavailable (912 to 913).
2. The role a landmark or a region, or a landmark, with `reportLandmarks` off: layout (915 to 919). The model has neither role, and no base backend reports a landmark; the step is ported for the web backends.
3. A `roleText`: content (921 to 924). None for the base backends.
4. A static text: content when its text is not blank, else layout (927 to 929). Its text is `basicText`, the name, value and description joined (`NVDAObjects/__init__.py` 54 to 69 and 1450 to 1463), unless it has a text pattern (`UIA/__init__.py` 1802 to 1814), when it is the whole document's text.
5. The roles unknown, pane, text frame, root pane, layered pane, scroll pane, split pane, section, paragraph, title bar, label, whitespace and border: layout (931 to 946). Of these the model has `Unknown`, `Pane`, `TitleBar`, `Whitespace` and `Border` (`crates/verbatim-model/src/tree.rs` 24); the rest come only from other backends and join with them.
6. A name and a description that are both blank, whitespace counting as blank (951 to 954), and the role window, panel, property page, text frame, grouping, option pane, internal frame, form, table body or region: layout (955 to 967); a table with `reportTables` off: layout (969 to 970); a row, column or cell with `reportTables` or `reportTableCellCoords` off: layout (971 to 979).
7. Otherwise content (980).

Then the overrides: a behaviour in the table above gives its presentation in place of the steps; a UI Automation element that is content must also be a content and a control element, else it is layout (`UIA/__init__.py` 2121 to 2128).

Two properties can be missed two ways, and each is a variant, never a default:

- `IsContent`: `NotApplicable` for an object that is not a UI Automation element, `ReadFailed` when the cached read failed. NVDA's cached read raising fails the script, which says nothing, so a candidate whose read failed ends the walk with nothing said, logged.
- `SystemMenu`: `NotApplicable` for an object that is not a window root, `ReadFailed` when `GetWindowLong` failed. NVDA's failed `GetWindowLong` gives a style of 0 (`winUser.py` 677 to 678), so `ReadFailed` classifies as layout, as NVDA does.

The machine holds a stack of frames, each one of NVDA's calls of `_findSimpleNext(useChild, useParent, goPrevious)` (988 to 1018):

```rust
/// One call of `_findSimpleNext` on `node`.
struct Frame { node: IdRef<Node>, stage: Stage }
/// Where the call is. The first stage is chosen when the frame is pushed:
/// `Child` for a call with `useChild`, else `Sibling`.
enum Stage {
    /// Asking the first (or last) child; then `Sibling { then: Climb::No }`,
    /// since NVDA's child call never climbs (1005, 1012).
    Child,
    /// Asking the next (or previous) sibling; `then` says whether the call
    /// climbs when there is none (`useParent`).
    Sibling { then: Climb },
    /// Climbing: asking `at`'s presentation, then `at`'s siblings.
    Climbing { at: IdRef<Node> },
}
enum Climb { Yes, No }
/// What the machine wants next.
enum Next { Ask { of: IdRef<Node>, relation: Relation }, Found(Candidate), Edge, TooDeep }
```

Each answer drives one rule: a content node is found; a layout node pushes a frame starting at `Child` (1004 to 1005, 1011 to 1012); an unavailable node pushes one starting at `Sibling { then: Climb::No }` (1006 to 1007, 1013 to 1014); no node, or a frame returning none, moves the frame to its next stage, `Child` to `Sibling { then: Climb::No }`, and `Sibling { then: Climb::Yes }` to `Climbing`, while `Sibling { then: Climb::No }` pops; climbing asks the parent's parent until a parent is content or there is none (1015 to 1018). `simpleFirstChild` and `simpleLastChild` start with the child's own presentation (1026 to 1046), `simpleParent` asks parents until one is content (982 to 986), and the flow commands compose these (4616 to 4675). NVDA computes `simpleFirstChild`, `simpleNext` and `simpleParent` twice in `nextInFlow` (4619 to 4627); Core computes each once, which changes no speech.

A walk ends at NVDA's depth ("The walk's depth"), logged, with nothing said and the navigator unchanged; the 1,000-visit cut the build has goes.

Under option A a walk holds Core's queue for each of its crossings, as any job holds it while it asks; under option B for one per program entered.

`Related`'s probes of a window's API (`node.rs` 583) are not kept between candidates: each candidate's step probes again a window that neither its class nor Core's standing verdicts decide, at most one probe per such window per step, so a walk across k candidates in one undecided window makes up to k probes where NVDA's half-second verdict makes one. Keeping them would add a field to `Related`'s answer, as `Ancestors` answers its probes (`execute.rs` 750 to 770); it waits for a measurement, by the rule that chose option A.

A static text candidate with a text pattern costs one more batch, `ReadRange { start: Start, end: End }`, for its whole text (927 to 929). The node found is then read by one more batch: `Read<Announced>` and, as in the full tree, the `IsOneOf` against the focus.

Cost of a simple move that visits k nodes: k + 1 crossings, plus one for each static text with a text pattern among them; NVDA's calls for each node visited (one relation call, the classification's reads), the arrival's reads and one comparison. Each answer changes the nodes Core holds in the outpost, so each batch is followed by one `NodesHeld` write and the outpost's reader wake (`books/dev/src/reference/performance.md` 606 to 607).

### The other commands' batches

| Command | Batch, asked about the navigator (through the focus's plan when it is `Focus`) | Crossings |
|---|---|---|
| Current object, press 1 | `Read<Announced>` | 1 |
| Current object, presses 2 and 3 | `Read<Announced>`, with `TextSummary` for an object with a text interface | 1, then the clipboard's write and read back on Core's shell (`Cx::blocking`) |
| Location | for `Review::Unset`: `Caret`, then `Locate` at the caret if it found one, else at `Start`; for `Review::Text`: `Locate` at the range's start; and `Read` of `Rect` and the new `DesktopRect` | 1 |
| To focus | through the focus's plan: `Caret`, `Read<Announced>`; the caret becomes `Review::Text` collapsed there, none leaves it `Unset` (`_getTIAtCaret(True)`, 2743 to 2761) | 1 |
| Move focus, press 1 | `TakeFocus` | 1 |
| Move focus, press 2 | the review position's start (`Caret` first when `Unset`), `Select` with equal points there, `Caret`, `ReadText` of the line at it | 1 |
| Activate | first the review position's point: `Locate` at the review position (`Caret` first when `Unset`) for an object with a text interface, else `Read` of `Rect` and `States`; with `NativeWindow` in both; then the click on Core's shell. When the click answers that the object is not in the foreground, `Activate`; while it answers unsupported, `Related<()> { Parent }` and `Activate` of it, NVDA's `obj = obj.parent` (1880 to 1901) | 1, the click, then 1 per object tried |

Activate, as NVDA's script (1862 to 1903) runs it:

1. The review position's `activate` (`textInfos/__init__.py` 724 to 738): for an object in the foreground, NVDA clicks the point at the start of the review position and says "Activate" (1872 to 1877). The point is `pointAtStart` (611 to 625): for an object with a text interface, the first character's rectangle; for one without, the object's own top left, unless its location is irrelevant (invisible, offscreen, no rectangle or an empty one, `NVDAObjects/__init__.py` 72 to 75 and 1605 to 1614).
2. When there is no point, `pointAtStart` raises `LookupError`, which the script does not catch (1878 to 1879 catch only `NotImplementedError`): nothing is said and nothing is activated. Verbatim matches it.
3. When the object is not in the foreground (its window is not the foreground window or inside it, `window/__init__.py` 295 to 297), the default-action walk runs: each object's action name, "Activate" when reading it fails (1889 to 1892), and its action; an object with none passes to its parent; "No action" at the top (1903).

The click is a new kind of `Blocking` work on Core's shell worker (design.md, "Core's queue and its async rules"; `machinery/work.rs`), `Shell::click(window, at: Point | NoPoint)`, whose worker reads the foreground and `IsChild` when it runs, so the foreground is judged when the click is made. It answers `NotInForeground`, `NoPoint` (in the foreground with no point: nothing done) or `Clicked`, after moving the pointer, clicking and moving it back as NVDA does (731 to 737) (Claude, 2026-12-09). The replay's `Io` answers it from the world, as every `Blocking` kind does.

An object has a text interface when it has a text pattern or the edit field's behaviour (`Is::EditableText`): NVDA's test is `TextInfo != NVDAObjectTextInfo` (1529), which a UI Automation element meets by its pattern (`UIA/__init__.py` 1802 to 1814). This narrows [the pending entry](../parity/review.md) "Report current object pressed again" to MSAA windows NVDA reads through its display model, which Verbatim does not build; the build rewrites that entry.

### Executor changes

All in `crates/verbatim-reader-rules-rewrite/src/node.rs` and the `Platform` trait (`platform.rs` 255 to 380), each with its real-API matrix row before it is trusted.

| Change | NVDA | New platform calls | Calls into the application |
|---|---|---|---|
| MSAA next and previous by `accNavigate`, an integer answer read as a child of the same object (or of the parent at child 0) with NVDA's child-id checks, an object answer as a new object, its API corrected | `IAccessible/__init__.py` 1263 to 1309; `IAccessibleHandler/__init__.py` 493 to 515 | `object_navigate(object, direction)` | one, and `accParent` for an integer answer at child 0 |
| MSAA first and last child by `accNavigate`, falling back at child 0 to `AccessibleChildren` of one child (the last by `accChildCount`), kept only inside the object's window or under the desktop | 1311 to 1370 | `object_children_at(object, start, count)`, `is_child(parent, child)` (no call into the application) | one, two or three |
| An MSAA window root's next and previous by `GetWindow`, skipping windows that are hidden, ghosts of hung ones or hung, reached as each window's `OBJID_WINDOW` object | `IAccessible/__init__.py` 2330 to 2334; `window/__init__.py` 29 to 45, 255 to 267; `IAccessible/__init__.py` 564 to 567 | `next_window(window, previous)`, `ghost(window)` | none until the window's object is made (`AccessibleObjectFromWindow`, one) |
| An MSAA window root's parent by `GA_PARENT`, reached in its API with the relation "parent" | 2325 to 2328; `window/__init__.py` 287 to 293 | none (exists: `ancestor`) | one |
| UI Automation siblings and children whose element is another window's root: the API of that window, as for a parent | `UIA/__init__.py` 2130 to 2134; `window/__init__.py` 319 to 330 | none | the probe when no class or verdict decides |
| The parent of an element whose walk fails, and of an MSAA object whose `accParent` gives none or fails: its window's parent, in that window's API | `UIA/__init__.py` 2144 to 2145; `IAccessible/__init__.py` 1256 to 1258 | none | one |
| The desktop reached as a parent (its object, presented "Desktop" by the `Desktop` behaviour, window class `#32769`), where today a parent step ends at it (`node.rs` 557 to 559) | `window/__init__.py` 126 to 127 and 409 to 413 | none | one |
| `Related` takes Core's standing verdicts, sent as `Ancestors`' are (`crates/verbatim-model/src/peer/step.rs` 375 to 379, `with_verdicts` in `peer/plan.rs` 284), where today it probes with none (`execute.rs` 538 to 539); its probes are still not kept, as above | NVDA's API choice reads its half-second verdicts (`docs/parity/backends.md`, "The UIA provider probe") | none | fewer probes |
| `SystemMenu`: whether a window object's window has `WS_SYSMENU`, absent for any other object | `IAccessible/__init__.py` 2312 to 2315 | `WindowFacts` gains `system_menu` (`GetWindowLong`) | none |
| `DesktopRect`: the desktop window's rectangle | `NVDAObjects/__init__.py` 656 | none | none |
| `Activate`: exactly its subject, answering the action's name or, when reading the name failed, no name (a failed name read never fails the step, 1889 to 1892); refused as unsupported when the object has no action, and for MSAA also when `accDoDefaultAction` fails or answers non-zero, as NVDA turns both into `NotImplementedError` (`IAccessible/__init__.py` 1018 to 1030); a UI Automation pattern call that fails stays a failure, nothing said | UIA 2382 to 2402 (Invoke, Toggle, SelectionItem); `IAccessible/__init__.py` 986 to 1030 (`accDefaultAction`, `accDoDefaultAction`) | `invoke`, `toggle`, `select_item`, `default_action`, `do_default_action` | two: the name, then the action |
| `Locate`: the top left of the first character at the point (`pointAtStart`); refused for an object with no text interface, whose `NVDAObjectTextInfo` has no location text (`NVDAObjects/__init__.py` 59) | `textInfos/__init__.py` 611 to 625 | the text adapter's bounding rectangles | one |

The Skype and iTunes parent fix (`IAccessible/__init__.py` 1245 to 1255) stays the `TODO(port)` it is (`node.rs` 493 to 494).

## Settings

| Key | NVDA | Default | Where |
|---|---|---|---|
| `SimpleReviewMode` | `reviewCursor.simpleReviewMode` (`config/configSpec.py` 296) | off (Dickson, 2026-12-09) | Core's `settings!` and the settings file's `simple_review_mode` |
| `FollowFocus` | `reviewCursor.followFocus` (297) | on | Core's `settings!` and the settings file's `follow_focus` |
| `ReportLandmarks` | `documentFormatting.reportLandmarks` (283) | on | Core's `settings!` only; its file field is `docs/roadmap/configurability.md` line 176 |
| `ReportTables` | `documentFormatting.reportTables` (267) | on | likewise, line 162 |
| `ReportTableCellCoords` | `documentFormatting.reportTableCellCoords` (271) | on | likewise, line 165 |

A key with no file field takes its default, as `MultiPressTimeout` does (`machinery/settings.rs` 101 to 104 and 128 to 129). The file's two fields follow `follow_caret` (`crates/verbatim-model/src/settings.rs` 117 to 120). The toggles write through `Settings::set_setting` (566), as NVDA writes `config.conf`.

## Facts

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| Where the navigator is | `core.navigation` | `Core::commit` (follow, leave), the peers job (`ended`), the navigator commands (`moved`, `back_to_focus`, `to_desktop`, `found_again`); later rows as listed above |
| Which run keeps a navigator object | the run serving its window, by construction: no executor keeps another process's object | the executor's `Across` | Core, to address each question | the navigator commands; the review row; the lock's port |
| The review position | `core.navigation`, in every variant (moved from `Reach::Watched`) | as above, and `review_to` | the location and move-focus commands; the review row |
| Whether the navigator is the committed focus, and which instance | the variant `Focus` and its `Instance`, set from the reader's `IsOneOf` at a move or at a commit with `FollowFocus` off, and by every commit | as above | the speech of a move (`say_about` or `say`); `review_to` |
| `SimpleReviewMode`, `FollowFocus` | `core.settings` | the settings file, the toggles, profiles | the moves; `Core::commit` |
| `ReportLandmarks`, `ReportTables`, `ReportTableCellCoords` | `core.settings` | the configurability row, later | the classification |
| A window's `WS_SYSMENU`, the desktop's rectangle | Windows, read by the outpost at each read | none | the classification; the location command |
| A walk's frames and candidates | the move's job, a local | the job | the job |
| The behaviours `WindowRoot`, `Desktop`, `GenericClient`, `ListviewPane`, `Titlebar` of an object | none held: chosen by `behaviours::choose` from each read's `ClassRead`, as the focus's are | none | the classification; the object's speech (the role, name and description they change) |
| Whether the object is in the foreground, at a click | Windows, read by the click's work when it runs | none | the click |

No fact is held twice: the review position leaves the focus record as it joins the navigator's (grep `review` in `focus.rs` after the build finds no field), and "the navigator is the focus" is a variant, not a copy of the focus's identity, rewritten by every commit.

## Decisions made outside Core's running job

| Decision | Made by | Facts it depends on | Seen, in order |
|---|---|---|---|
| Which object is the parent, next, previous or child, and in which API | the outpost's worker running `Related` | the application's tree; each window's class, visibility, hung state and ghost; Core's standing verdicts | yes: the tree and Windows' facts read live in one step; the verdicts sent with the step, as `Ancestors`' are |
| Whether the object reached is the committed focus | the outpost's worker running `IsOneOf` | both objects, held by the same run | yes: both in one arena, after the `Related` in the same batch; the focus cannot change while the job holds the queue |
| Whether a window has a system menu, and the desktop's rectangle | the outpost, as a property | the window's style, read from Windows | yes, at the read |
| Whether to click, and whether the object is in the foreground | Core's shell worker, running the click | the foreground window, the object's window | yes: both read when the click is made |

Core decides the presentation of each object, every move and every word.

## Mechanisms added to save calls, round trips, wake-ups or time

None. A simple move asks one candidate at a time, with no prefetching and no cache, as option A was chosen; option B returns only with a measurement.

## States

| Type | Invalid values it can hold | Why the type cannot remove them |
|---|---|---|
| `Navigator::Object { object }` | a node of a run that has ended, between the run's end and the peers job | the end is told asynchronously; meanwhile a question answers `ReaderEnded`, and the peers job then writes `Gone` |
| `Navigator::Focus { review: Text }` | a range of a run that has ended, likewise | as above; `ended` writes `Unset` |
| `Navigator::Gone { object }` | an object whose program still runs and could be found again | it is found at the next command, which is when NVDA would next use it |
| `Frame` | none: the first stage is chosen at the push, `Climbing` carries the node it climbs from, and `Child` can only move to `Sibling { then: Climb::No }` | |
| `Reached` | none | |
| The new behaviours | an object whose class facts change after the read that chose them | as the focus's behaviours: chosen per read, held by no record |
| `IsContent`, `SystemMenu` reads | none: their misses are the `NotApplicable` and `ReadFailed` variants | |
| `Next` | none | |
| `Classified` | an absent property | an absent value reads as NVDA's empty one (no name, no states), as the focus's reads do |

## Order

| Rule | What keeps it |
|---|---|
| A command reads the navigator before it asks and writes it only from its answer, with no other write between | Core's queue: the front job holds it while it asks (design.md, "Core's queue and its async rules", rule 1); `Cx::decide` at the first turn |
| `left` takes the old focus's node before the commit replaces its reach | `Core::commit` reads `focus.node()` before `focus.commit`, in one function; a unit test keeps the node live after the commit |
| Every navigator change but `left` and `review_to` starts the review position `Unset` | by construction: `followed`, `moved`, `to_desktop` and `back_to_focus` build their variant with `Unset` or the to-focus caret, and no other constructor exists |
| A click is made only when the object is in the foreground at the click | the click's work reads the foreground itself when it runs |
| `review_to` writes only for the commit held while the navigator is the focus | a run-time check, as today (`focus.rs` 808 to 818), now in the navigator's record |
| The `IsOneOf` runs only after its `Related` found a node | the plan's condition on the earlier step (`Condition`, `peer/batch.rs` 916 to 922) |
| A navigator below the lock screen is never spoken while locked | the check before speech; until the lock's port, no session is locked (`Gate::NOW`) |

## Threads

| Resource | Used on | Blocks on | Dropped on |
|---|---|---|---|
| `core.navigation` and its `IdRef<Node>` | Core's reducer thread (`Core` is `NotSend`) | nothing | Core's thread; the drop changes Core's held view |
| The COM object or element a navigator node names | the outpost worker that keeps it (`Keeper::Worker`, `peer/ids.rs` 40 to 48) | the application, in `accNavigate`, `AccessibleChildren`, the tree walker, `accDoDefaultAction` | that outpost, once `NodesHeld` leaves it out, on a thread that may block |
| `GetWindow`, `GetWindowLong`, `IsChild`, `IsHungAppWindow`, `GhostWindowFromHungWindow` | the outpost worker running the step | nothing: none sends the application a message | |
| The clipboard | Core's shell worker (`Cx::blocking`) | the clipboard's owner | the worker |
| The click (`SetCursorPos`, `SendInput`, `GetForegroundWindow`, `IsChild`) | Core's shell worker (`Cx::blocking`) | nothing: none waits on the application | the worker |

## Lifetimes

| Resource | Owner | Until |
|---|---|---|
| The navigator's node | `core.navigation` | the next navigator change, its run's end, or Core's end |
| The old focus's node kept by `left` | `core.navigation`, sharing the reference's one record with the focus line when the line keeps it (`peer/ids.rs` 233 to 236) | as the navigator's node |
| A simple walk's candidates | the move's job | the next candidate, or the job's end |
| The review position's anchors | `core.navigation` | the next navigator change, or the run's end |

## Failures

| Failure | Where | Becomes |
|---|---|---|
| A relation call fails, or answers a node that is gone (`StepFailed::Failed`, `NotThere`) | full-tree move | the edge's message ("No next" and the rest), as NVDA's `None` |
| The same, at a candidate | simple walk | no node: the walk goes on as `_findSimpleNext` does with `None` |
| `Unanswered::NotThere`, `ReaderEnded` | any move | the edge's message |
| `Unanswered::NotResponding` on a parent, the application hung | parent | NVDA's cancelled walker call fails and its parent falls back to the window's (`UIA/__init__.py` 2137 to 2145; `IAccessible/__init__.py` 1256 to 1258; `window/__init__.py` 287 to 293): Core asks once more, `Related { Parent }` of `Subject::Window { which: Handle(the node's nearest window) }`, whose `GA_PARENT` calls into no application, and the parent window's object is read in the API NVDA's `findBestAPIClass(relation="parent")` chooses, handed off when another process serves it. A parent window in the hung application then answers `NotResponding` too: "No containing object" |
| `Unanswered::NotResponding` on any other relation | any move | the edge's message, as NVDA's failed call answers `None` |
| `Unanswered::Left` | any command | nothing said: the user has left |
| `Unanswered::Malformed` | any command | a defect, logged; nothing said |
| A property not read | classification, speech | its empty value |
| `Activate` refused as unsupported, MSAA's failed action included | activate | the parent is tried |
| `Activate` failed (a UI Automation pattern call), or any other failure | activate | nothing said ([Object activation](../parity/review.md), approved 2026-11-27) |
| No point for the click while the object is in the foreground (`NoPoint`) | activate | nothing said, nothing activated, as NVDA's uncaught `LookupError` |
| The click's work fails or is not started in time | activate | nothing said |
| `IsContent` or `SystemMenu` read failed | simple walk | `IsContent`: the walk ends, nothing said, logged; `SystemMenu`: layout, as NVDA's style 0 |
| `Select` refused (no text, no caret) | move focus, press 2 | "No caret" (1723 to 1726) |
| `Locate` refused or no point | location | the object's edges |
| No `Rect`, or an empty desktop rectangle | location | "No location information" |
| `TakeFocus` failed | move focus, press 1 | nothing more: "Move focus" was said first, as NVDA's (1704 then 1712) |
| The clipboard's write fails or reads back otherwise | current object, press 3 | "Unable to copy" (`ui.py` 224 to 227) |
| The walk's open frames reach NVDA's depth | simple walk | logged, nothing said, as NVDA's `RecursionError` |
| `Across` to a window no outpost serves | any move | the navigator stays, nothing said, logged |

## Test tools

| Tool | Sequences it can produce that reality cannot | Real ones it cannot produce |
|---|---|---|
| Unit trees for the walk and classification, written in the test from NVDA's source (Dickson's ruling above) | any tree, including one whose `next` and `previous` disagree or that loops; a tree is accepted only when each test cites the NVDA lines its case comes from | a provider's quirks (an `accNavigate` that skips children, a stale sibling), timing, failures it does not write |
| Core's rig (`crates/verbatim-core-rewrite/src/tests/`), with answers the test writes | an answer no reader gives, such as `Related` answering two siblings; the rig parses each answer through the typed step, which refuses a wrong kind | a reader's end mid-walk unless written |
| The executor's fake platform (`execute/window_tests.rs`, `world.rs`) | window and object trees Windows would not build | real `accNavigate` and tree walker answers |
| The real-API matrix | none | answers of applications it does not run |

## Tests

Each expected move and each line of speech cites the NVDA lines it comes from.

Classification (`simple.rs`, pure):

- An invisible object is unavailable (912 to 913); a static text whose name, value and description are blank is layout, and one with text is content (927 to 929); one with a text pattern is judged by its document's text.
- Each of `Unknown`, `Pane`, `TitleBar`, `Whitespace`, `Border` is layout (931 to 946); a window, property page or group with a blank or whitespace name and description is layout, and with a name is content (951 to 967).
- A table without a name is layout with `ReportTables` off and content with it on; a row, column or cell is layout when either table setting is off (969 to 979).
- A UI Automation element that would be content is layout unless both content and control element (`UIA/__init__.py` 2121 to 2128).
- A window root is unavailable when invisible, layout without `WS_SYSMENU`, content with it (`IAccessible/__init__.py` 2317 to 2323).

Walk (`simple.rs`, the machine over a unit tree):

- Simple next skips a layout sibling into its first content descendant (1009 to 1012), and an unavailable sibling without entering it (1013 to 1014).
- Simple next climbs out of a layout parent to that parent's next sibling (1015 to 1018), and stops at a content parent: none (1015).
- Simple previous mirrors it by last children (989 to 990).
- Simple first child: a layout first child gives its first content descendant; an unavailable one gives its next sibling's (1026 to 1033). Simple last child likewise (1035 to 1046).
- Simple parent skips layout parents (982 to 986); none at the top.
- Next in flow: the simple first child, else the simple next, else the nearest simple ancestor's simple next, else none (4618 to 4631). Previous in flow: the simple previous, then its simple last child repeatedly, else the simple parent, else none (4656 to 4665).
- A candidate whose relation failed is no node, and the walk goes on (`UIA/__init__.py` 2162 to 2164).
- A walk whose open frames reach the depth constant ends with nothing said; a run of layout siblings nests one frame each, as NVDA's calls do (998 to 1010).

Commands (the rig). Object speech is empty until the announcement port builds `getPropertiesSpeech` (`features/announcement.rs` 259 to 262), and `Cx::say` and `Cx::say_about` drop empty speech (`machinery/cx.rs` 280 to 300), so no test of this build asserts object speech or the path it takes: those pass whether the speech is right or wrong. What each observes now:

- The questions each command sends: the subject, the relation and the steps of each batch, in order, which the rig records.
- The navigator's record after each command: its variant, and for `Object` which of the rig's answers its node is, by the node's id through a test-only accessor, as `FocusNode::test_node` gives the focus's (`focus.rs` 1380 to 1384; `tests/focus.rs` 161).
- Every fixed message, which is never empty: the edge messages, "Move to focus", "Move focus", "Activate", "No action", "No caret", the toggles, the location phrases and the copy's confirmation.
- The shell work each command asks: the click with its point, the clipboard's text.

The tests:

- Each move's questions, its navigator afterwards, and its edge message, with `SimpleReviewMode` on and off.
- With `FollowFocus` on, a commit puts the navigator on the focus with its review unset (`api.py` 189 to 190, 332 to 334); with it off, a navigator on the focus stays on the old focus's object with its review position, and the old node stays held (189).
- A move whose `IsOneOf` matched leaves the navigator `Focus`, and one whose `IsOneOf` did not, `Object` (`eventHandler.py` 196 to 211). Whether its speech is then focus speech the next commit drops (`speech/speech.py` 826 to 830) is tested by the announcement port's build, once object speech is not empty.
- A caret move writes the review position only while the navigator is the focus (`review.py` 172 to 173).
- To focus says "Move to focus" and puts the review position at the caret (1669 to 1683); the focus's speech after it is the announcement port's test.
- Current object, presses two and three (1529 to 1557), with an object with and without a text interface: the spelled text and the clipboard's text; press one's speech is the announcement port's test.
- Move focus, press 1 "Move focus" and one `TakeFocus`; press 2 the line, or "No caret" (1704 to 1730).
- Activate: in the foreground with a point, one click at the point and "Activate"; in the foreground with no point, nothing; outside it, the action's name, or "Activate" when the name read failed, the parents tried after an unsupported answer (an MSAA failed action included), and "No action" at the top (1872 to 1903; `IAccessible/__init__.py` 1018 to 1030).
- Location's three answers (1566 to 1572, `textInfos/__init__.py` 458 to 465, `NVDAObjects/__init__.py` 650 to 672).
- At start the navigator is the desktop: parent says "No containing object", first child asks the listener and reads the top window through its program's outpost (`core.py` 612; `window/__init__.py` 271 to 276); to focus before any focus speaks the desktop.
- A run's end makes an `Object` `Gone`; the next command names it to the window's new run and goes on, or, when it is not found, a parent asks the window's parent and the other moves say their edges.
- A move whose `Related` answers `Across` reads the object through the window's reader, and the navigator is kept there; with no outpost serving the window, nothing is said and the navigator stays.
- A parent answered `NotResponding` asks the window's parent once.
- With `FollowFocus` off, a commit whose `IsOneOf` finds the navigator's object makes it `Focus { instance: Reached }` with its review position kept, and a caret move then writes it (`review.py` 174 to 176).
- Current object on `Focus { instance: Reached }` writes no `Reported`; on `TheFocus` it does.
- Each of the new behaviours is chosen from its `ClassRead` as the table gives, and classifies as it says.
- The toggles' messages (1496, 1500, 3411, 3415).

Executor (fake platform, then the matrix): each row of "Executor changes", one case each, with each check first shown failing against a case broken on purpose.

## What the old navigator took in and gave out

From `crates/verbatim-core/src/navigator.rs`, its state (`state.rs` 116 to 210), and every other place that reads or writes `navigator` (`grep -rn navigator crates/verbatim-core/src`).

| Old input or output | Where | Maps to |
|---|---|---|
| Presses `ReviewCommand::Parent`, `NextSibling`, `PreviousSibling`, `FirstChild` | `keys/entry.rs` 207; `crates/verbatim-model/src/event.rs` 736 to 753 | the move commands |
| `ReviewCommand::Activate`, `ReportObject` with its repeat, `ToFocus` | `keys/entry.rs` 208 to 210 | activate; current object with `Core::press_count`; to focus |
| Gestures `kb:verbatim+numpad5`, `8`, `6`, `4`, `2`, `numpadminus`, `numpadenter` | `crates/verbatim-input/src/scripts.rs` 184 to 196 | NVDA's gestures on the commands, laptop ones added |
| `state.navigator: Option<Navigator { at: NavigatorAt, text: ReviewText }>` | `state.rs` 116 to 170 | `core.navigation`; `ReviewText`'s flat, at and point forms are the review row's growth of `Review` (`docs/porting/state.md` 79) |
| The committed focus's snapshot and asked window | `navigator.rs` `found` | the focus's plan; a question's reader and window come from its thing (`machinery/thing.rs`) |
| `details::node_set(ANNOUNCED_SET)` | `navigator.rs` | `Announced`, the announcement's set |
| Every commit sets `Navigator::on_focus()` | `reduce.rs` 419 | `followed`, under `FollowFocus` |
| A silent re-take keeps the navigator and drops a review range in the old node | `reduce.rs` 274 to 300 | no re-take: a repeated focus is dropped before any commit (`focus.rs` `repeats`, 1119), and a re-attached focus's review starts unset (`ended`); the build rewrites [the pending entry](../parity/review.md) "Review after a silent re-take" |
| A controlled selection moves the navigator | `reduce.rs` 1285, `changes.rs` 509 | `moved`, called by `docs/roadmap/product.md` line 530's work |
| An outpost's end drops the navigator | `entries.rs` 888 to 895 | `ended`, giving `Gone`; re-seeding from the focus is `docs/roadmap/product.md` line 654's item |
| Review's commands read the navigator and its text | `review_text.rs` 319 to 381 | the review row reads `core.navigation` |
| The navigator's announcement text: selection, else the caret's line | `editing.rs` 704 to 805 | `TextSummary` in `Announced` |
| `read_values`, a live read used by selection, changes and the focus report | `selection.rs` 232, 257, 305; `changes.rs` 466, 753; `report_focus.rs` 103 | not the navigator's: a typed `Read` |
| `Message::NoNavigatorObject`, `MoveToFocus`, the edges, `Activate`, `Invoke`, `NoAction` | `reduce.rs` 1155 to 1220, 1624 to 1639, 183 to 203 | the same messages; `Invoke` comes from UI Automation's action name (`UIA/__init__.py` 2386) |
| `Effect::CopyToClipboard`, with no confirmation | `navigator.rs` `report_object` | the clipboard's write, read back and confirmed as NVDA's |
| What was spoken of the focus (`focus_read_spoken`) | `navigator.rs` `report_object`, `to_focus` | the focus's `Reported`, through the announcement's `speak` |
| The desktop window's kept name | `navigator.rs` `report_object` | the `Desktop` behaviour |
| The navigator's call counts | `crates/mockapp/tests/call_counts.rs` 1045, 1063, 2341 | the matrix rows of "Executor changes" |
| End-to-end scenarios that navigate | `crates/verbatim-e2e/src/scenarios/object_navigation_over_uia.rs`, `review_dead_object.rs`, `system_information_tree.rs`, `crash_recovery.rs` | moved to the announcement port's build: they assert object speech, which is silent until then; they then run on the new Core with the old gestures' keys, and each scenario's expected speech is NVDA's |

Not carried: the old navigator's refresh of a kept snapshot at each report (`navigator.rs` `report_object`), since the new record keeps no read and every command reads live, as NVDA's properties are.

## What the first build has, against this design

From commits `6398786b4`, `9b0fccaab` and `3212bc538`:

| Built | Stays, changes or goes |
|---|---|
| `machinery/navigator.rs`: `Navigation` with `Unheld`, `Focus { review }`, `Object { node, review }`; `Review`; `review_to`'s rule; `followed`, `left`, `moved`, `back_to_focus`, `ended` | changes: `Unheld` goes for `Desktop`; `Focus` gains `instance`; `Object` holds `Held` (node, window, identity); `Gone` and `found_again` are added; `left` takes the equality the commit judged; `ended` makes `Gone`; `to_desktop` is added |
| `NavigatorObject::candidates_beside`, same-run comparison | stays, with the reason now exact ("Moving into another program") |
| `Core::commit`'s call of `followed` or `left` | changes: with `FollowFocus` off the focus job's batch adds the `IsOneOf` and passes its answer |
| The review position's move out of `focus.rs`, with no second holder | stays |
| `features/navigator/simple.rs`: `classify`, `Walk`, `Presentation`, `Content`, `Formatting`, ten unit tests | stays under option A, moves to the reader rules under option B; `MAX_VISITS` goes for the depth bound on open frames; `classify` gains the five behaviours' overrides; the loop test becomes a depth test |
| `features/navigator.rs`: the twelve commands, `unheld`, the moves, `current`, `copy`, `to_focus`, `move_focus`, `activate`, `below_lock_screen` | changes: `unheld` and every "No navigator object" or "No focus" branch go; each move handles `Across`; the hung parent's retry is added; presses 2 and 3 judge `TextInterface` in place of `has_text`; the simple walk is replaced by one `SimpleRelated` under option B |
| `Shell::click`, `ClickAt`, `Clicked`, `Act::Click`, its matrix row | stays |
| `Message` and `Phrase` additions, the i18n texts, `ReaderSettings` fields, Core's five settings | stay |
| `Why::Cut` and `GaveUp::CUT` | renamed for the depth bound (`TooDeep`); `Why::Unclassified` stays |
| `speak_object` with `Option<&FocusHandle>` | stays, called for `Instance::Reached` with `say_about` |
| The rig tests in `tests/navigator.rs` | the unheld test becomes a desktop-at-start test; the run's-end test becomes a `Gone` test; a cross-program move, a hung parent, follow-focus-off equality and an `Instance::Reached` current-object test are added |
| Parity entries "Simple review's presentation classes", "To focus with no focus", and the rewritten "Review after a silent re-take" and "Report current object pressed again" | removed or rewritten as matched; only the display model's entry stays pending |
| Roadmap ticks for the two toggles and two settings | stay |

## Size

NVDA's lines for this behaviour, without blank lines and comments: the scripts 402 (`globalCommands.py`), the simple tree 127, the navigator in `api.py` 109, UI Automation's relations and action 96, IAccessible's relations, window root and action 199, window objects 59, `accNavigate` 23, the had-focus mark 45, the location texts 25: 1,085 in all. NVDA's five presentation classes and their choosing add about 40 lines (`IAccessible/__init__.py` 752 to 777, 2288 to 2291, 2778 to 2785, 2800 to 2805), and its click 15 (`textInfos/__init__.py` 611 to 625, 724 to 738): about 1,140 in all. Verbatim's estimate: the record 150, the commands 480, the classification and walk 250, the five behaviours 80, the click's shell work 60, the executor changes 350, settings and messages 60: about 1,430, 1.25 times NVDA's, a figure to report.

## How each difference from NVDA is matched

The first build recorded these as differences; each is now matched (Dickson, 2026-12-09):

| Case | NVDA | Now |
|---|---|---|
| Before the first focus, or with `FollowFocus` off from the start | the navigator is the desktop (`core.py` 608 to 612) | `Navigator::Desktop` at start, read by the listener |
| The focus has no node, or its reader ended | the command acts on the focus object | "The focus Verbatim holds no node for" |
| An object whose reader ended | NVDA's object lives, or is dead with its program | `Gone`, found again or acted on as dead ("A reader that ended") |
| `FollowFocus` off, and the focus moves onto the navigator's object | caret moves move the review position (`review.py` 174 to 176) | the commit judges equality once and `left` makes the navigator `Focus { instance: Reached }` ("Follow focus off") |
| The five presentation classes | chosen from oleacc's ids, the raw role, the window class and the child count | the readers report them ("The presentation classes") |
| To focus with no focus | NVDA's focus is the desktop before any other (`core.py` 611): "Move to focus" and the desktop | the same, from `Desktop`; "No focus" is unreachable |
| Current object, presses 2 and 3 | name and the selection or line for any object whose `TextInfo` is not `NVDAObjectTextInfo` (1529) | the reader reports a `TextInterface` property naming NVDA's text class: a UI Automation text pattern (`UIA/__init__.py` 1799 to 1814), `IAccessibleText` (`IAccessible/__init__.py` 901 to 904), an edit control's (`window/edit.py`), or the display model's (`IAccessible/__init__.py` 2288 to 2289, 2301 to 2302, 2805; `window/__init__.py` 145 to 157, 418, 426); the display model is "Open for Dickson" |
| A silent re-take (an outpost restarted, the same focus read again) | NVDA has no outpost; its focus and navigator stay, with the review position | `reattach` commits nothing new: the navigator stays `Focus` with its instance; the review position's anchors were the ended run's, which no run holds, so it is `Unset` and starts at the caret, the nearest to NVDA's that exists |
| What current object stores after a move onto the focus | the moved-to instance's own cache (`speech/speech.py` 769 to 773) | `Instance::Reached`: no `Reported` written |
| A parent in a hung application | the window's parent (`UIA/__init__.py` 2137 to 2145) | the same ("Failures") |
| A walk across many layout objects | ends at Python's recursion limit, nothing said | the same depth ("The walk's depth") |

## Claude's decisions

Each recorded as (Claude, 2026-12-09), for Dickson to reverse:

- The review position moves from the focus's record into the navigator's.
- A move decides "the navigator is the focus" by the reader's `IsOneOf` at the move; the instance it makes is `Reached`, which speaks with `say_about` and writes no `Reported`.
- Every node is kept by the run serving its window; `Related` answers `Across` for an object of another process's window, and Core reads it through that window's reader; objects of different runs are judged unequal with no step.
- With `FollowFocus` off, equality of the navigator and the new focus is judged once at the commit by an `IsOneOf` in the focus job's batch.
- `Gone` keeps an ended run's object by its window and identity, found again by the next command.
- The walk ends at NVDA's depth, measured once by a trace.
- `Related` takes Core's standing verdicts, and its probes are not kept between candidates until a measurement; `SystemMenu`, `DesktopRect`, `MsaaRole` and `TextInterface` are added, with `NotApplicable` and `ReadFailed` misses; `Activate` acts on exactly its subject and Core walks the parents.
- The five presentation classes become behaviours chosen from oleacc's ids, the raw role, the window class and the child count.
- Activate's click is a new `Blocking` kind on Core's shell worker, `Shell::click`, which judges the foreground when it runs.
- To focus reads the caret, so that the review position is fixed there as NVDA's is.
- `ReportLandmarks`, `ReportTables` and `ReportTableCellCoords` join Core's settings with NVDA's defaults and no file field.

## Limits

- The object speech, `getPropertiesSpeech`, is the announcement port's; until it is built, the moves speak what `features/announcement.rs` `speak` speaks, which is nothing (259 to 262), and the tests of object speech and the end-to-end scenarios move to that build.
- Roles that only IAccessible2, Java and web objects report (section, paragraph, landmark, region and the rest of step 5 and 6), `roleText` and `landmark` join the classification with those backends.
- Braille and touch gestures are not built.

## Open for Dickson

1. **Where the simple walk runs.** Option A (Core walks, one crossing per candidate, built) or option B (the reader walks and classifies, one crossing per move within a program, two new steps, `SimpleRelated` and `SimpleResume`). Recommendation: B, as the coordinator put to him: it costs what NVDA's calls cost with no pipe crossing per candidate, and the walk's depth bound is NVDA's in either.
2. **Which process reads the desktop: the listener** (Dickson, 2026-12-09). Its walk skips windows NVDA's `isUsableWindow` rejects, invisible, ghosted or flagged hung (`window/__init__.py` 28 to 41, 255 to 285), with local calls only, so a hung program is never landed on from the desktop. A window reached is read through its program's outpost, as `findBestAPIClass` reads it through UI Automation or MSAA; a window flagged hung gets a plain window's facts (`InternalGetWindowText`, class, style), which call into no program (85 to 99; `winUser.py` 652). A program that stops responding before Windows flags it blocks only its own outpost's read.
3. **A new subject, `Subject::Element { window, runtime_id }`.** Needed to hand off a UI Automation element of another process's window that is not its root, and to find a `Gone` or node-less UI Automation object again in a new run. The serving reader finds it by `ElementFromHandle` on the window and a search for the runtime id in its subtree, a cost NVDA does not pay, since its object never moves. Kind: a new form in Core's protocol (ADR 0003). Recommendation: approve; without it such objects stay put (handoff) or act as dead (`Gone`), a difference in exactly those cases.
4. **The display model.** NVDA reads the text of an MSAA window root, a generic client, a list view pane and an edit window without a text API from its display model, so presses 2 and 3 of current object spell or copy a line of screen text there. Matching needs a display model, which is scope (`docs/roadmap.md`). Recommendation: report `TextInterface::DisplayModel` for those objects and, until a display model exists, read their name only, with a pending parity entry naming the display model's absence; this is the one difference left.
5. **A window no outpost can serve.** A window of a higher-integrity or protected process: NVDA reads it with UIAccess, Verbatim's outpost cannot be opened there, and the navigator stays put, nothing said. Kind: a trust boundary (UIAccess). Recommendation: keep it so until the UIAccess decision.
6. **What NVDA speaks of a dead object.** Current object on a `Gone` object whose program ended speaks what NVDA's dead instance still answers, which depends on which values its UI Automation cache held. Not a decision: a capture of NVDA on a closed program, with `tools/nvda-headless/trace.py`, before that branch is built.
