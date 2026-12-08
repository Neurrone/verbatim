# Object navigation: the batch steps it needs

Scope: the Core lane's rows "base, MSAA, UI Automation and window objects" (2026-12-16) and "the navigator's record" (2026-12-20), with the review and navigation items of `docs/roadmap/product.md` that act on objects: parent, next, previous, first child, next and previous in flow, current object, location, activate, move focus, to focus, review of an object's text. Decision row: `docs/roadmap.md` line 217.

## Inventory first: the steps that exist

The rewrite's step list is `crates/verbatim-model/src/peer/batch.rs` (the `steps!` macro), not `src/batch.rs`, which is the old protocol's list (21 kinds, with `FocusRead` and `Follow`). The peer list has 21 kinds: Read, Test, Related, Ancestors, Descendants, IsOneOf, Activate, TakeFocus, Caret, ReadText, ReadRange, CompareSelection, Select, Locate, MoveBySentence, WaitForCaret, Visible, Move, FindText, ReadColours, ComparePoints. `TakeFocus` was approved on 2026-12-05.

Executors: `crates/verbatim-reader-rules-rewrite/src/execute.rs` (one arm per step) and `node.rs` (`related`, `parent`); `crates/verbatim-reader-windows/src/programs/table.rs` runs only the text steps in remote programs: "`Related` and `Descendants` run by calls until they gain rows" (its `PERF(port)` line 28).

Old code: `crates/verbatim-core/src/navigator.rs` did parent, first child, next and previous as one `Related` each, reading the announced set, and activate as one `Activate`; review of the navigator's text was `ReadRange` then `ReadText` at the caret. The old `verbatim-uia-rops/src/batch/` had `walk.rs` (a `Descendants` program, about 50 + 20 + the read's properties instructions per child, at most 60 children a run) and `object.rs` (`Read`, `Test`, `IsOneOf`, `Activate`, `Follow` by calls only). The old code had no simple review: `docs/parity/review.md`, "Navigation tree shape", records "simple review is not offered", **Pending**, chosen 2026-07-16 by no one recorded.

| Behaviour | NVDA (pinned source) | Existing step | Gap |
|---|---|---|---|
| Parent, raw | `NVDAObjects/UIA/__init__.py` 2136; `IAccessible/__init__.py` 1229, 2325; `window/__init__.py` 287 | `Related { Parent }`, with NVDA's API correction (`node.rs` `parent`) | none |
| Next, previous, first, last child, raw | UIA 2156 to 2210 (raw tree walker, `correctAPIForRelation`); IAccessible 1263 to 1370 (`accNavigate`, `AccessibleChildren` only as first or last child's fallback, descendant-window check); window 255 to 285 (`GetWindow`, `isUsableWindow`) | `Related { FirstChild, LastChild, NextSibling, PreviousSibling }` | executor only: `msaa_related` finds siblings and children by `AccessibleChildren`, not `accNavigate`; UIA siblings and children get no API correction; window objects' `GetWindow` walk is not there. Not a new kind |
| Simple parent | `NVDAObjects/__init__.py` 982 | `Ancestors` reads every ancestor to the depth, or `Related { Parent }` repeated | none needed; see the simple tree below |
| Simple next, previous, first, last child | `_findSimpleNext`, 988 to 1046; `presentationType` 910 to 980, UIA 2121 (content and control element), IAccessible `WindowRoot` 2311 (`WS_SYSMENU`) | `Related` repeated, Core classifying each node; `Descendants` with `matcher` content and `prune` unavailable, `limit` 1, gives simple first child exactly, but not last child (no reverse walk) nor next or previous (which climb out of layout parents) | see the simple tree below |
| Next and previous in flow | `globalCommands.py` 4616, 4654: compose `simpleFirstChild`, `simpleNext`, `simpleParent` whatever the simple review setting | as the simple tree | as the simple tree |
| Speech of the object reached | `speech.speakObject(reason=FOCUS)`; position from `UIA` 2417 (`PositionInSet`, `SizeOfSet`, `Level`), IAccessible 1782 | `Read` (or `Related`'s `set`) with the announced set | none |
| Object review text, no text interface | `NVDAObjectTextInfo`, `NVDAObjects/__init__.py` 54 | `Read` of name, value, description; Core builds the text | none |
| Object review text, with text | text interface | `Caret`, `ReadText`, `ReadRange`, `Move` | none |
| Location | `navigatorObject_currentDimensions` 1635 | `Read` of `Rect`; `Locate` for text | none |
| Activate | 1862 | `Activate` | none |
| Move focus, then caret to review | 1694; `IAccessible` 1765 (`accSelect` take focus), UIA 1816 (`SetFocus`) | `TakeFocus`, then `Select` with equal points | none |
| To focus | 1668 | nothing asked: the committed focus's record | none |

Status bar commands (`api.py` 438, `objectFromPoint` at the foreground's bottom left) are review's row, not this one; they would need a point subject later.

## The simple tree

Classification needs: states (invisible), role, name and description blank or whitespace, the UI Automation content-and-control flag (`IsContent`), a static text's whole text, a window root's `WS_SYSMENU`, and the settings `reportLandmarks`, `reportTables`, `reportTableCellCoords`. `roleText` and `landmark` are NVDA's base `None` for MSAA and UI Automation; they matter only for IAccessible2, whose steps are a later decision. Everything but `WS_SYSMENU` is readable today; the blank test and the settings are Core's, so a `Matcher` sent to a reader could not express it without a new matcher form (the extension grammar, a public contract).

Option A, no new step: Core ports `_findSimpleNext` and classifies; each tree move is one `Related` reading the classification set, with a `ReadText` of the document conditioned on a `Test` for static text. A batch can unroll several moves with `Test` conditions (16 steps). Cost: one pipe crossing per batch beyond NVDA's own calls, which are the same calls (one walker call and one cached read per candidate). Adds one property, the window's system-menu style, read from Windows with no call into the application.

Option B, a new step `SimpleRelated { subject, relation: Parent | Next | Previous | FirstChild | LastChild, content: Matcher, unavailable: Matcher, nodes, set }`, answering `Found(NodeRead) | Edge | Cut` (a cut walk must not be said as "No next"). One crossing. Needs the matcher form for blank strings, moves the walk's judging into the reader, and as a remote program costs about 100 instructions a node, so at most about 100 nodes per 10,000.

Option A was chosen by the design rule that a mechanism is added only after a measurement shows the simpler one misses a budget; B only if the capture below shows a layout-heavy tree (File Explorer, Settings) taking more crossings than a budget allows. `Related` should not gain a filter parameter, since a filter with `ControllerFor` or `FirstSelectedItem` would be an invalid combination and its answer cannot say "cut".

## Decisions

- Both trees are ported: the full tree and simple review, chosen by `simpleReviewMode` with NVDA's name, simple review off by default where NVDA's is on; next and previous in flow use the simple tree in either setting, as NVDA's do (Dickson, 2026-12-09; [the parity entry](../parity/review.md), "Navigation tree shape").
- Option A: Core classifies each object, with no new batch step; option B returns only with a measurement showing option A misses a budget (Dickson, 2026-12-09).
- `simpleReviewMode` and `followFocus` join the settings file with NVDA's names when the review row builds them (Dickson, 2026-12-09).
- No new waiting request, queue hook or process placement: Core's reducer runs the navigator commands as event-queue jobs. The navigator below the lock screen rides on the pending lock-screen placement.

## Captures needed before the build

None exist: no object-navigation trace or recording is in `experiments/`, `crates/verbatim-core/tests/fixtures/recordings/` or `experiments/nvda-beside-the-recorder/` (caret, review line, Explorer focus, terminal only). `tools/nvda-headless/` has no readme. Needed, through `trace.py` and the patched NVDA copy:

- NVDA's numpad 8, 4, 6, 2, 3 and 9, with simple review on and off, in a Win32 dialog (MSAA window roots, group boxes), File Explorer (UI Automation, layout panes), and Notepad (window objects, edit), with the calls each move makes, to judge option A's crossings and to replace guesses about `accNavigate` against `AccessibleChildren`.
- Recordings of the same worlds for replay: the light recorder reads only at focus moves, so it must also record the tree reads a navigation makes.
