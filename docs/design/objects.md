# Object navigation

Scope: base, MSAA, UI Automation and window objects, the navigator's record (`docs/roadmap/focus.md`, "The navigator apart from the focus"), and the items of `docs/roadmap/review.md`, "NVDA's review and navigation", that act on objects: the `navigatorObject_` commands, the location commands, `review_activate`, and the settings `simpleReviewMode` and `followFocus` with their toggles. Review of an object's text is the review row's; this design gives it the record it reads.

Every NVDA line cited is of the pinned source (`nvda/source/`, commit 732d1ce2f), and every claim about the rewrite was checked with a grep on 2026-12-09.

## Inventory first: the steps that exist

`Related { .. }` below is `PathFrom::Raw` of that one relation (`docs/design/typed-protocol.md`, section 1), whose answer is a node or the relation that gave none, and whose verdicts the batch carries. The rewrite's step list is `crates/deterministic/verbatim-protocol/src/peer/batch.rs` (the `steps!` macro), not `src/batch.rs`, which is the old protocol's list (21 kinds, with `FocusRead` and `Follow`). The peer list has 21 kinds: Read, Test, Related, Ancestors, Descendants, IsOneOf, Activate, TakeFocus, Caret, ReadText, ReadRange, CompareSelection, Select, Locate, MoveBySentence, Visible, Move, FindText, ReadColours, ComparePoints. `TakeFocus` was approved on 2026-12-05.

Executors: `crates/deterministic/verbatim-reading/src/execute.rs` (one arm per step) and `node/relations.rs`, with `node/windows.rs` (the relations); only text steps run in remote programs, by the table in `crates/deterministic/verbatim-reading/src/execute/steps.rs`, whose `PERF(port)` says that the walk kinds run by calls until they gain rows. `Activate` and `Locate` are answered as unsupported, the first in `execute.rs` and the second by `has` in `execute/steps.rs`, each with its `TODO(port)`.

Old code: legacy:old/verbatim-core/src/navigator.rs did parent, first child, next and previous as one `Related` each, reading the announced set, and activate as one `Activate`; review of the navigator's text was `ReadRange` then `ReadText` at the caret. The old `verbatim-uia-rops/src/batch/` had `walk.rs` (a `Descendants` program, about 50 + 20 + the read's properties instructions per child, at most 60 children a run) and `object.rs` (`Read`, `Test`, `IsOneOf`, `Activate`, `Follow` by calls only; its `activate` refused an element with no action so that the dispatcher walked up the parents, 499 to 504). The old code had no simple review.

| Behaviour | NVDA (pinned source) | Existing step | Gap |
|---|---|---|---|
| Parent, raw | `NVDAObjects/UIA/__init__.py` 2136; `IAccessible/__init__.py` 1229, 2325; `window/__init__.py` 287 | `Related { Parent }`, with NVDA's API correction (`Finder::above`) | none |
| Next, previous, first, last child, raw | UIA 2156 to 2210 (raw tree walker, `correctAPIForRelation`); IAccessible 1263 to 1370 (`accNavigate`, `AccessibleChildren` only as first or last child's fallback, descendant-window check); window 255 to 285 (`GetWindow`, `isUsableWindow`) | `Related { FirstChild, LastChild, NextSibling, PreviousSibling }` | none |
| Simple parent | `NVDAObjects/__init__.py` 982 | `Related { Parent }` repeated, Core judging each | see "The simple tree" |
| Simple next, previous, first, last child | `_findSimpleNext`, 988 to 1018; `presentationType` 910 to 980, UIA 2121 (content and control element), IAccessible `WindowRoot` 2306 to 2323 (`WS_SYSMENU`) | `Related` repeated, Core judging each node | see "The simple tree" |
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

Classification needs: states (invisible), role, name and description blank or whitespace, the UI Automation content-and-control flag (`IsContent`), a static text's whole text, a window root's `WS_SYSMENU`, and the settings `reportLandmarks`, `reportTables`, `reportTableCellCoords`. `roleText` and `landmark` are NVDA's base `None` (`NVDAObjects/__init__.py` 503 to 511 and 1224 to 1228) for MSAA and UI Automation; only the web classes override them (`UIA/web.py` 410 and 420, `IAccessible/ia2Web.py` 194 and 226, `IAccessible/MSHTML.py` 756 and 1128), whose steps are a later decision. All of it is readable today; the blank test and the settings are Core's.

Option A, Core judges every object: Core ports `_findSimpleNext`; each tree move is one `Related` reading the classification set, and Core judges its answer before it chooses the next question. Cost: one pipe crossing for each question, those that find nothing included; the calls into the application are NVDA's own (one walker call and one cached read per candidate).

Option B, the reader judges: Core sends a walk with two matchers, one for an unavailable object and one for content, and the reader answers only the object it stops at. One crossing a move. It needs a matcher form for blank strings, in the extension grammar, a public contract.

**Option A: Core judges every object in object navigation and simple review (Dickson, 2026-12-27).** Extension rules correct the control that is judged, and only Core sees the correction ([the rules](extension-rules.md), "Raw or corrected"). A reader judging raw facts would skip or stop at the wrong objects wherever a rule corrects a control: a pane that a rule calls an edit field is content, and the reader would pass it without telling Core. So option B is rejected, and the walks a reader runs return facts for Core to judge.

If a measurement at the build misses the budget, 10 ms from event to speech queued, what to try is fetching several candidates in one request, each still judged by Core in order, so that a wrong guess about what to fetch costs calls and never changes what is said. A batch holds up to 16 steps, and one can start from an earlier one's result. A walk of raw siblings (`Siblings::Raw`), for long runs of hidden ones, is a kind already approved ([the typed protocol](typed-protocol.md)) and not built. The build measures a plain dialog, a list below five unnamed panes and a long run of hidden siblings.

## Decisions

- Both trees are ported: the full tree and simple review, chosen by `simpleReviewMode` with NVDA's name, simple review off by default where NVDA's is on; next and previous in flow use the simple tree in either setting, as NVDA's do ([the parity entry](../parity/review.md), "Navigation tree shape").
- Core judges every object (Dickson, 2026-12-27), so no batch step is added; "The simple tree" gives the options and the reason.
- `simpleReviewMode` and `followFocus` join the settings file with NVDA's names when the review row builds them.
- No new waiting request, queue hook or process placement: Core's reducer runs the navigator commands as event-queue jobs. The navigator below the lock screen rides on the pending lock-screen placement.
- This work is built from NVDA's pinned source with no captures or recordings; unit tests of Core's walk and classification, whose expected moves and speech cite NVDA's lines, stand in for recordings.

The decisions this design makes are Claude's, listed in "Claude's decisions" for Dickson to reverse.

## The navigator's record

NVDA keeps the navigator object as one global (`globalVars.navigatorObject`), written by `setNavigatorObject` (`api.py` 317 to 356), which also drops the review position (332 to 334); `setFocusObject` calls it for every focus while `followFocus` is on (189 to 190). The review position belongs to the navigator: `getReviewPosition` makes one from the navigator when none is stored (235 to 244).

Core keeps each control that the focus's ancestry or the foreground object holds as one entry of a table, with what was read and last said of it and its node ([Focus in Core](../../books/dev/src/explanation/design/focus-in-core.md), "The table of controls"). An entry goes with the last record that holds it, and its node also as its reader's run ends.

The rewrite keeps the review position in the committed focus's record today (`Reach` and `Review` in `machinery/focus/record.rs` and `NodeFound` in `machinery/focus/finding.rs`), beside its watch and apart from its node, which the table has, since without object navigation the navigator is the committed focus (`docs/porting/state.md`, "Core: the focus"). This design moves it: the navigator gets its own record, `core.navigator`, in a new `machinery/navigator.rs`, and the review position lives in it, in each variant where one is valid.

```rust
/// NVDA's navigator object (`api.py` 294 to 356), with the review position
/// in it, NVDA's `reviewPosition` (235 to 244).
pub enum Navigator {
    /// None held: before a commit sets it, or after its node's reader ended.
    Unheld,
    /// The committed focus, whichever commit holds it; its review position
    /// is in the focus's node.
    Focus { review: Review },
    /// An object a command reached, which is not the committed focus.
    Object { node: NodeRef, review: Review },
}
```

`Unheld` is one variant for both of its causes, since no rule treats them differently: every command finding it says "No navigator object" (or "No focus"), and `followed` and `to_focus` leave it.

The review position's object kept apart from the navigator (`docs/roadmap/focus.md`, "The navigator apart from the focus") is NVDA's pair of globals: `setReviewPosition` clears the navigator (`api.py` 275 to 278), and `getNavigatorObject` then derives it from the review position's object, or the object at its start (296 to 308). The record holds that with one more variant, added by the review row with its first writer, flat review or document review: `Navigator::FromReview { range: Box<HeldRange> }`, in which no navigator object is held and a command that needs one asks the reader for the range's object (NVDA's `NVDAObjectAtStart`) at its turn, then writes it by `moved`. So the review position and its object are one fact, never two that must agree. This build has no writer for it, so it does not build it.

`Review` is the type that exists (`Unset | Text { range: Box<HeldRange> }`, `Review` in `focus/record.rs`), moved; `Reach::Watched` loses its `review` field, and `FocusView::review`, `Focus::review_to` and `Shared::review_to` (`FocusView::review` and `Focus::review_to` in `focus/record.rs` and `Shared::review_to` in `focus.rs`) move to the navigator's record. `Cx::review_to(&FocusNode, Review)` keeps its signature and its rule: it writes only while the navigator is `Focus` and the focus held is the commit the `FocusNode` names, as NVDA's `handleCaretMove` returns for an object that is not the navigator (`review.py` 172 to 173).

The record's transitions, each a method, each made only in a job at the front of Core's queue:

| Transition | NVDA | Who makes it |
|---|---|---|
| `followed()`: any variant becomes `Focus { review: Unset }` | `setFocusObject` with `followFocus` on (`api.py` 189 to 190), `setNavigatorObject` dropping the review (332 to 334) | `Core::commit` (`focus.rs`), when `FollowFocus` is on |
| `left(held: Option<NodeRef>)`: `Focus { review }` becomes `Object { node, review }` with the old focus's node, or `Unheld` when the old focus had none; any other variant stays, `Unheld` included, so with `FollowFocus` off from the start the navigator stays `Unheld` until to focus | `followFocus` off: the navigator stays the old focus object, its review position untouched (189) | `Core::commit`, when `FollowFocus` is off, given the old focus's node before the commit replaces it |
| `moved(node, Reached)`, with `enum Reached { TheFocus, Other }` made from the `IsOneOf`'s answer: `Focus { review: Unset }` for `TheFocus`, else `Object { node, review: Unset }` | `setNavigatorObject(obj)` (317 to 334) | the navigator commands' jobs |
| `to_focus(review)`: `Focus { review }` | `setNavigatorObject(focus)` then `setReviewPosition` at the caret (`globalCommands.py` 1669 to 1676) | to focus |
| `ended(run)`: `Object` of the run becomes `Unheld`; `Focus` with a range of the run becomes `Focus { review: Unset }` | none: NVDA keeps a dead object, whose calls fail | the peers job (`machinery/reducer/peers.rs`), beside `focus.ended` |
| `review_to(of, review)` | `handleCaretMove`'s `setReviewPosition` (`review.py` 159 to 190), and review's commands later | the caret job (`editable_text.rs` 166); the review row |

Later writers, each NVDA's call of `setNavigatorObject`, use `moved` or `to_focus` and are their own rows' work: say-all's object reading (`speech/sayAll.py` 193), the selection in a list the focus controls (`NVDAObjects/__init__.py` 1329; `docs/roadmap/focus.md`, "Selection in a list the focus controls"), the lock's save and restore (`docs/porting/state.md`, `Lock`), the status bar (`globalCommands.py` 2997), the mouse (`globalCommands.py` 1440) and the application modules.

Why one record with several writers: every write is a transition of this one record in Core's front job, as NVDA's single global has some twenty callers of `setNavigatorObject`; no writer copies the record or judges another's copy.

The had-focus mark (`eventHandler.py` 196 to 211, 234 to 235) needs no record. NVDA appends a `FocusLossCancellableSpeechCommand` to object speech with reason `FOCUS` (`speech/speech.py` 826 to 830), which a later focus drops only for an object that had focus when it was spoken (`previouslyHadFocus`) and is neither the focus nor its ancestor (208 to 218); navigation makes a new object each move, whose mark is set only when it equals the focus at that moment (196 to 211). So a move speaks the object reached as focus speech when the reader found it equal to the focus, which the next commit judges (`Core::expired`, `focus.rs`), and as plain speech otherwise, which no commit drops. The roadmap item's mark (`docs/roadmap/focus.md`, "The navigator apart from the focus") is therefore built by this rule, with no field.

The path: `On` has no navigator variant (`machinery/commands_and_events/event_data.rs`), and a global command is given no `FocusHandle` (only a focus-scoped one is, `OnFocus::focus`, `machinery/commands_and_events/commands.rs`). The build adds:

- `On::Navigator(NavigatorObject)`, an object a navigator command reached, which `On::ancestry_entry` maps to no ancestry entry, so the announcement writes no `Reported` for it;
- `Cx::focus_now(&FocusNode) -> Option<FocusHandle>`, made by `FocusView::handle` (`focus/record.rs`) at the job's turn and only while the commit the `FocusNode` names is held, so a command cannot name another commit;
- `announcement::speak_object(cx, &On, &Presented, Reason)`, which utters as `speak` does (`announcement.rs` 273 to 278) and caches nothing.

A move that reached the focus speaks through `On::Focus(cx.focus_now(..))` and `speak_object`, so `utter` chooses `say_about`; any other move speaks through `On::Navigator` and plain `say`. NVDA's `_speakObjectPropertiesCache` is per object instance (`speech/speech.py` 770 to 773), and a move makes a new instance whose cache starts empty, so `speak_object` caching nothing gives NVDA's speech. To focus speaks NVDA's focus instance itself (1683), so it uses `speak`, which writes the focus's `Reported`. The current object on a navigator that is `Focus` uses `speak` too; where that `Focus` came from a move onto the focus, NVDA writes the moved-to instance's cache and Verbatim the focus's, a difference listed below.

## Commands

Each is a global command (`Scope::Global`) in a new `features/navigator.rs`, with NVDA's gestures, the layout ones included, as `GestureId::as_str` spells them, and `Flags::safe_on_lock_screen` for the scripts in NVDA's safe list (`utils/security.py` 110 to 123: current, location, to focus, move focus, parent, next, previous, first child, next and previous in flow, activate). Each reads the navigator with `Cx::decide` at its first turn (books/dev/src/reference/adr/0007-the-rewrite.md, "How a feature's control flow is written"), asks, then writes the navigator once from its answer. A command finding `Unheld`, or `Focus` while the committed focus has no node (`Reach::Unfound`, or a detached one), says "No navigator object" (1520, 1743, 1774, 1803, 1833), except move focus, which says "No focus" (1700).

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
| Any move, no navigator | "No navigator object" | `globalCommands.py` 1743, 1774, 1803, 1833 |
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
| To focus | "Move to focus", then the focus's object speech, reason `FOCUS` | 1682 to 1683 |
| To focus while locked below the lock screen | "Action unavailable while Windows is locked" | 1677 to 1679 |
| Move focus, press 1 | "Move focus", then the focus moves and its focus event speaks as any other | 1704, 1712 |
| Move focus, press 2 | the line at the new caret, reason `CARET`; with no caret, "No caret" | 1730 / 1726 |
| Move focus, no navigator | "No focus" | 1700 |
| Activate on an object in the foreground with a point | the click, then "Activate" | `textInfos/__init__.py` 724 to 738; `globalCommands.py` 1872 to 1877 |
| Activate on an object in the foreground with no point | nothing, and nothing activated | `textInfos/__init__.py` 622 to 624; 1878 to 1879 catch only `NotImplementedError` |
| Activate's default action done | the action's name, else "Activate" when the name could not be read | 1886 to 1897 |
| Activate, nothing on the navigator or its parents | "No action" | 1903 |
| Toggle simple review | "Simple review mode on" / "Simple review mode off" | 1500 / 1496 |
| Toggle focus moves navigator | "focus moves navigator object on" / "... off" | 3415 / 3411 |
| A move whose relation call fails | as an edge: "No next" and the rest | NVDA's relations answer `None` on a failure (`UIA/__init__.py` 2162 to 2164; `IAccessibleHandler/__init__.py` 494 to 499) |

New messages: `MoveFocus`, `NoLocationInformation`, `WindowsLocked`, `SimpleReviewModeOn` and `Off`, `FocusMovesNavigatorOn` and `Off`; new phrases with values: the object's edges, the point, and the copy's confirmation. "No next", "No previous", "No containing object", "No objects inside", "No navigator object", "No focus", "Move to focus", "Activate", "No action", "No caret" and "Unable to copy" exist (`crates/deterministic/verbatim-model/src/speech.rs` 300 to 357).

### Lock screen

NVDA refuses a navigator, review position or move target below the lock screen while Windows is locked (`utils/security.py` 155 to 199, `api.py` 330). Core has no lock state yet: `Gate::NOW` holds `Session::Unlocked` (`Gate::NOW` in `machinery/commands_and_events/commands.rs`). The commands are marked safe on the lock screen as NVDA's are, and each job calls one check before it speaks or writes the navigator, a match on the gate's session: `Session::Unlocked` answers "not below"; `Session::Locked` is the lock's port's arm, which `Gate::NOW` never reaches until that port makes the session a fact, so the build writes it as `unreachable` with the lock's port named in its `TODO(port)`. The lock's port gives it its rule (`_isObjectBelowLockScreen`, `utils/security.py` 211 to 298), which judges the object's window by z-order; that placement is the pending decision the decisions above name.

## The tree moves and the batches they send

### The full tree

One batch per move, asked about the navigator: `Related<Announced> { subject, relation }`, and, when the navigator is an `Object` and the committed focus's node is of the same reader run, `IsOneOf { subject: Item { of: 0, index: 0 }, candidates }` conditioned on the `Related` having found a node. The focus's node is sealed (`FocusNode`'s fields are private, `focus/record/kept_facts.rs`), so the candidates come from a new sealed constructor, `FocusNode::candidates(&self) -> Candidates`, giving `Candidates::Equal(node, [])` (`peer/batch.rs` 595) without lending the node itself. A navigator on the focus is asked through the focus's plan (`FocusNode::plan`, `focus/record/kept_facts.rs`), so the focus's subject stays sealed; it needs no comparison, since nothing one step from the focus is the focus. The answer's node becomes the navigator by `moved(node, Reached::TheFocus)` when the `IsOneOf` matched, else `Reached::Other`.

`Announced` is the announcement's set (`ControlRead`, `features/reads.rs`, with what the announcement port adds: position and keyboard shortcut), so a navigator object and a focus are presented from one read set. NVDA's text content (`speech/speech.py` 904 to 922) is read after by the text steps on the held node, as the focus's is (`Cx::focus_text`).

Cost: one crossing; NVDA's calls (one relation call, the reads of the set) and one comparison (`node.rs` `same`, 732 to 738: UI Automation's `CompareElements`, or for two MSAA objects that are not one COM object up to the window, identity and three field reads, 754 to 777).

### The simple tree

Core ports `_findSimpleNext` as a stack machine in `features/navigator/simple.rs`. It judges each object, as extension rules correct it, by the one port of `presentationType`, `presentation` in `features/announcement/presentation.rs`, which is built for the focus's ancestors; the three settings, a static text's whole text and the behaviours' presentations below are left to add to it. Each candidate is read by one batch, `Related<Classified> { subject, relation }`, and Core classifies the answer before choosing the next question.

`Classified` is the property set the classification reads: `Role`, `States`, `Name`, `Value`, `Description`, `HasTextPattern`, `RawWindow`, `ClientChildCount` and the identity's properties (so that the presentation classes below are chosen as the focus's behaviours are, by `behaviours::choose` from a `ClassRead`, `control_behaviours/behaviours.rs`), `IsContent` and `SystemMenu`. `ClientChildCount` is read only of a client object whose MSAA role is client, one `accChildCount` call for each, as NVDA asks it.

The backends' presentation classes, which NVDA chooses before `presentationType` is asked and which override it, become behaviours. `Desktop` and `GenericClient` are built, but for their presentation; `WindowRoot`, `ListviewPane` and `Titlebar` are to be added to `Is` and to `choose` (`control_behaviours/behaviours.rs`):

| Behaviour | NVDA | Chosen when | Presentation |
|---|---|---|---|
| `WindowRoot` | `IAccessible/__init__.py` 752 to 754, 2306 to 2323 | MSAA object at `OBJID_WINDOW`, child 0, MSAA role window | unavailable when invisible; layout when its window has no `WS_SYSMENU`; else content |
| `Desktop` | `window/__init__.py` 126 to 127, 409 to 413 | window class `#32769` | the name "Desktop"; the presentation of its MSAA object |
| `GenericClient` | `IAccessible/__init__.py` 760 to 777, 2288 to 2291 (`ContentGenericClient`) | MSAA client object (`is_client`, `behaviours.rs` 287) whose MSAA role is client, with no children and no other class chosen; an IAccessible2 object never, which joins with that backend | content; its role becomes `Unknown`. Built as `Is::GenericClient`, with its count read for the focus (Claude, 2026-12-11; `books/dev/src/explanation/design/focus-in-core.md`, "Verbatim's own program") |
| `ListviewPane` | `IAccessible/__init__.py` 2800 to 2805, map 2913 | window class `listview`, MSAA role client | content; its role becomes `List` |
| `Titlebar` | `IAccessible/__init__.py` 756 to 757, 2778 to 2785 | MSAA object at `OBJID_TITLEBAR`, child 0 | layout; its description becomes empty |

`LiveText` (`behaviors.py` 372 to 383) is content; Verbatim has no such behaviour until the terminal and live text port (`docs/roadmap/terminals.md`, class `LiveText`), which adds its rule to the classification's overrides.

The classification, NVDA's `presentationType` (`NVDAObjects/__init__.py` 910 to 980), in order:

1. `INVISIBLE` in the states: unavailable (912 to 913).
2. The role a landmark or a region, or a landmark, with `reportLandmarks` off: layout (915 to 919). No base backend reports a landmark; the step is ported for the web backends.
3. A `roleText`: content (921 to 924). None for the base backends.
4. A static text: content when its text is not blank, else layout (927 to 929). Its text is `basicText`, the name, value and description joined (`NVDAObjects/__init__.py` 54 to 69 and 1450 to 1463), unless it has a text pattern (`UIA/__init__.py` 1802 to 1814), when it is the whole document's text.
5. The roles unknown, pane, text frame, root pane, layered pane, scroll pane, split pane, section, paragraph, title bar, label, whitespace and border: layout (931 to 946). MSAA and UI Automation report `Unknown`, `Pane`, `TitleBar`, `Whitespace` and `Border` of these; the rest come only from other backends.
6. A name and a description that are both blank, whitespace counting as blank (951 to 954), and the role window, panel, property page, text frame, grouping, option pane, internal frame, form, table body or region: layout (955 to 967); a table with `reportTables` off: layout (969 to 970); a row, column or cell with `reportTables` or `reportTableCellCoords` off: layout (971 to 979).
7. Otherwise content (980).

Then the overrides: a behaviour in the table above gives its presentation in place of the steps; a UI Automation element that is content must also be a content and a control element, else it is layout (`UIA/__init__.py` 2121 to 2128).

Two properties, both built, can have no value, and a read tells a failure apart from none:

- `IsContent`: none for an object that is not a UI Automation element, a failure when the cached read failed. NVDA's cached read raising fails the script, which says nothing, so a candidate whose read failed ends the walk with nothing said, logged.
- `SystemMenu`: read of any MSAA object's window, and used for a window root alone; none only when the window is gone. NVDA's failed `GetWindowLong` gives a style of 0 (`winUser.py` 677 to 678), so a window root without the value is layout, as in NVDA.

The machine holds a stack of frames, each one of NVDA's calls of `_findSimpleNext(useChild, useParent, goPrevious)` (988 to 1018):

```rust
/// One call of `_findSimpleNext` on `node`.
struct Frame { node: NodeRef, stage: Stage }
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
    Climbing { at: NodeRef },
}
enum Climb { Yes, No }
/// What the machine wants next.
enum Next { Ask { of: NodeRef, relation: Relation }, Found(Candidate), Edge, Cut }
```

Each answer drives one rule: a content node is found; a layout node pushes a frame starting at `Child` (1004 to 1005, 1011 to 1012); an unavailable node pushes one starting at `Sibling { then: Climb::No }` (1006 to 1007, 1013 to 1014); no node, or a frame returning none, moves the frame to its next stage, `Child` to `Sibling { then: Climb::No }`, and `Sibling { then: Climb::Yes }` to `Climbing`, while `Sibling { then: Climb::No }` pops; climbing asks the parent's parent until a parent is content or there is none (1015 to 1018). `simpleFirstChild` and `simpleLastChild` start with the child's own presentation (1026 to 1046), `simpleParent` asks parents until one is content (982 to 986), and the flow commands compose these (4616 to 4675). NVDA computes `simpleFirstChild`, `simpleNext` and `simpleParent` twice in `nextInFlow` (4619 to 4627); Core computes each once, which changes no speech.

A walk visits at most 1,000 nodes, then ends as `Cut`: logged, the navigator unchanged, nothing said (Claude, 2026-12-09). NVDA's walk is bounded only by Python's recursion limit, which stops a deep chain of layout objects but not a wide layout subtree, which NVDA walks to its end; the cut is listed under "Differences from NVDA".

A walk holds Core's queue for each of its crossings, as any job holds it while it asks; they can pass 1,000, since the limit counts objects and not the questions that find nothing; the time a long walk holds it is a figure to measure at the build, against the widest layout subtrees the matrix's applications have, and is reported, not a gate.

`Related`'s probes of a window's API (`Finder::api`) are not kept between candidates: each candidate's step probes again a window that neither its class nor Core's standing verdicts decide, at most one probe per such window per step, so a walk across k candidates in one undecided window makes up to k probes where NVDA's half-second verdict makes one. Keeping them would add a field to `Related`'s answer, as `Ancestors` answers its probes (`execute/walks.rs`); it waits for a measurement.

A static text candidate with a text pattern costs one more batch, `ReadRange { start: Start, end: End }`, for its whole text (927 to 929). The node found is then read by one more batch: `Read<Announced>` and, as in the full tree, the `IsOneOf` against the focus.

Cost of a simple move: one crossing for each question asked, those that find no object included, one more to read the object found, and one for each static text with a text pattern on the way. So a move that finds nothing ends with its last question; and in a plain dialog of classic Windows, a move from one button to the next takes 4 questions and 5 crossings, because the first question finds no sibling and between the buttons lie their two window objects, both layout. The calls into the application are NVDA's for each question (one relation call, the classification's reads), the arrival's reads and one comparison. Each answer changes the nodes Core holds in the outpost, so each batch is followed by one `NodesHeld` write and the outpost's reader wake (`legacy:books/dev/src/reference/performance.md` 606 to 607).

### The other commands' batches

| Command | Batch, asked about the navigator (through the focus's plan when it is `Focus`) | Crossings |
|---|---|---|
| Current object, press 1 | `Read<Announced>`, then for an object whose text is read its text by the text steps on its held node | 1, a second for an object whose text is read |
| Current object, presses 2 and 3 | `Read<Announced>`, then for an object whose text is read its text by the text steps on its held node | 1, a second for an object whose text is read, then the clipboard's write and read back on Core's shell (`Cx::blocking`) |
| Location | for `Review::Unset`: `Caret`, then `Locate` at the caret if it found one, else at `Start`; for `Review::Text`: `Locate` at the range's start; and `Read` of `Rect` and the new `DesktopRect` | 1 |
| To focus | through the focus's plan: `Caret`, `Read<Announced>`; the caret becomes `Review::Text` collapsed there, none leaves it `Unset` (`_getTIAtCaret(True)`, 2743 to 2761) | 1 |
| Move focus, press 1 | `TakeFocus` | 1 |
| Move focus, press 2 | the review position's start (`Caret` first when `Unset`), `Select` with equal points there, `Caret`, `ReadText` of the line at it | 1 |
| Activate | first the review position's point: `Locate` at the review position (`Caret` first when `Unset`) for an object with a text interface, else `Read` of `Rect` and `States`; with `NativeWindow` in both; then the click on Core's shell. When the click answers that the object is not in the foreground, `Activate`; while it answers unsupported, `Related<()> { Parent }` and `Activate` of it, NVDA's `obj = obj.parent` (1880 to 1901) | 1, the click, then 1 per object tried |

Activate, as NVDA's script (1862 to 1903) runs it:

1. The review position's `activate` (`textInfos/__init__.py` 724 to 738): for an object in the foreground, NVDA clicks the point at the start of the review position and says "Activate" (1872 to 1877). The point is `pointAtStart` (611 to 625): for an object with a text interface, the first character's rectangle; for one without, the object's own top left, unless its location is irrelevant (invisible, offscreen, no rectangle or an empty one, `NVDAObjects/__init__.py` 72 to 75 and 1605 to 1614).
2. When there is no point, `pointAtStart` raises `LookupError`, which the script does not catch (1878 to 1879 catch only `NotImplementedError`): nothing is said and nothing is activated. Verbatim matches it.
3. When the object is not in the foreground (its window is not the foreground window or inside it, `window/__init__.py` 295 to 297), the default-action walk runs: each object's action name, "Activate" when reading it fails (1889 to 1892), and its action; an object with none passes to its parent; "No action" at the top (1903).

The click is a new kind of local `Blocking` work, which Core's shell does on Core's thread, since no program can hold it (books/dev/src/reference/adr/0007-the-rewrite.md, "How a feature's control flow is written"; `machinery/jobs/work.rs`), `Click(ClickAt)`, whose `ClickAt` holds the window and a point or none, and which reads the foreground and `IsChild` when it runs, so the foreground is judged when the click is made. It answers `NotInForeground`, `NoPoint` (in the foreground with no point: nothing done) or `Clicked`, after moving the pointer, clicking and moving it back as NVDA does (731 to 737) (Claude, 2026-12-09). The replay's `Io` answers it from the world, as every `Blocking` kind does.

An object has a text interface when it has a text pattern or the edit field's behaviour (`Is::EditableText`): NVDA's test is `TextInfo != NVDAObjectTextInfo` (1529), which a UI Automation element meets by its pattern (`UIA/__init__.py` 1802 to 1814). The one difference left is MSAA windows NVDA reads through its display model, which waits for [the display model](../roadmap/display-model.md).

### Executor changes

The relations are built, with NVDA's API correction, its fallback to the window's parent and Core's standing verdicts: `node/relations.rs` and `node/windows.rs` in `crates/deterministic/verbatim-reading/src`, with their matrix rows (`step_path_from.rs`). So is `SystemMenu`. A relation asked of a held plain window, such as the desktop, is not ("Another program's window"). Left, each with its real-API matrix row before it is trusted:

| Change | NVDA | New platform calls | Calls into the application |
|---|---|---|---|
| `DesktopRect`: the desktop window's rectangle | `NVDAObjects/__init__.py` 656 | none | none |
| `Activate`: exactly its subject, answering the action's name or, when reading the name failed, no name (a failed name read never fails the step, 1889 to 1892); refused as unsupported when the object has no action, and for MSAA also when `accDoDefaultAction` fails or answers non-zero, as NVDA turns both into `NotImplementedError` (`IAccessible/__init__.py` 1018 to 1030); a UI Automation pattern call that fails stays a failure, nothing said | UIA 2382 to 2402 (Invoke, Toggle, SelectionItem); `IAccessible/__init__.py` 986 to 1030 (`accDefaultAction`, `accDoDefaultAction`) | `invoke`, `toggle`, `select_item`, `default_action`, `do_default_action` | two: the name, then the action |
| `Locate`: the top left of the first character at the point (`pointAtStart`); refused for an object with no text interface, whose `NVDAObjectTextInfo` has no location text (`NVDAObjects/__init__.py` 59) | `textInfos/__init__.py` 611 to 625 | the text adapter's bounding rectangles | one |

The Skype and iTunes parent fix (`IAccessible/__init__.py` 1245 to 1255) is `Finder::skipped` (`node/windows.rs`).

## Settings

| Key | NVDA | Default | Where |
|---|---|---|---|
| `SimpleReviewMode` | `reviewCursor.simpleReviewMode` (`config/configSpec.py` 296) | off | Core's `settings!` and the settings file's `simple_review_mode` |
| `FollowFocus` | `reviewCursor.followFocus` (297) | on | Core's `settings!` and the settings file's `follow_focus` |
| `ReportLandmarks` | `documentFormatting.reportLandmarks` (283) | on | Core's `settings!` only; its file field is the item of this setting in `docs/roadmap/document-formatting.md` |
| `ReportTables` | `documentFormatting.reportTables` (267) | on | likewise |
| `ReportTableCellCoords` | `documentFormatting.reportTableCellCoords` (271) | on | likewise |

A key with no file field takes its default, as `AllowSkimReadingInSayAll` does (`unfiled`, `machinery/settings_apps_and_rules/settings.rs`). The file's two fields are rows after `follow_caret` in `reader_settings!` (`crates/deterministic/verbatim-settings/src/lib.rs`). The toggles write through `Settings::set_setting` (566), as NVDA writes `config.conf`.

## Facts

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| Where the navigator is | `core.navigator` | `Core::commit` (follow, leave), the peers job (`ended`), the navigator commands (`moved`, `to_focus`); later rows as listed above | the navigator commands; the review row; the lock's port |
| The review position | `core.navigator`, in `Focus` and `Object` (moved from `Reach::Watched`) | as above, and `review_to` | the location and move-focus commands; the review row |
| Whether the navigator is the committed focus | the variant `Focus` of `core.navigator`, set from the reader's `IsOneOf` at a move, and by every commit | as above | the speech of a move (`say_about` or `say`); `review_to` |
| `SimpleReviewMode`, `FollowFocus` | `core.settings` | the settings file, the toggles, profiles | the moves; `Core::commit` |
| `ReportLandmarks`, `ReportTables`, `ReportTableCellCoords` | `core.settings` | the document formatting phase | the classification |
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
| Whether to click, and whether the object is in the foreground | Core's shell, running the click | the foreground window, the object's window | yes: both read when the click is made |

Core decides the presentation of each object, every move and every word.

## Mechanisms added to save calls, round trips, wake-ups or time

None. A simple move asks one candidate at a time, with no prefetching and no cache; "The simple tree" says what to try if a measurement misses the budget.

## States

| Type | Invalid values it can hold | Why the type cannot remove them |
|---|---|---|
| `Navigator::Object { node }` | a node of a run that has ended, between the run's end and the peers job | the end is told asynchronously; meanwhile a question answers `ReaderEnded`, which each command treats as its failure, and the peers job then writes `Unheld` |
| `Navigator::Focus { review: Text }` | a range of a run that has ended, likewise | as above; `ended` writes `Unset` |
| `Navigator::Object { node }` | a node that has become the committed focus, when `FollowFocus` is off and the focus moves onto it | equality is the reader's to judge; NVDA judges it at each caret move (`review.py` 172), which would cost a comparison at every commit; listed as a difference |
| `Frame` | none: the first stage is chosen at the push, `Climbing` carries the node it climbs from, and `Child` can only move to `Sibling { then: Climb::No }` | |
| `Reached` | none | |
| The new behaviours | an object whose class facts change after the read that chose them | as the focus's behaviours: chosen per read, held by no record |
| `IsContent`, `SystemMenu` reads | none: a read answers a value, none or its failure | |
| `Next` | none | |
| `Classified` | an absent property | an absent value reads as NVDA's empty one (no name, no states), as the focus's reads do |

## Order

| Rule | What keeps it |
|---|---|
| A command reads the navigator before it asks and writes it only from its answer, with no other write between | Core's queue: the front job holds it while it asks (books/dev/src/reference/adr/0007-the-rewrite.md, "Values that go stale across a wait"); `Cx::decide` at the first turn |
| `left` takes the old focus's node before the commit replaces its reach | `Core::commit` reads `focus.node()` before `focus.commit`, in one function; a unit test keeps the node live after the commit |
| Every navigator change but `left` and `review_to` starts the review position `Unset` | by construction: `followed`, `moved` and `to_focus` build their variant with `Unset` or the to-focus caret, and no other constructor exists |
| A click is made only when the object is in the foreground at the click | the click's work reads the foreground itself when it runs |
| `review_to` writes only for the commit held while the navigator is the focus | a run-time check, as today (`Focus::review_to` in `focus/record.rs`), now in the navigator's record |
| The `IsOneOf` runs only after its `Related` found a node | the plan's condition on the earlier step (`Condition`, `peer/batch.rs` 916 to 922) |
| A navigator below the lock screen is never spoken while locked | the check before speech; until the lock's port, no session is locked (`Gate::NOW`) |

## Threads

| Resource | Used on | Blocks on | Dropped on |
|---|---|---|---|
| `core.navigator` and its `NodeRef` | Core's reducer thread (`Core` is `NotSend`) | nothing | Core's thread; the drop changes Core's held view |
| The COM object or element a navigator node names | the outpost worker that keeps it (`Keeper::Worker`, `peer/ids.rs`) | the application, in `accNavigate`, `AccessibleChildren`, the tree walker, `accDoDefaultAction` | that outpost, once `NodesHeld` leaves it out, on a thread that may block |
| `GetWindow`, `GetWindowLong`, `IsChild`, `IsHungAppWindow`, `GhostWindowFromHungWindow` | the outpost worker running the step | nothing: none sends the application a message | |
| The clipboard | a short-lived thread of Core's shell for each call, as held `Blocking` work (`machinery/jobs/work.rs`) | the clipboard's owner | that thread |
| The click (`SetCursorPos`, `SendInput`, `GetForegroundWindow`, `IsChild`) | Core's thread, as local `Blocking` work | nothing: none waits on the application | |

## Lifetimes

| Resource | Owner | Until |
|---|---|---|
| The navigator's node | `core.navigator` | the next navigator change, its run's end, or Core's end |
| The old focus's node kept by `left` | `core.navigator`, sharing the reference's one record with the focus ancestry when the ancestry keeps it (`Object` in `peer/reference.rs`) | as the navigator's node |
| A simple walk's candidates | the move's job | the next candidate, or the job's end |
| The review position's anchors | `core.navigator` | the next navigator change, or the run's end |

## Failures

| Failure | Where | Becomes |
|---|---|---|
| A relation call fails, or answers a node that is gone (`StepFailed::Failed`, `NotThere`) | full-tree move | the edge's message ("No next" and the rest), as NVDA's `None` |
| The same, at a candidate | simple walk | no node: the walk goes on as `_findSimpleNext` does with `None` |
| `Unanswered::NotThere`, `NotResponding`, `ReaderEnded` | any move | the edge's message. For a parent in a hung application NVDA's cancelled call fails and its parent falls back to the window's parent (`UIA/__init__.py` 2137 to 2145), which Verbatim's abandoned worker cannot answer; listed under "Differences from NVDA" |
| `Unanswered::Left` | any command | nothing said: the user has left |
| `Unanswered::Malformed` | any command | a defect, logged; nothing said |
| A property not read | classification, speech | its empty value |
| `Activate` refused as unsupported, MSAA's failed action included | activate | the parent is tried |
| `Activate` failed (a UI Automation pattern call), or any other failure | activate | nothing said ([Object activation](../parity/review.md), approved 2026-11-27) |
| No point for the click while the object is in the foreground (`NoPoint`) | activate | nothing said, nothing activated, as NVDA's uncaught `LookupError` |
| The click's work fails | activate | nothing said |
| `IsContent` or `SystemMenu` read failed | simple walk | `IsContent`: the walk ends, nothing said, logged; `SystemMenu`: layout, as NVDA's style 0 |
| `Select` refused (no text, no caret) | move focus, press 2 | "No caret" (1723 to 1726) |
| `Locate` refused or no point | location | the object's edges |
| No `Rect`, or an empty desktop rectangle | location | "No location information" |
| `TakeFocus` failed | move focus, press 1 | nothing more: "Move focus" was said first, as NVDA's (1704 then 1712) |
| The clipboard's write fails or reads back otherwise | current object, press 3 | "Unable to copy" (`ui.py` 224 to 227) |
| The walk reaches 1,000 nodes | simple walk | `Cut`: logged, nothing said |

## Test tools

| Tool | Sequences it can produce that reality cannot | Real ones it cannot produce |
|---|---|---|
| Unit trees for the walk and classification, written in the test from NVDA's source (Dickson's ruling above) | any tree, including one whose `next` and `previous` disagree or that loops; a tree is accepted only when each test cites the NVDA lines its case comes from | a provider's quirks (an `accNavigate` that skips children, a stale sibling), timing, failures it does not write |
| Core's rig (`crates/deterministic/verbatim-core/src/tests/`), with answers the test writes | an answer no reader gives, such as `Related` answering two siblings; the rig parses each answer through the typed step, which refuses a wrong kind | a reader's end mid-walk unless written |
| The executor's scripted platform (`scripted.rs`, with its tests in `execute/calls_tests.rs` and `execute/steps_tests.rs`), whose every call the test scripts | window and object trees, and call sequences, that Windows would not build or make | real `accNavigate` and tree walker answers |
| The real-API matrix | none | answers of applications it does not run |

## Tests

Each expected move and each line of speech cites the NVDA lines it comes from.

Classification (`presentation.rs`, pure):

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
- A tree that loops is cut at 1,000 nodes, and nothing is said.

Commands (the rig). Object speech is empty until the announcement port builds `getPropertiesSpeech` (`features/announcement.rs` 259 to 262), and `Cx::say` and `Cx::say_about` drop empty speech (`machinery/cx.rs` 280 to 300), so no test of this build asserts object speech or the path it takes: those pass whether the speech is right or wrong. What each observes now:

- The questions each command sends: the subject, the relation and the steps of each batch, in order, which the rig records.
- The navigator's record after each command: its variant, and for `Object` which of the rig's answers its node is, by the node's id through a test-only accessor, as `FocusNode::test_node` gives the focus's (`focus/record/kept_facts.rs`; `held` in `tests/focus.rs`).
- Every fixed message, which is never empty: the edge messages, "No navigator object", "No focus", "Move to focus", "Move focus", "Activate", "No action", "No caret", the toggles, the location phrases and the copy's confirmation.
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
- A run's end makes the navigator `Unheld`, and each command then says "No navigator object" (or "No focus"); with `FollowFocus` off from the start the navigator stays `Unheld` until to focus.
- Each of the new behaviours is chosen from its `ClassRead` as the table gives, and classifies as it says.
- The toggles' messages (1496, 1500, 3411, 3415).

Executor (fake platform, then the matrix): each row of "Executor changes", one case each, with each check first shown failing against a case broken on purpose.

## What the old navigator took in and gave out

From legacy:old/verbatim-core/src/navigator.rs, its state (`state.rs` 116 to 210), and every other place that reads or writes `navigator` (`grep -rn navigator old/verbatim-core/src`).

| Old input or output | Where | Maps to |
|---|---|---|
| Presses `ReviewCommand::Parent`, `NextSibling`, `PreviousSibling`, `FirstChild` | `keys/entry.rs` 207; `crates/deterministic/verbatim-model/src/event.rs` 736 to 753 | the move commands |
| `ReviewCommand::Activate`, `ReportObject` with its repeat, `ToFocus` | `keys/entry.rs` 208 to 210 | activate; current object with `Core::press_count`; to focus |
| Gestures `kb:verbatim+numpad5`, `8`, `6`, `4`, `2`, `numpadminus`, `numpadenter` | the old product's binding tables, now gone: a command states its own gestures, of which `hook_rules` (`crates/deterministic/verbatim-core/src/machinery/commands_and_events/commands.rs`) makes the hook's table | NVDA's gestures on the commands, laptop ones added |
| `state.navigator: Option<Navigator { at: NavigatorAt, text: ReviewText }>` | `state.rs` 116 to 170 | `core.navigator`; `ReviewText`'s flat, at and point forms are the review row's growth of `Review` (`docs/porting/state.md`, "Core: the focus") |
| The committed focus's snapshot and asked window | `navigator.rs` `found` | the focus's plan; a question's reader and window come from its thing (`machinery/processes/question_subject.rs`) |
| `details::node_set(ANNOUNCED_SET)` | `navigator.rs` | `Announced`, the announcement's set |
| Every commit sets `Navigator::on_focus()` | `reduce.rs` 419 | `followed`, under `FollowFocus` |
| A silent re-take keeps the navigator and drops a review range in the old node | `reduce.rs` 274 to 300 | no re-take: a repeated focus is dropped before any commit (`repeats` in `focus.rs`), and a re-attached focus's review starts unset (`ended`), where the review phase keeps its position ([review](../roadmap/review.md), "Verbatim's work") |
| A controlled selection moves the navigator | `reduce.rs` 1285, `changes.rs` 509 | `moved`, called by the work of `docs/roadmap/focus.md`, "Selection in a list the focus controls" |
| An outpost's end drops the navigator | `entries.rs` 888 to 895 | `ended`, giving `Unheld`; re-seeding from the focus is the work of `docs/roadmap/review.md`, "The review cursor on objects that no longer exist" |
| Review's commands read the navigator and its text | `review_text.rs` 319 to 381 | the review row reads `core.navigator` |
| The navigator's announcement text: selection, else the caret's line | `editing.rs` 704 to 805 | the text steps on the navigator's held node, as `Cx::focus_text` reads the focus's |
| `read_values`, a live read used by selection, changes and the focus report | `selection.rs` 232, 257, 305; `changes.rs` 466, 753; `report_focus.rs` 103 | not the navigator's: a typed `Read` |
| `Message::NoNavigatorObject`, `MoveToFocus`, the edges, `Activate`, `Invoke`, `NoAction` | `reduce.rs` 1155 to 1220, 1624 to 1639, 183 to 203 | the same messages; `Invoke` comes from UI Automation's action name (`UIA/__init__.py` 2386) |
| `Effect::CopyToClipboard`, with no confirmation | `navigator.rs` `report_object` | the clipboard's write, read back and confirmed as NVDA's |
| What was spoken of the focus (`focus_read_spoken`) | `navigator.rs` `report_object`, `to_focus` | the focus's `Reported`, through the announcement's `speak` |
| The desktop window's kept name | `navigator.rs` `report_object` | the `Desktop` behaviour |
| The navigator's call counts | legacy:crates/mockapp/tests/call_counts.rs 1045, 1063, 2341 | the matrix's rows of `PathFrom` and of "Executor changes" |
| End-to-end scenarios that navigate | legacy:crates/verbatim-e2e/src/scenarios/object_navigation_over_uia.rs, `review_dead_object.rs`, `system_information_tree.rs`, `crash_recovery.rs` | moved to the announcement port's build: they assert object speech, which is silent until then; they then run on the new Core with the old gestures' keys, and each scenario's expected speech is NVDA's |

Not carried: the old navigator's refresh of a kept snapshot at each report (`navigator.rs` `report_object`), since the new record keeps no read and every command reads live, as NVDA's properties are.

## Size

NVDA's lines for this behaviour, without blank lines and comments: the scripts 402 (`globalCommands.py`), the simple tree 127, the navigator in `api.py` 109, UI Automation's relations and action 96, IAccessible's relations, window root and action 199, window objects 59, `accNavigate` 23, the had-focus mark 45, the location texts 25: 1,085 in all. NVDA's five presentation classes and their choosing add about 40 lines (`IAccessible/__init__.py` 752 to 777, 2288 to 2291, 2778 to 2785, 2800 to 2805), and its click 15 (`textInfos/__init__.py` 611 to 625, 724 to 738): about 1,140 in all. Verbatim's estimate: the record 150, the commands 480, the classification and walk 250, the five behaviours 80, the click's shell work 60, the executor changes 350, settings and messages 60: about 1,430, 1.25 times NVDA's, a figure to report. It counts the executor's relations and the port of `presentationType`, which are built.

## Differences from NVDA

Each is built and goes into the parity ledger as pending at the build.

| Case | NVDA says or does | Verbatim says or does |
|---|---|---|
| A navigator command before the first focus, or at any time while `FollowFocus` has been off since the start and to focus was never used | NVDA's navigator is the desktop (`core.py` 612); parent says "No containing object", first child reaches a top-level window | "No navigator object" |
| A navigator on a focus Verbatim holds no node for, or whose reader ended | the command acts on the focus object | "No navigator object" (move focus: "No focus") |
| `FollowFocus` off, and the focus moves onto the navigator's object | caret moves move the review position (`review.py` 172) | they do not, until to focus or a move onto it |
| A simple walk across more than 1,000 nodes | walks a wide layout subtree to its end; only a deep chain meets Python's recursion limit | cut at 1,000 nodes: nothing said, the navigator unchanged |
| A parent move in a hung application | the cancelled call fails, and the parent falls back to the window's parent (`UIA/__init__.py` 2137 to 2145) | the edge's message, "No containing object" |
| Current object after a move onto the focus | speaks and caches as the moved-to object, a new instance with an empty cache (`speech/speech.py` 770 to 773) | speaks as the focus and writes the focus's `Reported`, so a property spoken earlier of the focus may be left out |
| A navigator object in another program's window | read in NVDA's process | see "Another program's window" |

## Claude's decisions

Each recorded as (Claude, 2026-12-09), for Dickson to reverse:

- The review position moves from the focus's record into the navigator's.
- A move decides "the navigator is the focus" by the reader's `IsOneOf` at the move, and speaks through `say_about` or `say` by it; this builds the had-focus mark with no field.
- A simple walk is cut at 1,000 nodes.
- `Related`'s probes are not kept between candidates until a measurement; the property `DesktopRect` is added; `Activate` acts on exactly its subject and Core walks the parents.
- The navigator's record has `Unheld` for both no-navigator causes; the review row adds `FromReview` for a review position whose object is the navigator.
- The five presentation classes become behaviours. `GenericClient` and `ClassRead`'s child count are built (Claude, 2026-12-11), and so is `Desktop`.
- Activate's click is a new local `Blocking` kind, `Click`, which judges the foreground when it runs.
- `On::Navigator`, `Cx::focus_now` and `announcement::speak_object` carry a move's speech; `FocusNode::candidates` gives the focus's node to an `IsOneOf`.
- To focus reads the caret, so that the review position is fixed there as NVDA's is.
- The text interface of the current object's presses 2 and 3 is a text pattern or the edit field's behaviour.
- A command with no navigator says "No navigator object", and every relation failure but `Left` and `Malformed` says the edge's message.
- `ReportLandmarks`, `ReportTables` and `ReportTableCellCoords` join Core's settings with NVDA's defaults and no file field.

## Limits

- The object speech, `getPropertiesSpeech`, is the announcement port's; until it is built, the moves speak what `features/announcement.rs` `speak` speaks, which is nothing (259 to 262), and the tests of object speech and the end-to-end scenarios move to that build.
- Roles that only IAccessible2, Java and web objects report (section, paragraph, landmark, region and the rest of step 5 and 6), `roleText` and `landmark` join the classification with those backends.
- Braille and touch gestures are not built.

## Another program's window

An object in another program's window is read by that program's own reader. Navigation that reaches such a window, from a top-level window to its parent, the desktop, and on to the desktop's children or the window's siblings, hands over to that reader, and so does the control at a point of the screen. A reader has one worker, and Core never abandons that of the program in use (`spared`, `crates/deterministic/verbatim-core/src/machinery/reducer/check.rs`), so a program that froze during a read would otherwise hold up the reader of the program in use.

Not built: today the outpost that reached such a window keeps it and calls into the other program (`place`, `node.rs`), and a held plain window answers that it has no relation (`execute/walks.rs`), so first child from the desktop would say "No objects inside" where NVDA reaches a top-level window (`IAccessible/__init__.py` 1311 to 1333). Its test freezes the second program partway through a read and shows that the first still reads its caret keys.
