# The typed protocol: the walk kinds still to build

The walk kinds by which Core asks a reader to walk an object tree, each one round trip, and NVDA's 39 object-tree traversals ("sites") with the kinds each uses. Roadmap items cite a site by its number here ("Traversal: typed-protocol site 29").

Built: the typed references, subjects, read sets and tells, and the first walk kinds: `PathFrom::Raw` with the five `StepMove`s and `NamedChild`, `Ancestors::Raw` with every `UpBy`, `Subtree::Raw` and `Subtree::Uia` with their resumes, and `UiaControllerFor`, with the dialog text (site 4). Their types and rules are in [`verbatim-protocol`'s walk module](../../crates/deterministic/verbatim-protocol/src/peer/walk.rs), whose docs win where this design differs; the protocol's rules are in [ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md). The rest of this document is the design of the kinds still to build, each built by the roadmap item that names its site (section 2's last table).

Dickson approved these walks on 2026-12-11, so an item that builds one asks nothing more of him.

## 1. The walk kinds

### 1.1 Which kind a walk uses

Read off NVDA's code, one construct to one kind:

| NVDA's code | Kind |
| --- | --- |
| a fixed chain of attributes ending at one object (`obj.parent.parent.next.lastChild`, `labeledBy`, `activeChild`) | `PathFrom` |
| `simpleNext` and the other simple relations, `nextInFlow` and `previousInFlow` | Core's own walk, one `PathFrom::Raw` relation a question (section 1.6) |
| a group box's `_getNextSkipWindows` | `MsaaRelated` |
| UI Automation's `controllerFor` | `UiaControllerFor` |
| IAccessible2's `controllerFor`, `errorMessage`, `detailsRelations` | `Ia2ControllerFor`, `Ia2ErrorMessage`, `Ia2Details` |
| a loop over `parent` or `container` | `Ancestors` |
| a loop over `next` or `previous` | `Siblings` |
| a loop over `firstChild` | `FirstChildren` |
| a loop over NVDA's flattened order (a browse-mode next or previous, a walker's next with its parent's next) | `DocumentOrder` |
| a loop over `flowsTo` or `flowsFrom` | `Flow` |
| a recursion or iteration over `children` or `recursiveDescendants` | `Subtree` |
| `findFirst` or `findAll` over descendants | `UiaFind` |
| `normalizeElement` | `UiaNormalize` |
| the child of a text range at a position (`getChildren` on a range with `rangeFromChild`) | `ChildAt` |
| properties of objects already named | `Read` |

A test NVDA's loop makes on one node goes in the kind's `stop.at`, `enter` or `pause`, except whether an object is presented, which is Core's (section 1.6); a test on two nodes (a sibling, the start, a parent) is Core's, over the answer, except a comparison with a node Core names (`Known`), which only the reader can make since only it holds the live objects; a read NVDA makes only after such a test is one more request for the whole walk, never one per node.

### 1.2 The types

Each kind is an enum with one variant per tree it can walk: `Raw`, NVDA's relations with each object in its window's API (`correctAPIForRelation`); `Uia`, a UI Automation walker from a UI Automation node. Core adds each variant through its own constructor, whose handle is typed by that variant's answer, and parses the answer against the request it sent.

```rust
pub enum StepMove { Parent, Next, Previous, FirstChild, LastChild }       // the five with simple forms
pub enum Relation { Move(StepMove), Container, Child(u16), LabelledBy, ActiveChild }  // NVDA's base NVDAObject's
pub enum MsaaRelation { NextSkipWindows }                             // defined on an MSAA class only
/// At most 10 each: `of([..])` checks the count at compile time; `TryFrom`
/// at run time, in deserialization and in an extension's parse.
pub struct RawPath(Vec<Relation>);

pub enum UiaWalker { Raw, Control, Where(UiaCondition) }
pub enum UiaCondition { Property(UiaIs), And(NonEmpty<UiaCondition>), Or(NonEmpty<UiaCondition>), Not(Box<UiaCondition>) }

pub struct NodeReads<R> { pub always: ReadSet<R>, pub when: Vec<(Matcher, ReadSet<R>)> }
pub struct WalkStop { pub before: Vec<Known>, pub at: Option<Matcher>, pub most: Option<Steps> }
pub enum Direction { Forward, Back }
/// NVDA's `goneNextOnce` and `gonePreviousOnce` (`UIAHandler/browseMode.py` 352, 456).
pub enum OrderDirection { Forward { start_past: bool }, Back { start_before: bool } }

pub enum PathFrom {
    Raw { start: Subject<NodeRef>, path: RawPath, reads: NodeReads<NodeRef> },                        // => PathAnswer<NodeRef>
}
pub struct MsaaRelated { pub start: Subject<MsaaNodeRef>, pub relation: MsaaRelation, pub reads: NodeReads<NodeRef> } // => Option<NodeAnswer<NodeRef>>
pub struct UiaControllerFor { pub start: Subject<CoreRef<UiaNode>>, pub reads: NodeReads<CoreRef<UiaNode>> }           // => Vec<NodeAnswer<CoreRef<UiaNode>>>
pub struct Ia2ControllerFor { pub start: Subject<CoreRef<Ia2Node>>, pub reads: NodeReads<MsaaNodeRef> }          // => Option<NodeAnswer<MsaaNodeRef>>
pub struct Ia2ErrorMessage { pub start: Subject<CoreRef<Ia2Node>>, pub reads: NodeReads<MsaaNodeRef> }           // => Option<NodeAnswer<MsaaNodeRef>>
pub struct Ia2Details { pub start: Subject<CoreRef<Ia2Node>>, pub reads: NodeReads<MsaaNodeRef> }                // => Vec<NodeAnswer<MsaaNodeRef>>

pub enum Ancestors {
    Raw { start: Subject<NodeRef>, up: UpBy, include_start: bool, stop: WalkStop, reads: NodeReads<NodeRef> },  // => CrossingWalkAnswer
    Uia { start: Subject<CoreRef<UiaNode>>, walker: UiaWalker, include_start: bool, stop: WalkStop, reads: NodeReads<CoreRef<UiaNode>> }, // => WalkAnswer<CoreRef<UiaNode>>
}
pub enum UpBy { Parent, Container, ParentPastEdge }
pub enum Siblings {                                   // Raw => CrossingWalkAnswer; Uia => WalkAnswer<CoreRef<UiaNode>>
    Raw { start: Subject<NodeRef>, direction: Direction, stop: WalkStop, reads: NodeReads<NodeRef> },
    Uia { start: Subject<CoreRef<UiaNode>>, walker: UiaWalker, direction: Direction, stop: WalkStop, reads: NodeReads<CoreRef<UiaNode>> },
}
pub enum FirstChildren { /* Raw, Uia as Siblings, without a direction */ }
pub enum DocumentOrder { /* Raw, Uia as Siblings, with `way: OrderDirection` and `within: Option<Known>` for `direction` */ }
pub struct Flow { pub start: Subject<CoreRef<Ia2Node>>, pub direction: Direction, pub stop: WalkStop, pub reads: NodeReads<MsaaNodeRef> } // => WalkAnswer<MsaaNodeRef>

pub enum Subtree {
    Raw { start: Subject<NodeRef>, enter: Option<Matcher>, levels: DepthAndPause, order: WalkOrder, reads: NodeReads<NodeRef>, budget: Budget },  // => TreeAnswer
    Uia { start: Subject<CoreRef<UiaNode>>, walker: UiaWalker, enter: Option<Matcher>, levels: DepthAndPause, order: WalkOrder, reads: NodeReads<CoreRef<UiaNode>>, budget: Budget }, // => UiaTreeAnswer
}
pub struct DepthAndPause { depth: Option<Depth>, pause: Option<Pause> }    // private; DepthAndPause::new refuses from_depth > depth
pub struct Pause { pub at: Matcher, pub from_depth: Depth }
pub enum WalkOrder { Depth, Breadth }

pub enum UiaFind {
    First { start: Subject<CoreRef<UiaNode>>, condition: UiaCondition, reads: NodeReads<CoreRef<UiaNode>> },                   // => Option<NodeAnswer<CoreRef<UiaNode>>>
    All { start: Subject<CoreRef<UiaNode>>, condition: UiaCondition, reads: NodeReads<CoreRef<UiaNode>>, budget: Budget },     // => FindAllAnswer
}
pub struct UiaNormalize { pub start: Subject<CoreRef<UiaNode>>, pub walker: UiaWalker, pub reads: NodeReads<CoreRef<UiaNode>> } // => Option<NodeAnswer<CoreRef<UiaNode>>>
pub struct ChildAt { pub subject: Subject<TextNodeRef>, pub at: Point, pub edge: TextEdge, pub root: Known, pub reads: NodeReads<CoreRef<UiaNode>> }  // => Option<ChildAtAnswer>
pub enum TextEdge { Start, End }
pub struct ChildAtAnswer { pub child: NodeAnswer<CoreRef<UiaNode>>, pub past: bool }

pub enum Resume {
    Tree(ResumeTree),         // => TreeAnswer
    UiaTree(ResumeUiaTree),   // => UiaTreeAnswer
    FindAll(ResumeFindAll),   // => FindAllAnswer
}
/// Private fields and not Clone: `new` takes the paused reference by value,
/// and only decoding makes one otherwise.
pub struct ResumeTree { paused: ReaderRef<PausedTree>, budget: Budget }
impl ResumeTree { pub fn new(paused: PausedTreeRef, budget: Budget) -> Self { .. } }
pub struct ResumeUiaTree { .. }                           // the same, from a PausedUiaTreeRef
pub struct ResumeFindAll { .. }                           // the same, from a PausedFindAllRef

// Parsed answers.
/// The node's nearest window is its reference's (`node.window()`), held once in the record its copies share.
pub struct NodeAnswer<R> { pub node: R, pub values: PropertyReads }
/// `Msaa`: the listener's path met a window read through MSAA, which an outpost goes on from.
pub enum PathAnswer<R> { Node(NodeAnswer<R>), Missed { at: PathPlace }, Msaa { at: PathPlace, window: WindowHandle } }
/// What a walk along a UI Automation walker or a flow answers: it cannot cross windows.
pub struct WalkAnswer<R> { pub nodes: Vec<NodeAnswer<R>>, pub end: WalkEnd }
pub enum WalkEnd { Before(StopPlace), Matched, Most, Exhausted, Failed { why: NoAnswer } }
/// Which entry of the request's `WalkStop.before` ended the walk: a private index the parse
/// checked, which finds the entry in the job's own list of the same order.
pub struct StopPlace(u32);
impl StopPlace { pub fn of<T>(self, list: &[T]) -> Option<&T> { .. } }
/// What a walk along NVDA's relations answers, which can cross windows and APIs.
pub struct CrossingWalkAnswer { pub nodes: Vec<NodeAnswer<NodeRef>>, pub end: CrossingWalkEnd, pub probes: Vec<Probe> }
pub enum CrossingWalkEnd { Before(StopPlace), Matched, Most, Exhausted, ProcessBoundary,
                       ParentFailed { why: NoAnswer, from: Option<WindowHandle> },
                       PlainFrom(WindowHandle) }
/// How the walk of the listener's read of a focus event ends: at a window that the program's outpost goes on from, or as any walk.
pub enum HeardWalkEnd { StoppedAt { window: WindowHandle, api: Backend }, Ended(CrossingWalkEnd) }
pub struct TreeAnswer { pub nodes: Vec<Branch<NodeRef>>, pub probes: Vec<Probe>, pub end: TreeEnd }
/// A node in the walk's order, with the private place of the one it is under, counted over the walk's parts.
pub struct Branch<R> { pub node: NodeAnswer<R>, pub parent: Option<NodePlace> }
pub enum TreeEnd { Done, Paused { why: PauseWhy, walk: PausedTreeRef }, Stopped(StopWhy) }
pub struct UiaTreeAnswer { pub nodes: Vec<Branch<CoreRef<UiaNode>>>, pub end: UiaTreeEnd }
pub enum UiaTreeEnd { Done, Paused { why: PauseWhy, walk: PausedUiaTreeRef }, Stopped(StopWhy) }
/// What ends a walk down whole before its tree does (section 1.3).
pub enum StopWhy { Repeated, TooDeep }
pub struct FindAllAnswer { pub nodes: Vec<NodeAnswer<CoreRef<UiaNode>>>, pub paused: Option<PausedFindAllRef> }
pub enum PauseWhy { Matched, Budget }
/// Not Clone: moved into Resume. Each drop releases the reader's state.
pub struct PausedTreeRef(CoreRef<PausedTree>);
pub struct PausedUiaTreeRef(CoreRef<PausedUiaTree>);
pub struct PausedFindAllRef(CoreRef<PausedFindAll>);
```

- **Core's typed steps.** These are the kinds as they travel. Core writes each through a typed step of `peer::step` (`PathFrom<S>`, `UiaControllerFor<S>`, `Ancestors<S>`, `Subtree<S>`, `UiaSubtree<S>`, `ResumeTree<S>`, `ResumeUiaTree<S>`), generic over the property set `S` it reads of every node, as its `Read<S>` is, whose answer is `Found<S>` in place of `NodeAnswer` (Claude, 2026-12-16). `NodeReads.when` has no such step until a caller needs it.
- **One type parameter, and only a reference type.** `NodeAnswer<R>`, `PathAnswer<R>`, `WalkAnswer<R>`, `Branch<R>`, `NodeReads<R>`, `ReadSet<R>`, `Subject<R>` and `Earlier<R>` are each the same shape for every reference type, so one generic type stands for what would otherwise be four copies of a struct. Where the shape differs by tree, the type is concrete: a walk along NVDA's relations can end at a process boundary, a plain window or an MSAA window and carries the probes of the windows it crossed, so it is `CrossingWalkAnswer`, and a UI Automation walker's walk, which can do neither, is `WalkAnswer<CoreRef<UiaNode>>`, with no arm Core must call unreachable. No trait ties a request to its answer; each variant's constructor does.
- **Wire answers and parsed answers.** The reader's answer carries indexes: `Before(u32)` into the request's `WalkStop.before`, `Missed { at: u8 }` into the path, `parent: Option<u32>` per subtree node. Core parses each answer once against the request it sent: an index past its list, a parent not earlier than its child, or an end the variant cannot have (a crossing in a UI Automation walk) is a malformed answer, a defect. The answers' references become Core's in the same parse (`crates/deterministic/verbatim-protocol/src/peer/reference.rs`), so a walk's message types are `ReaderNodeAnswer<R>`, `ReaderWalkAnswer<R>` and `ReaderWalkEnd` beside Core's. The parsed types hold no unchecked index: `Before` holds a `StopPlace`, since a `Known` is a message's value that Core neither reads nor compares; `PathPlace` and `NodePlace` are private and made only by the parse, which checks that a parent comes before its child over every part of the walk.
- `DepthAndPause` and `RawPath` are made only by constructors that check their bounds, which deserialization and an extension's parse call; `Budget`, `Steps` and `Depth` are bounded in their types.
- Core's standing verdicts travel once in the request (`Batch.verdicts`), filled as it is sent (today's `with_verdicts`, `peer/plan.rs` 231), and each `Resume`'s request carries them as they stand then; `Ancestors.verdicts` and `Windows::Cross` go.
- The reader compares a node with another only against nodes Core names (`WalkStop.before`, `within`, `ChildAt.root`), by NVDA's equality (today's `until` and `IsOneOf`, `node.rs` 1185 to 1270).

### 1.3 NodeReads, and where a pause falls

- A node is reached, then `reads.always` is read (in UI Automation, through the hop's cache request, NVDA's base cache request, `UIAHandler/__init__.py` 547 to 553), then `stop`, `enter` and `pause` are tested, each property read lazily into the node's record, then each `when` whose matcher holds is read. A node is never read twice in one request (today's `descend` reads every answered node twice, `execute.rs` 1002 and 1024).
- On NVDA's raw relations a path's hops read nothing.
- A pause falls only just before a relation step, when the nodes reached have reached `budget`, or at a node matching `pause.at` at `pause.from_depth` or deeper, after its reads. A visit is never split, so a walk run in one part and in several reaches the same nodes in the same order (the earlier `Traverse` design's section 1.4, kept).
- **A paused walk's reference.** Each paused kind's reference wraps a `CoreRef` of its own kind, is not `Clone`, is made only by Core's parse of a paused end, and is moved into its `Resume` variant, whose content is private and built only by a constructor that takes that reference by value, with its hold. A resume that pauses again answers a new reference for the reader's same state under a new id; one that ends answers `Done` and the reader drops the state. So a walk cannot be resumed twice, before it paused, or as another kind. Dropping the reference releases the reader's state as any reference's drop does (`crates/deterministic/verbatim-protocol/src/peer/reference.rs`). A late answer of an abandoned request is never turned into Core's, so the next message to its reader omits the walk's id, which releases the state.
- **What ends a walk down.** A `Subtree` ends at its tree's end, or whole and early, with what it read answered, as `Stopped`: at an object it has reached already (`Repeated`), or at an object more than 100 levels below its start (`TooDeep`; Dickson, 2026-12-16), since a loop with two children a level would double at each. A budget only pauses it. An object is one already reached by a UI Automation element's runtime id, or by an MSAA object's event ids. A loop of MSAA objects with no address ends at the depth limit, as the matrix's looped tree shows. A `depth` in the request is not this limit: the walk goes no deeper and ends `Done`.
- Held state exists only where a kind can exceed its cap: a `Subtree` (a stack of levels and fetched `children` lists) and a find-all (the array of one `FindAll` call). A walk resumes from its last node with a new request, holding nothing.

### 1.4 Extensions

An extension reads through seven plain functions, each one request ([the extension system](extensions.md), "Reads"), which add no kind: `path` is `PathFrom`, `children` a `Subtree` one level deep, `ancestors` `Ancestors`, and `find` a `Subtree` or `UiaFind`. Their WIT is a public contract, Dickson's.

An interface that puts several kinds in one request is added only if a measured hook needs it, one operation for each kind. WIT cannot hold everything these types do, so Core's parse would then refuse as `bad-request`, before anything is sent: a path of more than 10 steps; a zero or too large budget, count or depth; a pause deeper than its walk; a step naming a later step, or one whose answer holds another API's nodes; a property the node's API cannot read; and a matcher that does not parse. A node handle would be typed by its API, and a paused walk would be a resource moved into `resume`, so that it cannot be resumed twice.

### 1.5 The relations

Each is defined in the reader as NVDA defines it. A start that has gone answers as one with no such relation, as NVDA's getters give none, so a caller that must tell the two apart reads the start in the same batch.

- **`StepMove`s on NVDA's raw relations: `Parent`, `Next`, `Previous`, `FirstChild`, `LastChild`**: MSAA `IAccessible/__init__.py` 1229 to 1370 (a simple child's parent is child 0; `accParent` with the window hack; `accNavigate` with the first and last child's `AccessibleChildren` fallback; `correctAPIForRelation`), with the Mozilla document's parent fallback to `NAVRELATION_NODE_CHILD_OF` (`NVDAObjects/IAccessible/mozilla.py` 172 to 187) added by the Mozilla item; UI Automation `UIA/__init__.py` 2136 to 2209 by `RawViewWalker` with the base cache request; a plain window `window/__init__.py` 255 to 292. Today's `related`, `msaa_related` and `Finder::parent` (`node.rs` 714 to 866), generalised.
- **Steps along a UI Automation walker**: the walker's call with its condition, `GetParentElement` and the rest; `NormalizeElement` for `UiaNormalize`; `FindFirst` and `FindAll` with `TreeScope_Descendants` one call each.
- **`children`, which `Subtree` walks**: MSAA `AccessibleChildren` (`IAccessible/__init__.py` 1372); UI Automation the cached children of NVDA's base cache request with `TreeScope_Children` (`UIA/__init__.py` 2211 to 2229), a request that sets no tree filter (no `TreeFilter` in NVDA's source) and so has UI Automation's default, the control view; each child in its window's API. So `Subtree::Raw` walks UI Automation children in the control view, as today's dialog walk does. Children that this call does not list are stepped through by the raw walker, first child then next, as in NVDA (2232 to 2233). `Subtree::Uia` lists an element's children by the same call in its walker's view.
- **`Container`**: `parent` (`NVDAObjects/__init__.py` 684), except an MSAA window root, whose container is `findGroupboxObject` (`IAccessibleHandler/__init__.py` 1137 to 1164; `IAccessible/__init__.py` 2336 to 2341): earlier sibling windows by `GW_HWNDPREV` until none or a self-loop, each window's class, `BS_GROUPBOX` style and visibility read by plain calls, the style by a shared bit as NVDA tests it, so a check box, a radio button or a default button is a candidate too; for a candidate only, its client object's location, the subject's own location, read once, and the client's role; the first that is a grouping and whose rectangle contains the subject's wins, else the parent. A client object or a location that cannot be read gives up the search, as NVDA's bare `except` does, and so does a candidate whose window is hung, which is asked nothing (NVDA has no such check; Claude, 2026-12-16), and a role that cannot be read passes over the candidate. A window root is known from the address and role the step to its parent reads already. The list of siblings alone ends the search: windows reordered while it runs are read where they are then, and a window destroyed has no previous one. Built in `node/group_box.rs` of the reader rules. Only on NVDA's raw relations.
- **`Child(i)`**: `accChild(i + 1)`, falling back to `children[i]` (`IAccessible/__init__.py` 1423 to 1431); UI Automation's `children[i]`; a plain window none.
- **`LabelledBy`**: an IAccessible2 object's `LABELLED_BY` relation, else `accNavigate(NAVRELATION_LABELLED_BY)` (`IAccessible/__init__.py` 1209 to 1227); UI Automation's `LabeledBy` (`UIA/__init__.py` 2492 to 2503); the base's none (`NVDAObjects/__init__.py` 1088).
- **`ActiveChild`**: MSAA `accFocus` (`IAccessible/__init__.py` 1744); the base's none (`NVDAObjects/__init__.py` 1054).
- **`MsaaRelation::NextSkipWindows`**: site 9's `_getNextSkipWindows` (`IAccessible/__init__.py` 2377 to 2387), defined on NVDA's `Groupbox` class: `next`, else the parent if its role is a window and that parent's `next` if its role is a window, then that one's first child. Core writes it only for a node it has classed as a group box.
- **IAccessible2 relations**: the relation's targets, normalized (`IAccessible/__init__.py` 1984 to 2017): `controllerFor` and `errorMessage` the first target, `detailsRelations` all, `flowsTo` and `flowsFrom` the first target.
- **`DocumentOrder`**: `OrderDirection::Forward { start_past }`: when `start_past`, the start is answered if the tree takes it (along a walker, if the walker's condition holds of it, NVDA's `isUIAElementInWalker`) and its first child is walked; otherwise its subtree is passed. Then the first child, else the next sibling, else the parent repeatedly until one has a next sibling (`UIAHandler/browseMode.py` 456 to 485). `OrderDirection::Back { start_before }`: when `start_before`, the deepest last child of the start, else the start if the tree takes it; then the previous sibling and its deepest last child; with none, the parent, answered (`browseMode.py` 352 to 391). `within` ends it `Exhausted` at the node it names without answering it.
- **`ChildAt`**: NVDA's narrowing loop for site 34 (`browseMode.py` 287 to 351 backward, 394 to 455 forward): the range from the position to the document's end (or start), the range's first (or last) child, its `rangeFromChild`, and while that child's range reaches past the position (`CompareEndpoints`), the range moved to the child's start (or end) and its children fetched again; then the child compared with `root`, giving none when equal; then whether the child's range lies past (or before) the position. Backward, the end of the range is first moved back by one character, since Edge counts a child that starts at the range's end among its children; without this, the link just after the position is found again (`nvda/source/UIAHandler/browseMode.py` 287 to 300).

### 1.6 Presentation, which Core judges

Core judges every object in object navigation and simple review (Dickson, 2026-12-27), because extension rules correct the control that is judged and only Core sees the correction ([the rules](extension-rules.md), "Raw or corrected"). So no kind has a variant for NVDA's simple view and none takes a test of presentation: a raw walk returns facts, and Core judges them in order. The simple relations (`NVDAObjects/__init__.py` 982 to 1046) are Core's own walk, one relation a question ([object navigation](objects.md), "The simple tree").

`presentationType` (`NVDAObjects/__init__.py` 909 to 980) reads states, role, landmark, role text, a static text's whole text, name and description, with the configuration. Core has one port of it (`crates/deterministic/verbatim-core/src/features/announcement/presentation.rs`), which takes the overrides too, those left by their items (`WindowRoot` 2317 to 2323, and MSHTML, Mozilla, Office and NVDA's own windows). Facts it needs and does not take yet:

- The role text: IAccessible2's `roledescription` attribute, `ia2Web.py` 194; MSHTML's, `MSHTML.py` 1128; UI Automation's aria `roledescription`, `UIA/web.py` 410.
- The landmark of a page read through MSHTML (`MSHTML.py` 756) or UI Automation (`UIA/web.py` 420).
- A static text's whole text, by NVDA's `TextInfo` choice: IA2 text, a UI Automation text pattern's document range, an edit window's text, else `basicText`. NVDA's display model, which a UI Automation window element with the window role reads, is not ported; `basicText` stands for it, a gap of sites 6, 12 and 14 to 17 until the display model is.

## 2. The 39 sites

"Batch" means steps of one request joined by step references or conditions. "First" marks what the first build carries.

| Site | Kinds | Round trips |
| --- | --- | --- |
| A1 to A5, the relations | section 1.5 | n/a |
| A6, `presentationType` | Core's, section 1.6 | n/a |
| A7, `findGroupboxObject` (first) | `UpBy::Container`, and `Relation::Container` when a site asks for it | n/a |
| G0, single property reads of a related object | `PathFrom::Raw` of one relation (first: the five `StepMove`s) | 1 |
| 1, focus ancestry (first) | `Ancestors::Raw(UpBy::Container)` with the focus's `Read` | 1 |
| 2, focus-entered speech | site 1's walk, per-class reads as `NodeReads.when` (IA role client, ids, `WS_SYSMENU`, a status bar's value) | 1 with site 1 |
| 3, IAccessible focus acceptance (first, `focused_above`) | `Ancestors::Raw(UpBy::Parent, include_start: true, stop.at: focused)`, NVDA testing the object itself first (`IAccessible/__init__.py` 882 to 885) | 1 |
| 4, dialog text (first) | `Subtree::Raw` with its pauses, built (`crates/deterministic/verbatim-core`, the dialog text) | for each dialog, 4 for up to 8 texts, then 1 more for each further 16 names, 16 next names and 8 texts, plus 1 per focused node below the top level and per 4,096 nodes |
| 5, IAccessible alert | batch: `Read(ChildCount)`, `Subtree::Raw(enter all, reads States, Role)` guarded on a non-empty alert; the chosen nodes' object speech | 2 |
| 6, notification bar | the simple first child, then the simple next repeatedly, as site 14; the spoken ones' object speech | 1 per question, and 1 per object spoken |
| 7, status bar | batch: `Ancestors::Raw(include_start, stop.at: role StatusBar)` from the hit test, `Subtree::Raw(depth 1, reads Name, Value)` from its last node | 1 |
| 8, mouse and screen explorer | `Ancestors::Raw(include_start, stop.at: not transparent)` | 1 |
| 9, groupbox description | `MsaaRelated(NextSkipWindows)` reading Name, Role; again past a graphic of the groupbox's name; again reading Name from a static text | 2, or 3 with the graphic |
| 10, review activate | an action per node, Core's loop | 1 per attempt |
| 11, parent tree interceptor | `Ancestors::Raw(stop.before: Core's tree interceptor roots)` | 1 |
| 12, flat review position | as 11, reading what presentation is judged by; Core passes over a root it judges is not content and goes on from it. `getScreenPosition`: `Ancestors::Raw(include_start, stop.at: window object)` | 1, plus 1 per root passed over |
| 13, menu ancestry | `Ancestors::Raw(include_start, stop.before: last focus)`, reading nothing | 1 |
| 14, simple relations | `PathFrom::Raw` of one relation, reading what presentation is judged by; Core judges the object and asks the next | 1 per question |
| 15, navigator moves | `PathFrom::Raw`, one relation; in simple review as site 14, then the object's speech | 1; in simple review 1 per question, and 1 for the object found |
| 16, next and previous in flow | Core's walk of simple first child, next, previous, last child and parent, each as site 14, then the object's speech | 1 per question, and 1 for the object found |
| 17, say all by objects | the simple first child and next of each object in turn, as site 14, as far ahead as speech wants. `Subtree::Raw` does not serve it: in UI Automation it walks the control view, and NVDA's `firstChild` and `next` the raw one | 1 per question, and 1 per object spoken |
| 18, fake table navigation | `Siblings::Raw(stop.at: width not 0)`; first and last row `PathFrom::Raw(Parent, FirstChild or LastChild)`; a column by number `Read(ChildCount)` then `PathFrom::Raw(Child(i))` | 1; 2 for a column |
| 19, candidate lists | batch of `Siblings::Raw(Back)` and `Siblings::Raw(Forward)`, each with a `most`; Core judges which are visible candidates, and goes on from the last while all are. `event_show`'s simple first child as site 14 | 1, plus 1 per further part; `event_show` 1 per question |
| 20, focusable container | `Subtree::Raw(pause.at: focusable, from depth 1)` | 1 |
| 21, IA2 table | `Ancestors::Raw(stop.at: has a table)` | 1 |
| 22, MSAA position fallback | `PathFrom::Raw(Parent)` reading `ChildCount` | 1 |
| 23, tree view item count | `Read(ChildCount)` | 1 |
| 24, Qt active child | `Read(ChildCount)`; then `Siblings::Raw(Forward, most: the count, stop.at: focused or selected)` from a `PathFrom::Raw(FirstChild)` | 2 |
| 25, Office symbol list | `Siblings::Raw(stop.at: static text with no shortcut)`; the toolbar's count a `Read` | 1 |
| 26, Mozilla overlay choice | `PathFrom::Raw(Parent)`; `Ancestors::Raw(stop.at: not an outline item)` | 1 |
| 27, math | `Subtree::Raw(depth 1)` reading the IA2 `tag` | 1 |
| 28, UI Automation ancestors by condition | `UiaNormalize(Where(..))`; `UiaFind::First` | 1 |
| 29, replaced content | batch: `UiaNormalize`, `Ancestors::Uia(include_start, stop.before: root)` from it, aria reads as `NodeReads.when(non-empty name)`; the range's text after | 1, plus the text |
| 30, text ancestry fields | `Ancestors::Raw(include_start, stop.before: document root)` reading the field set | 1 |
| 31, tree interceptor membership | `Ancestors::Raw(Parent or Container, include_start, stop.before: root, stop.at: the node-local part)`; Core tests the combo-box parent and goes on from the last node if it fails | 1, plus 1 per false candidate |
| 32, compound documents | `FirstChildren::Raw(stop.at: focusable)`; `Flow(stop.at: not selected)`; `Flow(stop.before: end)`; `Flow(most 1)`; `PathFrom::Raw(Child(i))` | 1 |
| 33, input composition | `PathFrom::Raw(Parent)` or of `[Parent, Parent]` reading the class | 1 |
| 34, UI Automation quick navigation | no position: `UiaFind::All`, `Resume::FindAll`; up: batch `UiaNormalize`, `Ancestors::Uia`; next and previous: `ChildAt` then `DocumentOrder::Uia`, section 3 | 1 per batch of items, plus 1 for their ranges |
| 35, web and Word documents | site 34's; a list's count: `FirstChildren::Uia(walker Control, most 1)` reading `SetSize` | 1 |
| 36, status bar searches | LibreOffice `Subtree::Raw(depth 5, enter five roles, pause.at: status bar)`; VS Code `Subtree::Raw(Breadth, pause.at: status bar or its id)`; Explorer, Notepad, Calculator `FirstChildren::Uia(walker Where(..), most 1)`; Mail `UiaFind::First`; texts `Subtree::Raw(depth 1 or 2)` | 1 |
| 37, ancestor searches | each an `Ancestors::Raw` with its stop; Total Commander's second walk from the first's last node in one batch; neighbour rules as at 31 | 1, plus 1 per false candidate |
| 38, fixed relation paths | `PathFrom::Raw` | 1 |
| 39, children until a condition | `Subtree::Raw(depth 1, pause.at: keyboard focus)`; Excel's drop-down `Siblings::Raw(Back)` over plain windows, from a `Subject<CoreRef<PlainWindow>>` | 1 |

Sites above one round trip, and why: 4 (names after the sibling rules, next names after the names, texts after both), 5 (object speech of the chosen nodes), 6 and 14 to 17 (Core judges each object before it chooses the next question), 12 (a root that is not content), 9 (comparisons with the groupbox's own name), 10 (an action is not a read), 18 and 24 (a count sets an index or a bound), 19 (a list longer than one part), 31 and 37 (a neighbour rule failed), 34 (the range decides acceptance).

The first build carried: the typed references (`crates/deterministic/verbatim-protocol/src/peer/reference.rs`); `PathFrom::Raw` with the five `StepMove`s; `Ancestors::Raw` with `UpBy::Parent` and `UpBy::Container`; `Subtree::Raw` and `Subtree::Uia` with walker `Raw`, with `Resume::Tree` and `Resume::UiaTree`; `UiaControllerFor`. Each deferred part, its sites, its roadmap items and its section here:

| Deferred | Sites | Roadmap items | Section |
| --- | --- | --- | --- |
| Core's walk of the simple tree, which needs no new kind, and the facts it judges by | 6, 12, 14 to 17, 19 | `docs/roadmap/review.md`: `toggleSimpleReviewMode`, `reviewMode_next`, the four `navigatorObject_` moves, the in-flow moves; `docs/roadmap/windows-builtins.md`: read the active window; `docs/roadmap/ime.md`: `event_show` on `MSCandUI21` | 1.6 |
| `Siblings`, `FirstChildren` | 18, 19, 24, 25, 32, 35, 36, 39 | the items naming those sites | 1.2 |
| `DocumentOrder`, `ChildAt` | 34 | `UIAWebTreeInterceptor` (`docs/roadmap/browse.md`) | 1.5 |
| `UiaNormalize`, `UiaFind`, `UiaWalker::Where`, `UiaCondition` on the wire, `Ancestors::Uia` | 28, 29, 34, 36 | `UIAWebTreeInterceptor`, `UIAWebTextInfo`; the selection in a list the focus controls (`docs/roadmap/focus.md`) | 1.2, 1.5 |
| `Relation::Container`, and the membership walk by `UpBy::Container` | 31 | `event_gainFocus` on browse mode | 1.5 |
| `MsaaRelated` | 9 | `Groupbox` (`docs/roadmap/events-objects.md`) | 1.5 |
| `WalkOrder::Breadth` | 36 | VS Code's module (`docs/roadmap/browse.md`) | 1.2 |
| `Child(i)`, `LabelledBy`, `ActiveChild`, `Flow`, the three IAccessible2 kinds, the Mozilla parent fallback | 18, 32, A2, A5 | LibreOffice's document (`docs/roadmap/office-second-set.md`), `RowWithFakeNavigation` (`docs/roadmap/text.md`), Mozilla, the IAccessible2 items | 1.5 |
| `UiaControllerFor`'s first selected item | Excel (`NVDAObjects/UIA/excel.py` 430) | the Excel item (`docs/roadmap/office-second-set.md`) | today's `Related(FirstSelectedItem)` has no caller; it returns as a UI Automation element-valued property |

## 3. Example

It passes the workspace's lints: no `unwrap`, and `?` only in a function returning a `Result`.

**UI Automation quick navigation** (site 34, `UIAHandler/browseMode.py` 232 to 485), next heading from the caret, one batch:

```rust
fn next_heading(plan: &mut Plan, text: &TextNodeRef, caret_step: StepPlace, root: &CoreRef<UiaNode>, heading: UiaCondition) -> Prepared<WalkAnswer<CoreRef<UiaNode>>> {
    let at = plan.add_child_at(ChildAt {
        subject: Subject::from(text),
        at: Point::Of(caret_step, PointOf::Caret),
        edge: TextEdge::End,
        root: Known::Node(ReaderRef::from(root).into()),
        reads: NodeReads::none(),
    });
    let walker = UiaWalker::Where(UiaCondition::Or(nonempty![heading, UiaCondition::runtime_id_of(root)]));
    // NVDA's goneNextOnce is ChildAt's `past`: one guarded step for each value.
    let walk = |start_past| DocumentOrder::Uia {
        start: Subject::earlier(at.child()),
        walker: walker.clone(),
        way: OrderDirection::Forward { start_past },
        within: Some(Known::Node(ReaderRef::from(root).into())),
        stop: WalkStop { before: Vec::new(), at: None, most: Some(Steps::of::<8>()) },
        reads: NodeReads::always::<QuickNavItem>(),
    };
    let past = plan.add_document_order_if(at.past(), walk(true));
    let within = plan.add_document_order_if(at.not_past(), walk(false));
    past.or(within)
}
// Parsed answer: WalkAnswer<CoreRef<UiaNode>> { nodes: up to 8 candidates, end: WalkEnd::Most },
// from whichever guarded step ran. Core reads each candidate's range (rangeFromChild)
// in one request and judges it; it goes on from the last with a new walk.
```
