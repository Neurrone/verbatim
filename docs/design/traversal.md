# The reader protocol's traversal request: design

This design replaces the walking steps of Core's protocol: `Related`, `Ancestors` and `Descendants` (`crates/verbatim-model/src/peer/batch.rs`). One step, `Traverse`, takes their place. Dickson approved a general traversal request on the condition that the kind of walk is clear, never a choice (Dickson, 2026-12-11). Everything here is for review before it is built (Claude, 2026-12-11).

The audit this design answers lists 39 numbered traversal sites in NVDA, with the relations in its section A and 13 shapes in its section C. It is kept in the session's scratchpad; the site numbers below are its numbers, and the roadmap items cite them.

## Assessment

- **One step, three shapes, one rule to choose.** `Traverse` walks from one start in one of three shapes:
  - `At`: the end of a fixed path of hops;
  - `Line`: a run of nodes one relation apart;
  - `Tree`: a subtree, depth first or breadth first.

  The rule that picks the shape is what NVDA's code repeats, and nothing else. A fixed chain of attributes is an `At`. A loop over one relation (`parent`, `next`, `simpleNext`, `flowsTo`, a tree walker's next) is a `Line`. A recursion or iteration over `children` or `recursiveDescendants` is a `Tree`. No walk fits two of them (section 3).
- **Every read site ports as one request and one round trip.** The sites of section C's shapes S1 to S3 and S5 to S13 each map to one `Traverse`, or to two in one batch where NVDA chains two loops (section 6). S4, an action per node until one succeeds, stays in Core, one round trip per attempt, because an action is not a read. Text reads (`makeTextInfo(...).text`, a range's clipping) stay with the text operations, one batch after the walk.
- **The reader reads what NVDA reads, once.** A node is read only when NVDA reads it, and each property of a node at most once per walk, as NVDA's `NVDAObject` caches its properties for the core cycle (`cachePropertiesByDefault`, `nvda/source/NVDAObjects/__init__.py` 235). The double read of today's `Descendants` goes: today it reads the set at `crates/verbatim-reader-rules-rewrite/src/execute.rs` 1002 and again at 1024 for every answered node. A node that only routes the walk, a path's hop in the raw view, is read for nothing.
- **Every walk is bounded and resumable.** A budget caps the nodes a request reaches. A walk that runs out answers `Paused` with a held reference. A `Continue` with that reference goes on from exactly where it stopped, so a walk's answers are the same in one request or in several.
- **A UI Automation remote program can run it later.** The walk is a pure state machine over one state value. A remote program can run any stretch that stays in one provider, stopping at a window it cannot enter with that state as its resume point. The remote executor is not built here: the dialog walk measured only 3 to 22 ms of round trips out of 403 ms.
- **What it costs.** For the dialog text, the per-node reads fall from about ten to NVDA's two for every node that gives no text (section 8). Size: about 1,250 lines replace about 950 (section 9).

Section 12 holds Dickson's answers of 2026-12-11, the one decision still his (the held `Paused` reference), and the parity differences pending.

## 1. Rulings and inputs

- Dickson, 2026-12-11: a general traversal request replaces the steps. More than one kind is acceptable only if it is clear which to use.
- ADR 0003, "A new command adds no kind of request": `Traverse` is a new kind of step. It is approved as the replacement of three. The held `Paused` reference it adds is put to Dickson (section 12).
- The replay build's amendment (`docs/design/recording.md` on branch `replay`, "The replay build's amendment: an API trait at every boundary"). The readers' decisions run in neutral code, `Platform<A>`, over raw API traits. The walk's interpreter is such neutral code, so it is recorded and replayed by construction. The same amendment leaves "the remote walk of descendants" out, as a speed mechanism to be measured and put to Dickson.
- `CLAUDE.md`, "Design principles": Core decides; the reader executes. Matchers are parsed once at the boundary.
- Memory, "UIA remote programs stay under 10,000 executed instructions": a remote stretch yields at a node boundary before that limit (section 10).

## 2. What the replaced steps take in and give out

Each input and output of the three steps is listed by reading the types in `peer/batch.rs`, the executor in `execute.rs` and `node.rs`, the typed steps in `peer/step.rs` and `peer/plan.rs`, and every user found by grep (section 7). Each one maps to the new form.

| Old input or output | Who relies on it | Maps to |
| --- | --- | --- |
| `Related.relation`: Parent, FirstChild, LastChild, NextSibling, PreviousSibling, ControllerFor, FirstSelectedItem | API matrix rows (`crates/verbatim-api-matrix/src/msaa/step_related.rs`, `common.rs`), reader tests; no Core caller in the rewrite | `Shape::At` with a one-hop `Path` |
| `Related.set`, read of every answer | the same | `Walk.answer` |
| `Ancestors.until: Vec<Known>`, `WalkEnd::Met(i)` | Core's focus line (`machinery/focus.rs` 852, 1342), the completion (`peer/plan.rs` 418) | `Line.until`, `Ended::Met(i)` |
| `Ancestors.depth` and `WalkEnd::PlainFrom` at it | the focus line (`MAX_DEPTH`) | `Line.steps`, `Ended::Steps(window)`; the protocol's own cap is the `Budget` |
| `Ancestors.include_subject` | `completion` (true), the rest (false) | `Line.start`: `Visited` or `Beyond` |
| `Ancestors.verdicts`, `Windows::Cross { verdicts }`, filled as the request is sent (`peer/plan.rs` 233) | Core's provider verdicts | `Walk.verdicts`, and each `Continue`'s `verdicts`, filled the same way as each part is sent |
| `Ancestry.probes`, `Descended.probes` | Core writes them as verdicts | `Walked`'s `probes` |
| `WalkEnd::Top`, `ProcessBoundary`, `ParentFailed`, `Msaa` | the focus line, the completion | `Ended::Exhausted`, and `Ended::Edge`'s variants, unchanged in meaning |
| `Crossing.stops_at_msaa`, the listener's stop | the listener's walk (ADR 0003, "A UI Automation focus read") | unchanged: the run's, read by the interpreter's crossing |
| `Walk.depth` | the dialog walk, the dump | `Tree.depth`, now optional: NVDA's walks have none but site 36's |
| `Walk.view`: Raw or Control | the dialog (Control), the dump (Raw) | `Children::List` gives NVDA's `children`, which in UI Automation is the control view; the dump's raw walk is `View::Uia(UiaView::Raw)` |
| `Walk.matcher`, `prune`, `descend` | the dialog (`descend`) | the visit's rules: `Answer`, `Skip`, `Enter` |
| `Walk.include_subject` | the dialog for a window subject, the dump | `Tree.start`; the dialog's identity check reads the window in a `Read` step before the walk, which names it by `Subject::Result` |
| `Walk.limit` | the dialog, the dump (`MAX_NODES`) | `Budget.answers` |
| `Walk.nodes` | the same | `Budget.reached` |
| `Windows::Raw` | the dump alone | `View::Uia(UiaView::Raw)`: a UI Automation view never changes API |
| `Descended.complete` | nobody: the dialog ignores it, so a dialog past 4,096 nodes gives a cut text | `Ended::Paused`, which Core must handle; the dialog continues |
| `Descendant.parent`, `Descendant.root` | the dialog's and the dump's tree parse | `Answered.under`, counted across a walk's parts; `root` goes, since a walk has one start |
| A subject naming a list (`Subject::Result` of a list) walked per start | no caller in the rewrite (the dialog names a node, an MSAA object or a window; the dump names a window) | refused as malformed |
| `found.holds` for a later step's condition: true when a node was read, or when `Ancestors` met one | batch conditions | the same rule: true when the walk answered a node or met a known one |
| The remote program table's exclusion of the three kinds (`crates/verbatim-reader-windows/src/programs/table.rs` 28) | the fused programs | `Traverse` runs by calls until a measured build adds its row |

## 3. The request

### 3.1 Choosing the shape

| What NVDA's code does | Shape |
| --- | --- |
| Follows a fixed chain of relations to one object, or to the list `controllerFor` names (`self.parent.parent.next.lastChild`, `simpleNext`, `normalizeElement`) | `At` |
| Repeats one relation in a loop or generator: `parent`, `container`, `next`, `previous`, `firstChild`, `lastChild`, their `simple` forms, a tree walker's next or previous, `flowsTo`, `flowsFrom` | `Line` |
| Recurses or iterates over `children`, `recursiveDescendants`, or `simpleFirstChild` with `simpleNext` inside a recursion, or `findAll` and `findFirst` over descendants | `Tree` |

Two forms could otherwise express the same walk, and the parse refuses both:

- a `Line` or `Tree` whose visit has no rules and settles every node `Found` or `End` (that is an `At`);
- a `Then::Read` of a property its visit's `reads` already holds.

A document-order step, NVDA's `nextInFlow` or a UI Automation browse-mode next, is one relation (`Following`, `Preceding`), because NVDA defines it as one step. One step is an `At`; a run of them is a `Line`.

### 3.2 The types

They live in `verbatim_model::peer::traverse`. `Traverse` joins the `steps!` list in `peer/batch.rs` in place of the three.

```rust
/// One walk of the tree from one start, or the rest of one that paused.
Traverse [Condition] {
    /// Which.
    walking: Walking,
} => Walked,

/// A walk begun, or one continued.
pub enum Walking {
    /// A new walk.
    Begin(Box<Walk>),
    /// The rest of a walk that answered `Ended::Paused`, with a new budget.
    Continue {
        /// The paused walk; its reader drops it as it goes on.
        paused: IdRef<Paused>,
        /// What this part may spend.
        budget: Budget,
        /// Core's standing verdicts as this part is sent, filled as
        /// `Walk.verdicts` is (`peer/plan.rs` 233), since a verdict may have
        /// ended or been written since the walk began.
        verdicts: Vec<Verdict>,
    },
}

/// A walk: where it starts, how it moves, what it reads and answers.
pub struct Walk {
    /// One node; a subject that names a list is malformed.
    pub subject: Subject,
    /// The hops from the subject to the start, which route only.
    pub path: Path,
    /// The view every relation of the walk is taken in.
    pub view: View,
    /// The shape.
    pub shape: Shape,
    /// What each answered node holds: read as it is answered, unless
    /// already read.
    pub answer: Vec<PropertyId>,
    /// Core's standing verdicts on the windows the walk may cross.
    pub verdicts: Vec<Verdict>,
    /// What this part may spend.
    pub budget: Budget,
}

/// The hops from the subject to the start, at most `MAX_PATH` (8).
pub struct Path(Vec<Hop>);

/// One relation taken once.
pub enum Hop {
    Parent,
    /// NVDA's `container`: the group box a window root's label belongs
    /// to, else the parent (site A7).
    Container,
    FirstChild,
    LastChild,
    Next,
    Previous,
    /// NVDA's `getChild(index)`, counted from 0.
    Child(u32),
    /// Every node it names: allowed as the path's last hop alone.
    ControllerFor,
    FirstSelectedItem,
    LabelledBy,
    FlowsTo,
    FlowsFrom,
    /// MSAA's `accFocus`.
    ActiveChild,
    /// IAccessible2's `NODE_CHILD_OF`.
    NodeChildOf,
    /// IAccessible2's `EMBEDS`.
    Embeds,
    /// The next node in document order, in the walk's view.
    Following,
    /// The previous node in document order, in the walk's view.
    Preceding,
    /// UI Automation's `NormalizeElement`: the node or its nearest ancestor
    /// in a `View::Uia`.
    Normalize,
    /// UI Automation's `FindFirst(TreeScope_Descendants, condition)`, one
    /// call: the first descendant in the `View::Uia(Where)` condition.
    FindFirst,
    /// UI Automation's `FindAll(TreeScope_Descendants, condition)`, one
    /// call: every descendant in the condition, in tree order. A list, as
    /// `ControllerFor` is: the path's last hop alone, in an `At`.
    FindAll,
}

/// The tree a walk sees.
pub enum View {
    /// NVDA's relations, each in its window's API (site A).
    Raw,
    /// NVDA's simple view, by `presentationType` (site A6): a node is
    /// unavailable, else content, else layout. A layout node is passed
    /// through; an unavailable one is left out with its subtree.
    Simple(Simple),
    /// A UI Automation tree walker's view: UI Automation elements alone, in
    /// no other API.
    Uia(UiaView),
}

/// NVDA's presentation types, each a test of one node, with Core's
/// configuration already applied.
pub struct Simple {
    pub unavailable: Matcher,
    pub content: Matcher,
}

/// A UI Automation walker's condition.
pub enum UiaView {
    Raw,
    Control,
    Content,
    /// The elements that match; the matcher holds only forms a UI
    /// Automation condition can express.
    Where(Matcher),
}

/// The walk's shape.
pub enum Shape {
    /// The path's end, or each node its last hop names.
    At,
    Line(Line),
    Tree(Tree),
}

/// A run of nodes one relation apart.
pub struct Line {
    pub relation: LineRelation,
    pub start: Start,
    /// Known nodes at which the walk stops, by NVDA's equality, before the
    /// node is visited.
    pub until: Vec<Known>,
    /// NVDA's own bound on the run, if it has one.
    pub steps: Option<Steps>,
    pub visit: Visit<LineGo>,
}

pub enum LineRelation {
    Parent,
    Container,
    Sideways {
        direction: Direction,
        /// NVDA's step past the last sibling (site 9).
        jump: Option<Jump>,
    },
    FirstChild,
    LastChild,
    Following { within: Option<Known> },
    Preceding { within: Option<Known> },
    FlowsTo,
    FlowsFrom,
}

pub enum Direction {
    Forward,
    Back,
}

/// Groupbox's `_getNextSkipWindows`: with no sibling, the parent if it
/// matches `parent`, then its sibling the same way if it matches
/// `sibling`, then that one's first (or, going back, last) child.
pub struct Jump {
    pub parent: Matcher,
    pub sibling: Matcher,
}

/// Whether the start is the walk's first node, or only where it starts.
pub enum Start {
    /// The start is visited first. In a `View::Uia`, only if it is in the
    /// view, by NVDA's `isUIAElementInWalker`: one `NormalizeElement` and a
    /// comparison (`UIAHandler/utils.py` 70 to 79).
    Visited,
    /// The first node visited is one relation step from the start.
    Beyond,
    /// `Following` and `Preceding` in a `View::Uia` alone: the start
    /// encloses the text position the walk goes from (site 34's
    /// `goneNextOnce` and `gonePreviousOnce` false,
    /// `UIAHandler/browseMode.py` 352 and 456). `Following` leaves out the
    /// start's subtree. `Preceding` leaves out the start, and each ancestor
    /// it climbs to before it has taken a previous sibling.
    Enclosing,
}

// In a `View::Uia`, a `Line(Parent)` normalizes every node it reaches into
// the view before visiting it, the start included, as site 34's "up" calls
// `normalizeElement` before each item (`UIAHandler/browseMode.py` 267 to
// 286). The UI Automation root element, or a node that normalizes to
// none, ends the walk `Exhausted`.

pub enum Steps {
    /// At most this many nodes.
    Most(NonZeroU32),
    /// As many as the subject's `childCount` (site 24's guard against a
    /// sibling chain that loops).
    ChildCount,
}

/// A subtree.
pub struct Tree {
    /// How a node's children are found.
    pub children: Children,
    pub start: Start,
    pub order: TreeOrder,
    /// Levels below the start, if NVDA bounds them (site 36).
    pub depth: Option<NonZeroU32>,
    pub flag: Option<FlagRule>,
    pub visit: Visit<TreeGo>,
}

pub enum Children {
    /// NVDA's `children`: MSAA's `AccessibleChildren` with its window
    /// rule, UI Automation's cached children (site A1 to A3). Only in
    /// `View::Raw`.
    List,
    /// The first child, then each next sibling, in the walk's view.
    Walked,
}

// UI Automation's `FindAll` and `FindFirst` over descendants are hops
// (`Hop::FindAll`, `Hop::FindFirst`), not a form of `Children`: each is one
// call that answers a flat list or one node, with no level for a visit's
// `Enter`, `Skip`, `Parent` or `Before` to act on. NVDA filters their
// results by the call's condition alone (sites 34 and 36), which is the
// view's.

pub enum TreeOrder {
    Depth,
    Breadth,
}

/// A flag each level of the tree carries, for site 4's
/// `allowFocusedDescendants`: the start's children have `top`, and the
/// children of any other entered node have `children`'s value on it.
pub struct FlagRule {
    pub top: bool,
    pub children: Test,
}

/// What a walk does at each node it visits.
pub struct Visit<G> {
    /// NVDA's unconditional reads of every node visited, read as the node
    /// is reached: in UI Automation, in the hop's cache request.
    pub reads: Vec<PropertyId>,
    /// In order: the first rule that settles decides.
    pub rules: Vec<Rule<G>>,
    /// The verdict when no rule settles.
    pub otherwise: Verdict<G>,
}

pub struct Rule<G> {
    pub when: Test,
    pub then: Then<G>,
}

pub enum Then<G> {
    /// Read these of the node, NVDA's conditional reads, and go on to
    /// the next rule.
    Read(NonEmpty<PropertyId>),
    Settle(Verdict<G>),
}

pub enum Verdict<G> {
    Go(G),
    /// Answer the node and end the walk.
    Found,
    /// End the walk without answering it.
    End,
    /// End the walk with no answer at all (site 4's `None`).
    Abort,
}

pub enum LineGo {
    Answer,
    Pass,
}

pub enum TreeGo {
    /// Answer it and walk its children.
    Answer,
    /// Answer it, not its children.
    AnswerLeaf,
    /// Walk its children; do not answer it.
    Enter,
    /// Neither.
    Skip,
}

/// A test, reading what it tests on first use.
pub enum Test {
    /// The node is there and matches.
    Of(Whom, Matcher),
    /// The two nodes' values of the property are equal, a value absent on
    /// both counting as equal, as Python's `==` on `None`.
    Same(PropertyId, Whom, Whom),
    /// The node is there.
    Exists(Whom),
    /// The level's flag holds: a `Tree` with a `FlagRule` only.
    Flag,
    /// The node is the first the walk visits: a `Line` only.
    First,
    /// At least two.
    All(Vec<Test>),
    /// At least two.
    Any(Vec<Test>),
    Not(Box<Test>),
}

/// Which node a test reads.
pub enum Whom {
    /// The node visited.
    This,
    /// The walk's start, the path's end.
    Start,
    /// The node whose children it is: a `Tree` only.
    Parent,
    /// The node before it in its run: in a `Line`, the one visited before
    /// it (the start, before the first); in a `Tree`, its previous sibling.
    Before(Back),
    /// The node after it in its run: in a `Line`, the next by the relation;
    /// in a `Tree`, its next sibling.
    After,
}

pub enum Back {
    One,
    Two,
}

/// What a part of a walk may spend: made only by `Budget::new`, which
/// refuses 0 and a `reached` above `MAX_NODES`.
pub struct Budget {
    reached: u32,
    answers: Option<NonZeroU32>,
}
```

`Budget.reached` counts every node a relation gives the walk: a node visited, a node passed through in a view, and a node read early as `After`. `Budget.answers` stops the walk once it has answered that many, so Core can take a generator's nodes a few at a time (sites 17 and 34).

The answer:

```rust
/// A traversal's answer.
pub enum Walked {
    /// A rule aborted it: no node is answered.
    Aborted { probes: Vec<Probe> },
    Walked {
        /// The place, counted from the walk's first part, of the first node.
        first: u32,
        nodes: Vec<Answered>,
        end: Ended,
        probes: Vec<Probe>,
    },
}

pub struct Answered {
    pub node: NodeRead,
    /// In a tree, the place of its nearest answered ancestor below the
    /// start, in this part or an earlier one.
    pub under: Option<u32>,
}

pub enum Ended {
    /// The relation, or the subtree, had no more nodes.
    Exhausted,
    /// A rule found its node, the last answered.
    Found,
    /// A rule ended it.
    Stopped,
    /// A `Line` met the known node at this place of its `until`.
    Met(u32),
    /// A `Line` took its `steps`; the window of the last node reached.
    Steps(WindowHandle),
    /// The path's hop at this place found nothing.
    Missed { hop: u8 },
    /// The budget is spent, or the answers wanted are given.
    Paused(IdRef<Paused>),
    /// A window the walk does not read, where Core goes on.
    Edge(Edge),
}

pub enum Edge {
    ProcessBoundary,
    PlainFrom(WindowHandle),
    Msaa(WindowHandle),
    ParentFailed { why: NoAnswer, from: Option<WindowHandle> },
}
```

`Paused` is a new kind of `IdRef`, as `Anchor` and `Baseline` are. The reader keeps the walk's state under it, and drops that state when Core drops the reference or continues it.

**Why a node reference or a token is not enough.** A paused walk is more than the node it stands on:

- the stack of levels above it, each with its flag;
- the records of the siblings its `Before` and `After` tests still read;
- the rest of a `children` list already fetched;
- a simple-view move half done;
- the walk's own rules, counts and places.

A node reference (`IdRef<Node>`) names one object, so a continuation from one would have Core send the walk again. The reader would then fetch the stack, the list and the sibling records again. That makes extra calls and double reads, and in a tree that changed in between, a different result from the walk run in one part. A token (`IdRef<Token>`) is the element of an event's tell, sealed to the read of that event, and also names one object. Reusing either kind for a walk would let a node step name a walk. The new kind costs one marker type, the arena's `Held::Paused` variant and the existing release path.

### 3.3 What the parse refuses

`Batch::new` parses each walk once (`Malformed::Walk`), before any call:

- a subject that names a list;
- `ControllerFor` or `FindAll` anywhere but the path's last hop, and in any shape but `At`;
- `Children::List` outside `View::Raw`; `Normalize`, `FindFirst` and `FindAll` outside `View::Uia`, the last two outside `UiaView::Where`;
- `Start::Enclosing` but for `Following` and `Preceding` in a `View::Uia`;
- a `Tree` with `Children::Walked` and `depth` 1, which is a `Line(Sideways)` after the path's `FirstChild` (site 6's rule);
- `Test::Flag` without a `FlagRule`, `Test::First` outside a `Line`, and `Whom::Parent` outside a `Tree`;
- `All` or `Any` with fewer than two tests;
- a `Then::Read` of a property in its visit's `reads`;
- a `Line` or `Tree` with no rules whose `otherwise` is `Found` or `End`;
- a `UiaView::Where` matcher with a form a UI Automation condition cannot express;
- a `Matcher` on `RuntimeId` in any test, since a known node is met by `until`;
- a path longer than `MAX_PATH`.

Each refusal is a defect in Core's walk, caught by Core's own tests: Core builds a walk only through its typed builders (section 5).

## 4. The interpreter

### 4.1 Where it runs

The interpreter is a pure state machine in `verbatim-reader-rules-rewrite` (logic tier), in a new `walk` module. It never calls: it asks for one thing at a time and is handed the answer.

```rust
/// What the walk needs next.
pub enum Need<N> {
    /// The node one relation from `from`, in the API correction NVDA's
    /// `correctAPIForRelation` makes, with `cache` in UI Automation.
    Hop { from: N, hop: BaseHop, cache: Vec<PropertyId> },
    /// NVDA's `children` of `of`.
    Children { of: N, cache: Vec<PropertyId> },
    /// These properties of `of`.
    Read { of: N, properties: Vec<PropertyId> },
    /// Whether `node` is `known`, by NVDA's equality.
    Same { node: N, known: u32 },
    /// The walk is over, or paused.
    Done(Outcome<N>),
}
```

`BaseHop` is one relation of the raw tree or of a UI Automation walker. The views' relations are built from these by the interpreter, because NVDA builds its simple ones from `parent`, `next` and `firstChild` too (`nvda/source/NVDAObjects/__init__.py` 982 to 1046).

The executor answers each `Need` through the existing `Finder` (`node.rs`): hops with API correction, window crossing, verdicts and probes. After the replay build, that is `Platform<A>` over the API traits. The executor holds no walk logic, so a recorded walk replays by construction.

### 4.2 Its state

One value, `WalkState<N>`, generic over the node type: the reader's `Node<P>` by calls, a remote program's element later.

| State | Holds | Leaves for |
| --- | --- | --- |
| `Routing` | the node reached, the hops left of the path | `Reaching` at the path's end; `Done(Missed)` when a hop finds nothing |
| `Reaching` | the position (a line's last node; a tree's stack of levels, or a breadth queue) and the view's step in progress, with any nodes passed through | `Visiting` with a node; `Done` when there is none; `Paused` when the budget is spent |
| `Visiting` | the node's record, the rule reached; an `After` read here counts against the budget but never pauses | `Reading` for a test's or a rule's read; `Reaching` after `Go`; `Answering`; `Done` after `Found`, `End` or `Abort` |
| `Answering` | the record, the answer set's properties not yet read | `Reaching`, or `Done` after `Found` |
| `Paused` | the whole state, held in the worker's arena under `IdRef<Paused>` | `Reaching` when continued; dropped when released |

A tree's level holds:

- its node's record;
- its flag;
- its cursor: the children list left, or the last child reached;
- the records of the last two siblings visited, which `Before` reads;
- the record of the next sibling read early, which `After` reads, and which the walk visits next without reading it again.

A node's record holds every property read of it in the walk. Each property is read at most once. A test reads lazily, through the existing `Matcher::evaluate` callback, from the record.

### 4.3 Its rules

- A node is reached, then `reads` is read (in UI Automation, from the hop's cache), then `until` is checked (lines only), then the rules run in order.
- `Answer` reads the walk's `answer` set, less what the record holds, then adds the node to the answer with every property its record holds.
- A path's hops in `View::Raw` read nothing. In `View::Simple`, the hops and the walk's moves read `Simple`'s matchers of each node they pass, as NVDA reads `presentationType` (site 14).
- A pause falls only at the points of section 4.4.
- `Abort` drops every answer. Nodes already kept for the answer are released with it.
- A `Line` checks `steps` before each relation step. At the bound, it ends `Steps(window)`, and Core goes on as NVDA does: site 1 jumps to the desktop.

### 4.4 Where a pause falls

The budget counts every node a relation step gives the walk:

- a path's hop;
- each node a move passes or lands on, the nodes a simple-view move passes through included;
- a node taken from a `children` list, counted as the walk takes it, not when the list arrives;
- a node read early as `After`.

A node visited after being read as `After` is not counted again.

A pause may fall at one point only: **just before a relation step taken in `Routing` or `Reaching`, when the count has reached `Budget.reached`, or the answers have reached `Budget.answers`.** That includes the steps inside a simple-view move, whose recursion is held as an explicit stack in the `Reaching` state, so a move through a long run of layout nodes can pause partway.

A step inside `Visiting`, the `After` read, never pauses. It is counted, so a part reaches at most `Budget.reached` plus one node, and the next `Reaching` step pauses. A visit is therefore never split, and no test is held half evaluated.

The check is one comparison at a point both executors share, and the state there is whole. So a walk run in one part and in several reaches the same nodes, in the same order, with the same answers. A remote program yields at the same points: there and nowhere else, for its budget or for its instruction allowance (section 10).

### 4.5 The views' relations

The interpreter builds each view's relations from `BaseHop`s.

- **`View::Raw`.** The base hops themselves.
- **`View::Uia`.** The walker's own calls (`GetParentElement`, `GetFirstChildElement`, `GetLastChildElement`, `GetNextSiblingElement`, `GetPreviousSiblingElement`, `NormalizeElement`) with the view's condition, one call each, as NVDA's walkers make them. `FindFirst` and `FindAll` are single calls with the same condition.
- **`View::Simple`.** NVDA's own rules (`nvda/source/NVDAObjects/__init__.py` 982 to 1046), each node's type read as it is passed:
  - Parent climbs raw parents until one is content.
  - Next and previous follow `_findSimpleNext`:
    - a content sibling is the answer;
    - a layout sibling is entered, from its first or last child;
    - an unavailable sibling is passed with its subtree;
    - with no sibling left, it climbs parents that are not content and goes on with their siblings, stopping at a content parent.
  - First and last child take the raw first or last child: content is the answer; layout is entered; unavailable is passed.
- **`Following` in any view.** The view's first child; else its next sibling; else the view's parent, repeatedly, until one has a next sibling. That is site 16's `nextInFlow` and site 34's next. A climb that reaches `within` ends the walk `Exhausted` without visiting it.
- **`Preceding` in any view.** The view's previous sibling, then its last child repeatedly, to the deepest; else the view's parent. That is site 16's `previousInFlow`. For site 34 it is NVDA's previous with its one-level quirk fixed, a pending parity difference (section 12). `within` ends it as for `Following`.

### 4.6 What the simple view reads

`presentationType` (`nvda/source/NVDAObjects/__init__.py` 909 to 980) reads, in order, the facts below. Each becomes a property the reader reads in its property table (`values.rs`), or a `Matcher` form, so that Core writes `Simple`'s two matchers with no read the walk cannot make:

| NVDA's input | How the walk reads it |
| --- | --- |
| states (INVISIBLE gives unavailable), role | `States`, `Role` |
| `landmark`; the `reportLandmarks`, `reportTables` and `reportTableCellCoords` settings | a `Landmark` property, added with the simple view; Core writes the settings into the matchers as constants |
| `roleText` | a `RoleText` property, added with the simple view: a web object's role description, IA2's `roledescription` attribute (`nvda/source/NVDAObjects/IAccessible/ia2Web.py` 194), MSHTML's `aria-roledescription` (`MSHTML.py` 1128) or UI Automation's aria `roledescription` (`nvda/source/NVDAObjects/UIA/web.py` 410), and none elsewhere (`nvda/source/NVDAObjects/__init__.py` 503) |
| a static text's whole text, `makeTextInfo(POSITION_ALL).text`, empty or white space | a `StoryBlank` property, which the reader computes by NVDA's `TextInfo` choice for the object (below) |
| name and description, each counted as none when only white space (#15324) | a `Matcher::Blank(PropertyId)` form: absent, empty, or white space alone, Python's `not x or x.isspace()` |
| `WindowRoot`'s override (`nvda/source/NVDAObjects/IAccessible/__init__.py` 2317 to 2323): unavailable when invisible, else layout unless the window has `WS_SYSMENU` | a `WindowRoot` property (MSAA, `OBJID_WINDOW` and child 0 with the window role, read as `Finder::is_window_object` reads it now), with the existing `SystemMenu`, read from Windows with no call into the application |
| UI Automation's override (`nvda/source/NVDAObjects/UIA/__init__.py` 2121 to 2127): layout unless both content and control element | the existing `IsContent` |
| the overrides of MSHTML, Mozilla, Office and NVDA's own windows | added by the item that ports each of those classes, as Core's matcher terms |

`StoryBlank` follows NVDA's `TextInfo` choice, read by the reader with no call Core asks for separately:

- an IA2 object with `IAccessibleText`: its whole text (`IA2TextTextInfo`, `nvda/source/NVDAObjects/IAccessible/__init__.py` 901 to 904);
- a UI Automation element with a text pattern: its document range's text (`nvda/source/NVDAObjects/UIA/__init__.py` 1802 to 1814);
- an edit window's overlay: the window's text, as the classic edit's text reads it;
- otherwise NVDA's `NVDAObjectTextInfo`, whose text is `basicText` (`nvda/source/NVDAObjects/__init__.py` 54 to 70 and 1450 to 1458), from `Name`, `Value` and `Description`.

One case is not exact: NVDA's display model, which UI Automation window elements with the window role use. Verbatim has no display model, so the reader reads `basicText` there. That is listed as a gap of sites 6, 12 and 14 to 17 until the display model is ported. Their exactness rests on these properties, which land with the roadmap item for the simple view (`toggleSimpleReviewMode`, site 14).

### 4.7 The relations that land later

Each is defined here, enough to build from without a new study. They land with the first roadmap item that uses them (section 12).

- **`Container`** (site A7): NVDA's `WindowRoot._get_container` (`nvda/source/NVDAObjects/IAccessible/__init__.py` 2336 to 2341) and `findGroupboxObject` (`nvda/source/IAccessibleHandler/__init__.py` 1137 to 1164). The executor runs it as one `BaseHop` in `Finder`, beside `parent`, since it is a relation's definition, as API correction is:
  1. Earlier sibling windows by `GW_HWNDPREV` until none or a self-loop, each window's class, `BS_GROUPBOX` style and visibility read by plain calls.
  2. For a candidate alone, its client object's role and location.
  3. The first candidate whose rectangle contains the subject's wins; else the parent.

  The interpreter's walk logic stays out of it: before the hop, the interpreter reads the subject's `Rect` into its record (once per walk, shared with any test that reads it) and hands the value in the hop.
- **`Child(i)`**: `accChild(i + 1)`, falling back to `children[i]` (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1423 to 1431); UI Automation's `children[i]`.
- **`LabelledBy`**: IA2's `LABELLED_BY` relation, else `accNavigate(NAVRELATION_LABELLED_BY)` (1209 to 1227).
- **`FlowsTo`, `FlowsFrom`**: the IA2 relation's first target (1999 to 2010).
- **`ActiveChild`**: `accFocus` (1744).
- **`NodeChildOf`, `Embeds`**: Mozilla's `NAVRELATION_NODE_CHILD_OF` and `NAVRELATION_EMBEDS` (`nvda/source/NVDAObjects/IAccessible/mozilla.py` 173 to 187, 211 to 232).
- **`Jump`**: site 9's `_getNextSkipWindows` (`nvda/source/NVDAObjects/IAccessible/__init__.py` 2377 to 2387), the matchers testing `Role` of the parent and of its sibling.
- **`TreeOrder::Breadth`**: a queue of levels in place of the stack; `Before` and `After` read siblings within one parent's children, as in depth-first order.
- **`Steps::ChildCount`**: the subject's `ChildCount`, read once before the first step.
- **`Normalize`, `FindFirst`, `FindAll`, `Start::Enclosing`, `View::Simple`, `Following`, `Preceding`**: sections 3.2, 4.5 and 4.6.

## 5. Core's side

`peer/step.rs` drops its `walks!` macro's three steps. It gains three typed builders, one per shape, each of which writes `answer` from its `PropertySet` with identity (`with_identity::<S>()`, as today):

- `At<S>`, answering `Vec<Found<S>>` and its end;
- `LineWalk<S>`, answering `Line<S>` with a `LineEnd`, whose variants are the `Ended` variants a line can give;
- `TreeWalk<S>`, answering `Tree<S>` with a `TreeEnd`.

Each answer's parse refuses an end its shape cannot give, and an `under` in a line. So Core matches only its shape's ends.

A `Paused` end parses into `Paused<S>`. That is a value that cannot be cloned, which a `continue_walk(paused, budget)` consumes. So a walk is continued at most once, and only after it paused. The `Continue` it sends carries Core's verdicts as they stand when it is sent, filled by `with_verdicts` as a new walk's are.

`Paused<S>` also holds the nodes the walk's earlier parts answered. A later part's `Aborted` ends the whole walk with no answer, as NVDA's `None` does, so Core discards the earlier parts' nodes and drops their references, which releases them in the reader. Only a walk that ends otherwise gives Core its nodes, from every part in order.

## 6. Every audit site, mapped

Abbreviations in the table:

- Line Parent from the start visited, until known nodes, stopping at the first match: `Line(Parent, Visited, Found on m)`.
- "reads" is the visit's `reads`; "answer" is the walk's `answer`.
- A property the table names that `PropertyId` lacks today (an IA2 attribute, a table interface's presence, `indexInParent`, a candidate number) is added by the port that needs it. So are a `Matcher` form for a substring and one for an empty width. The traversal only reads `PropertyId`s and tests `Matcher`s.

| Site | Shape | Request |
| --- | --- | --- |
| A1 to A5, the relations | S1 | the reader's `BaseHop`s in `View::Raw`; `Children::List` is A1 to A3's `children` |
| A6, `presentationType` | S8 | `View::Simple`, Core writing its two matchers with the configuration applied |
| A7, `findGroupboxObject` | S7 | the `Container` relation (`Hop::Container`, `LineRelation::Container`) |
| G0, single-hop property reads | S1 | `At`, path of one hop, answer the property |
| 1, focus ancestry | S2 | `Line(Container, Beyond)`, until the old line, `steps: Most(99)`, reads and answer the entered set; `Steps` makes Core take the desktop. NVDA's `safetyCount` counts the focus itself (`nvda/source/api.py` 109 to 124), so it climbs 99 ancestors before the jump |
| 2, focus-entered speech | S2 | site 1's walk; the per-class reads (an MSAA node's IA role, its ids, `WS_SYSMENU`; a status bar's value) are `Then::Read` rules on their conditions |
| 3, IAccessible focus acceptance | S3 | `Line(Parent, Visited)`, reads `States`, `Found` on `HasState(Focused)`, else `Pass` |
| 4, dialog text | S5, S6 | `Tree(List, Beyond, Depth)`, flag `top: true`, `children: Not(is a dialog)`; reads `States`, `Role`; rules in NVDA's order: invisible or unavailable, `Skip`; a container role, `Enter`; `Not(Flag)` and focused, `Abort`; not static text, label, link or read-only single-line edit, `Skip`; `Before(One)` a grouping, `Skip`; `Before(One)` a graphic and `Before(Two)` a grouping, `Skip`; a non-empty name, `After` of no listed role, and `Same(Name, This, After)`, `Skip`; otherwise `AnswerLeaf`; answer the name alone. The next step of the same batch reads each answered node's whole text, from `Subject::Result` of the walk, with NVDA's fallback to `basicText` when that text is empty, or white space for a `TextInfo` other than `NVDAObjectTextInfo` (`behaviors.py` 172 to 181). So value and description are read only where NVDA's `basicText` reads them. That needs the text operations' whole-text step to take a list subject, which the text design adds; until then Core reads `basicText` for every kept node, as `dialog.rs` does now |
| 5, IAccessible alert | S6, S10, S11 | `At` reading `ChildCount`; membership in the focus line is Core's own line; then `Tree(List, Beyond, Depth)`, reads `States`; `Of(Start, a description)` and not focusable, `Enter`; focusable, `Answer`; heading, list or list item, `Answer`; static text with `Of(Parent, Role Paragraph)`, `Answer`; otherwise `Enter` |
| 6, notification bar | S8 | `Line(Sideways Forward, Visited)` in `View::Simple` after the path `FirstChild`; `Answer` when not static text; `event_show` is an `At`, path `FirstChild`, reading the class |
| 7, status bar | S3, S5 | from a hit-test's node, `Line(Parent, Visited)`, `Found` on the status bar role; its text is a `Tree(List, Beyond, Depth, depth 1)` answering name and value |
| 8, mouse and screen explorer | S3 | `Line(Parent, Visited)`, `Answer` while transparent to the mouse (Core's matcher of role and class), `Found` at the first that is not, so the last skipped child is in the answer; Mozilla's hit-test, `Found` on not static text |
| 9, group box description | S7 | `Line(Sideways Forward, Beyond)`, `jump: { parent: Role Window, sibling: Role Window }`; `First`, `Same(Name, This, Start)` and a graphic, `Pass`, the name read before the role as NVDA's `next.name == self.name and next.role == GRAPHIC` reads them (`nvda/source/NVDAObjects/IAccessible/__init__.py` 2389 to 2391); static text, `Exists(After)` and `Not(Same(Name, After, This))`, `Found`; otherwise `End`; answer name |
| 10, review activate | S4 | not a traversal: Core, one action per round trip |
| 11, move to parent tree interceptor | S3 | `Line(Parent, Beyond)`, `Pass` everything, `answers: 1`: Core judges each with its tree-interceptor table and continues, as NVDA's loop asks its own table |
| 12, flat review position, screen position | S3 | `Line(Parent, Beyond)` in `View::Simple`, judged as site 11; `getScreenPosition` is `Line(Parent, Visited)`, `Found` on Core's matcher for a `Window` object |
| 13, menu ancestry check | S11 | `Line(Parent, Visited)` until the last focus, nothing read; `Met(0)` or not |
| 14, simple relations | S8 | `View::Simple` with `At`'s hops |
| 15, navigator moves | S1 | `At`, one hop in `View::Raw` or `View::Simple`, answer the object speech set |
| 16, next and previous in flow | S8, S9 | `At`, path `Following` (or `Preceding`) in `View::Simple` |
| 17, say all by objects | S9 | `Tree(Walked, Visited, Depth)` in `View::Simple`, `otherwise: Answer`, `answers` as speech wants them, then `Continue` |
| 18, fake table navigation | S7 | `Line(Sideways, Beyond)` from the cell, reads `Rect`, `Found` when its width is not 0, else `Pass`; a column by number is `At` reading `ChildCount`, then `At` with `Child(i)`; first and last row are `At`, `Parent` then `FirstChild` or `LastChild` |
| 19, candidate lists | S7 | two `Line`s in one batch, `Sideways Back` and `Sideways Forward`, `Beyond`, `Answer` while a visible candidate (class and number), else `End`; Core reverses the first; `mscandui`'s are `At`s and site 4's form over a parent's `children` |
| 20, focusable container | S6 | `Tree(List, Beyond, Depth)`, `Found` on focusable, otherwise `Enter` |
| 21, IA2 table | S3 | `Line(Parent, Beyond)`, `Found` on a table interface; the editor's cell is the same `until` the document root |
| 22, MSAA position fallback | S10 | `At`, path `Parent`, reading `ChildCount` |
| 23, tree view item count | S10 | `At` reading `ChildCount` |
| 24, Qt active child | S7 | `Line(Sideways Forward, Visited)` after the path `FirstChild`, `steps: ChildCount`, `Found` on focused or selected; `_containedWidget` and the table cell are `At`s |
| 25, Office symbol list | S7, S10 | `Line(Sideways Forward, Beyond)`, `Found` on static text with no keyboard shortcut, answer name; the toolbar's count is an `At` |
| 26, Mozilla overlay choice | S3 | `At`, path `Parent`, for the row's table; for an outline item, `Line(Parent, Beyond)`, `Found` on the first not a Mozilla outline item; the explorer and logon cases are `At`s |
| 27, math | S5 | `Tree(List, Beyond, Depth, depth 1)`, `AnswerLeaf` on the IA2 `tag`, else `Skip` |
| 28, UI Automation ancestors by condition | S3, S8, S11 | `At`, path `Normalize` in `View::Uia(Where(...))`, one call as NVDA's; `isDescendantOf` takes the other node's runtime id in the view's condition; `hxmail`'s descendant search is `At`, path `FindFirst` |
| 29, replaced content | S3, S8 | `At` `Normalize`, then `Line(Parent, Visited)` in the same view `until` the root, its aria reads `Then::Read` on a non-empty name; the range's text is a text operation after it |
| 30, text ancestry fields | S13 | `Line(Parent, Visited)` until the document root, answering the control-field set; the clipping is a text operation |
| 31, tree interceptor membership | S3, S11 | `Line(Parent or Container, Visited)` until the root: `Found` on an application role, or a non-edit node with `Of(After, Role ComboBox)`, or a toolbar; WebKit's two parents are `steps: Most(2)` |
| 32, compound documents | S3, S12, S13 | content descendant, `Line(FirstChild, Beyond)`, `Found` on focusable; selection ends, `Line(FlowsTo or FlowsFrom, Beyond)`, `Answer` while selected, else `End`; text infos, `Line(FlowsTo)` until the end object; one move, `At` `FlowsTo`; fields and positions, `Line(Parent)` until the root; an embed, `At` `Child(i)` |
| 33, input composition | S1 | `At`, `Parent` or `Parent, Parent`, reading the class |
| 34, UI Automation quick navigation | S8, S9 | `View::Uia(Where(item or the root))`. With no position: `At`, path `FindAll`, one call as NVDA's (`UIAHandler/browseMode.py` 254 to 265). Up: `Line(Parent, Visited)` from the element at the position's start, normalized before each item and ended at the document root or the UI Automation root (section 3.2, `Start`). Next and previous: first a text operation, in the same batch, finds the element at the position and whether it lies past it (NVDA's range zoom, 287 to 357 and 394 to 463, ported with the text operations); then one of two `Line(Following or Preceding { within: root })` steps, guarded by that answer, runs: `Start::Visited` when the element lies past the position, `Start::Enclosing` when it encloses it. `answers` as the caller wants, then `Continue` |
| 35, web and Word documents | S9, S10 | site 34's walks; a list's count is `At`, path `FirstChild` in `View::Uia(Control)`, reading `SetSize` |
| 36, status bar searches | S6 | LibreOffice, `Tree(List, Visited, Depth, depth 5)`, `Found` on the status bar, `Enter` on its five roles, else `Skip`; VS Code, `Tree(List, Visited, Breadth)`, `Found` on the status bar or an IA2 id holding "statusbar", else `Enter`; Explorer, Notepad and Calculator, `At` `FirstChild` in their `View::Uia(Where(...))`, one walker call each as NVDA's; `hxmail`'s `findFirst` is `At` `FindFirst`; the status bar texts are `Tree`s of depth 1 or 2 |
| 37, ancestor searches | S3 | each a `Line(Parent)` with its rule: `Found` on a toolbar; while `Of(After, layout)` and the automation id; `steps: Most(4)` to a popup menu; Total Commander's two walks are two steps of one batch, the second from `Subject::Result` of the first; the drop-down anchor is an `At`, `Previous` |
| 38, fixed relation paths | S1 | `At` with the path, up to `MAX_PATH` hops |
| 39, children until a condition | S5, S7 | `Tree(List, Beyond, Depth, depth 1)`, `Found` on keyboard focus, else `Skip`; MMC and Word, depth 1 answers; Excel's drop-down, `Line(Sideways Back)` over plain windows, `Found` on its class and thread |

S10, a count, is a property read: NVDA's `childCount` is one call in each API (`accChildCount`, the cached children's length, a tree view's message), so it is `PropertyId::ChildCount` read by an `At`, not a walk that counts.

### 6.1 The built dialog text against site 4

`crates/verbatim-core-rewrite/src/features/announcement/dialog.rs` gathers the text in Core from the whole tree. Its rules match NVDA's, by this check:

- the skip of an invisible or unavailable child;
- the containers it enters;
- the flag as `!is_dialog(role)`, so a focused node inside a nested dialog aborts;
- the abort carried up through every level (`gathered(...)?`);
- the previous-sibling rules, over every child, the invisible included, as NVDA's `children[index - 1]`;
- the next-sibling label rule;
- the basic-text fallback.

The roadmap's line for site 4 (`docs/roadmap/product.md` 524) says "a focused node in a nested non-dialog container". NVDA aborts in a nested dialog (`getDialogText(child, not isinstance(child, Dialog))`), as the code does. The roadmap's wording is wrong.

Where it departs:

- It reads more than NVDA, and its result is the same. The walk reads all five properties of every node, twice. It also reads past an abort, since the reader walks the whole tree before Core finds the focused node. Site 4's walk above reads `States` and `Role` of every node, the name only of a text node past the sibling rules, and the next sibling's name only when the rule asks. It stops reading at the abort.
- It ignores `Descended.complete`, so a dialog past 4,096 nodes gives a cut text. `Continue` removes that.
- It lacks the label role and NVDA's option pane, panel, paragraph, section and text frame, as its own TODO says. It also reads basic text where NVDA reads the whole text. Both stay with the dialog's roadmap item.

## 7. Every caller of the old steps, mapped

These were found by grep over `crates/` for `Related`, `Ancestors`, `Descendants`, `Op::` and `OpKind::` of each, outside the pre-rewrite crates (`verbatim-core`, `verbatim-outpost`, `verbatim-uia-rops`, the old `crates/verbatim-model/src/batch.rs` protocol, mockapp's tests of it), which this design does not touch.

| Caller | Old step | New form |
| --- | --- | --- |
| `peer/plan.rs` 375, `of_event`, through `Cx::read_event` from `machinery/focus.rs` 852 | `Ancestors`, `include_subject: false`, `until` the held line, `MAX_DEPTH` | `Read` and `LineWalk(Parent, Beyond)`, `until` the held line, `steps: Most(100)` (site 1); `Container` once the `WindowRoot` item ports site A7 |
| `machinery/what.rs` 619, `read_event::<ControlRead, ()>(.., Vec::new(), 0)` | an `Ancestors` of depth 0 that reads nothing | a `Read` alone: `read_event` takes the line's walk as an option |
| `peer/plan.rs` 418, `completion`, from `machinery/focus.rs` 875 | `Ancestors` from the MSAA window, `include_subject: true` | `LineWalk(Parent, Visited)` from the window, the same `until`, the steps left |
| `machinery/focus.rs` 1119, `focused_above` | `Ancestors` to the top, reading states of all | `LineWalk(Parent, Beyond)`, reads `States`, `Found` on focused: it stops at the first, as site 3 does |
| `machinery/focus.rs` 1342, `read_and_commit` | `Read` and `Ancestors` | as `of_event` |
| `features/announcement/dialog.rs` 52, `walk`, from `machinery/focus.rs` 1456 | `Descendants`, control view, `descend` on containers, `include_subject` for a window | site 4's `TreeWalk`; for a window subject, a `Read` of the window with its node, then the walk from `Subject::Result` of it; `dialog::text` takes the flat answer and no longer handles the abort, which the walk answers as `Aborted` |
| `machinery/dump.rs` 267, the tree dump | `Descendants`, raw, `Windows::Raw`, `MAX_NODES` | `TreeWalk(Walked, Visited, Depth)` in `View::Uia(UiaView::Raw)`, `otherwise: Answer`; a `Paused` end is written as a cut dump, as `complete: false` is now |
| `peer/plan.rs` 233, `with_verdicts` | fills `Ancestors.verdicts` and `Windows::Cross` | fills `Walk.verdicts` |
| `crates/verbatim-api-matrix/src/msaa/step_related.rs`, `msaa/step_ancestors.rs`, `uia/step_ancestors.rs`, `common.rs`, `contract/mod.rs` | the matrix's step rows | one row per shape and relation, each its own test |
| `crates/verbatim-reader-windows/src/programs/mod.rs` 338 and `table.rs` 28, `programs/tests.rs` 129 | the kinds no program runs | `OpKind::Traverse` |
| `crates/verbatim-outpost-logic/src/watch.rs` 91 and its seam test | the old protocol's `Op` | not touched |
| `execute.rs` 589 to 660, 875 to 1111; `node.rs` 714 to 866 (`related`, `msaa_related`), 1077 to 1216 (`ancestors`, `until`, `met`) | the executor | the interpreter, with `Finder`'s `parent`, `in_window`, `in_its_window`, `descends`, `same` and the window rules kept as the executor of its `Need`s; `related`'s and `ancestors`' loops go |
| `execute/steps_tests.rs`, `calls_tests.rs`, `reads_tests.rs`, `core-rewrite`'s `tests.rs` 617 and 624 and the behaviour tests naming "Ancestors" and "Descendants" | tests | rewritten against `Traverse`, each first run against the old step where it covers old behaviour (section 11) |

What else relied on the old steps, each with its test before the deletion:

- `WalkEnd`'s six ends, by the focus line and the completion. A test of each end through the focus job passes on the old step and then on the new.
- `found.holds`, by batch conditions. A test of a guarded step after a walk that met a known node, and after one that answered none.
- The listener's stop at an MSAA window. The completion tests in `tests/msaa.rs` keep their names and expectations.
- The verdicts and probes. The probe test of `tests/msaa.rs` 642.

## 8. Cost

The dialog walk counts property reads by MSAA, where each is one call. NVDA's counts are from site 4's code, with its per-cycle property cache.

In UI Automation the count is of calls, and both sides carry a cache:

- **NVDA.** Every element it fetches carries its base cache request (`nvda/source/UIAHandler/__init__.py` 61 to 74, 551 to 554), so name, control type (its role), class name, automation id, process, framework, provider description, the content and control flags, the localized control type, keyboard focus and the text pattern come with the fetch at no further call. `children` is one `BuildUpdatedCache` of the children with that request. States are not in it: NVDA reads the properties they come from live, one call each.
- **This design.** `reads` (here `States` and `Role`, with every UI Automation property they come from) rides the hop's or the children list's cache request. A conditional read is one refresh call per `Then::Read`, and a test's read of a property not cached is one call, as NVDA's live reads are.

So for a UI Automation dialog the design makes NVDA's one call per container and no call per child for role and states, where NVDA makes its live state reads. The name, which NVDA has cached and the design reads only for a text node past the sibling rules, costs the design one call per such node. Neither is a read NVDA does not make.

| A child of the dialog | NVDA | Today | This design |
| --- | --- | --- | --- |
| invisible or unavailable | 2 (states, role) | 10 (five properties, twice) | 2 |
| a container | 2, and its `children` | 10, and its children | 2, and its `children` |
| any other control that gives no text | 2 | 10 | 2 |
| a text node skipped by a sibling rule | 2 to 4 (its name; the next sibling's name) | 10 | 2 to 4 |
| a text node kept | 3 to 4, and its whole text (for `NVDAObjectTextInfo`, `basicText`: value and description beside the name) | 10 | 3 to 4, and the batch's whole-text step, which reads value and description only where `basicText` does |

For a dialog of 30 children, of which three are containers and five are kept text, that is about 75 reads for NVDA and for this design, against about 300 today, in one round trip each. It also stops at an abort where today's walk reads on to the end.

Calls beside reads:

- NVDA's `children` is one call per container: `AccessibleChildren`, or one `BuildUpdatedCache` of the children. `Children::List` makes the same.
- Today's control-view walk makes one walker call per child. `Children::List` replaces it for the dialog.

The focus line costs what it does today, with `Container` adding NVDA's window-level calls for a window root once A7 is ported. `focused_above` stops at the first focused ancestor where today's reads to the top.

No mechanism is added for speed. The remote executor (section 10) is the one candidate, and it waits for a measurement that shows round trips matter.

## 9. Size

| Part | Today (lines) | This design (estimated) |
| --- | --- | --- |
| The protocol's walk types (`peer/batch.rs`, `peer/step.rs`) | about 330 | about 420: the request, the answer and three typed builders |
| The executor's walks (`execute.rs` 589 to 660, 875 to 1111, `node.rs` 714 to 866, 1077 to 1216) | about 620 | about 230: the `Need` executor over `Finder` |
| The interpreter | none | about 600 |
| Total | about 950 | about 1,250 |

NVDA's lines for the same behaviour are its relations and the walks ported now:

- `simple*`, 982 to 1046;
- `getDialogText`, 92 to 187;
- `setFocusObject`'s loop, `api.py` 80 to 160;
- `shouldAllowIAccessibleFocusEvent`, 874 to 892;
- the IAccessible and UI Automation relations, about 330.

That is about 590 lines. The figure is for the report, not a gate. The interpreter serves the 39 sites with no further walk code; each port adds only its request.

## 10. The remote executor, later

The design makes a remote program possible. It does not build one.

- **The state across APIs.** `WalkState<N>` is generic over the reader's node, `Node<P>`, which is already one type over both APIs (`Object::Uia` or `Object::Msaa`). So a state by calls holds levels of either API, mixed. A program is handed a stretch: the frontier, the position and the levels above it back to the first level that is not a UI Automation element of the same provider. The reader keeps the levels above that. When the program would climb past the stretch's top level, or reach a node it was not handed, it stops and returns the stretch's levels, and the reader splices them back under the levels it kept. Elements cross into and out of a program as the program's element handles, and are converted to `Node<P>` at the hand-off, as a remote program's answers are today.
- **What a program returns.** The records answered, the stretch's new levels, the count and answers spent, and why it stopped: done, paused, the stretch's edge, an element that is another window's root, a property its program cannot compute, or its instruction allowance.
- **The stop at a window.** An element whose `NativeWindowHandle` differs from its window's is another window's root. The program stops there, unless the table of windows the reader has already decided in this walk says UI Automation. The program does not count that frontier element: the stop falls before the relation step that would take it, a pause point of section 4.4. The reader then takes the step itself, counting the element as the walk by calls does, and decides the window's API by calls (hung, class, Core's verdict, a probe), as `Finder::in_window` does. Then:
  - if the window is UI Automation's, the reader adds it to the table and runs the program again from the state after that step;
  - otherwise, it runs the interpreter by calls until the state leaves that window, and hands the state back to a new program.
- **Why the results are equal.** Both executors run the same transition rules over the same state, count the same nodes, and stop only at section 4.4's points. So the nodes, their order and where a pause falls are the same. The proof is a test: each recorded walk replayed by calls and by the remote executor gives equal answers.
- **The instruction limit.** The program checks its count at each of section 4.4's points, and yields there while under 10,000 executed instructions.

## 11. Tests

From the rewrite's "Three kinds of test" (`docs/design/rewrite/design.md`):

- **Unit tests of the interpreter.** These are logic, so they need no recording. One test per shape, per verdict, per `Whom`, per end, and for the flag. One for a pause at every state boundary, and the continued answer equal to the walk run in one part. One for each parse refusal. Each is shown failing on a broken interpreter first, such as one that reads a record twice or pauses mid-visit.
- **Replay.** The recordings that cover the focus line, the completion and a dialog's text replay through `Traverse` with unchanged speech. Their snapshots of calls show the dialog's reads falling.
- **The API matrix.** One row per `BaseHop` and per `Children` form in each API, replacing the `Related` and `Ancestors` rows.
- **End to end.** The dialog and focus scenarios run unchanged.
- **Before the deletions.** Each relied-on behaviour of section 7 has a test that passes on the old step before the old step goes.

## 12. Decisions for Dickson

Dickson answered three questions on 2026-12-11; one remains.

1. **The held `Paused` reference.** A walk that pauses keeps its state in the reader under a new kind of `IdRef`, as `Anchor` and `Baseline` are kept. Under "Who decides" item 4, a new kind of reply reference is his. He asked why an existing node reference or token is not enough. The answer is in section 3.2, after `Ended`: a paused walk is a stack of levels, sibling records, a children list and a half-done move, and continuing from one node would re-fetch and re-read them, and could give a different result from the walk run in one part. Still pending.
2. **`Container` in the focus line: yes (Dickson, 2026-12-11).** NVDA climbs by `container`, which for a window root first searches for a group box (site A7). The `WindowRoot` roadmap item ports A7 (section 4.7) and switches the focus line from `parent` to it.
3. **The first build carries only what today's callers and site 4 need: yes (Dickson, 2026-12-11), provided each deferred shape can be built from the roadmap and this design with no new study.** The first build carries:
   - the three shapes, the rules, the budget and `Continue`;
   - `View::Raw` and `View::Uia`;
   - `Parent`, `FirstChild`, `LastChild`, `Next`, `Previous`, `ControllerFor`, `FirstSelectedItem` and `Children::List`.

   The table below names each deferred variant, the sites that need it, the roadmap items that point at those sites, and this design's section that defines it. Each item was read for its walk's detail. The one item that did not point at its site, VS Code's application module (`docs/roadmap/browse.md`, "Application module `code`"), now does.
4. **Site 34's one-level quirk is fixed: yes (Dickson, 2026-12-11)**, recorded as a pending parity difference below.

| Deferred variant | Sites | Roadmap items | Defined in |
| --- | --- | --- | --- |
| `View::Simple`, with `Landmark`, `RoleText`, `StoryBlank`, `WindowRoot` and `Matcher::Blank` | 6, 12, 14 to 17, 19 | `docs/roadmap/product.md`: `toggleSimpleReviewMode`, `reviewMode_next`, the four `navigatorObject_` moves, the two in-flow moves; `docs/roadmap/extensions.md`: read the active window; `docs/roadmap/configurability.md`: `event_show` on `MSCandUI21` | 3.2, 4.5, 4.6 |
| `Following`, `Preceding` | 16, 34 | the in-flow moves; `UIAWebTreeInterceptor` (`docs/roadmap/browse.md`) | 4.5 |
| `Normalize`, `FindFirst`, `FindAll`, `Start::Enclosing`, a `Line(Parent)`'s normalizing in `View::Uia` | 28, 29, 34, 36 | `UIAWebTreeInterceptor`, `UIAWebTextInfo` (`docs/roadmap/browse.md`); the selection in a list the focus controls (`docs/roadmap/product.md`); the Mail module's `findFirst` (sites 28 and 36) has no roadmap item | 3.2, 4.5, section 6's rows |
| `Container` | 1, 31 | `WindowRoot` (`docs/roadmap/product.md`); focus speech (`docs/roadmap/skeleton.md`); `event_gainFocus` on browse mode (`docs/roadmap/browse.md`) | 4.7 |
| `Jump` | 9 | `Groupbox` (`docs/roadmap/product.md`) | 3.2, 4.7 |
| `TreeOrder::Breadth` | 36 | VS Code's application module (`docs/roadmap/browse.md`) | 3.2, 4.7 |
| `Steps::ChildCount` | 24 | Qt (`docs/roadmap/extensions.md`) | 3.2, 4.7 |
| `FlowsTo`, `FlowsFrom`, `Child(i)` | 18, 32 | LibreOffice's document (`docs/roadmap/office.md`); `RowWithFakeNavigation` (`docs/roadmap/product.md`) | 4.7 |
| `LabelledBy`, `ActiveChild`, `NodeChildOf`, `Embeds` | the relations of A2 and A5 | Mozilla (`docs/roadmap/browse.md`) and the items of the classes that read them | 4.7 |

Parity, pending his approval:

- **Site 34's previous.** NVDA's `getDeepestLastChildUIAElementInWalker` (`UIAHandler/utils.py` 81 to 95) returns inside its loop, so it descends one level. `Preceding` descends to the deepest last child, as site 16's `previousInFlow` does, and as Dickson ruled (2026-12-11). The parity ledger records the difference as pending until he approves the entry.
- **Site 5's parent.** NVDA reads `child.parent.role` for a static text, which is a hop. `Whom::Parent` is the node whose children are walked. They differ only where an MSAA object's `accParent` is not the object it was listed under.
- **Site 36's seen set.** VS Code's breadth-first search skips an object it has seen. The walk does not compare nodes, and the budget bounds a tree that repeats one. The results differ only in a tree that lists an object twice.
- **The display model.** NVDA's simple view reads the whole text of a UI Automation window element with the window role through its display model, which Verbatim does not have. The reader reads its basic text there (section 4.6).

## 13. The tables

### Facts added or changed

| Fact | Owner | Writers | Readers |
| --- | --- | --- | --- |
| A paused walk's state | the reader's worker, in its arena under `IdRef<Paused>` | the interpreter, as it pauses | the interpreter, as it continues; nobody else |
| A node's record within a walk | the walk's state | the interpreter, once per property | the walk's tests and its answer |
| The answer's places (`first`, `under`) | the walk's state, counted across parts | the interpreter | Core's parse |
| The `Paused<S>` value | the Core job that asked | Core's parse | that job, which consumes it |
| Core's verdicts and the walk's probes | Core, unchanged | Core; the reader reports probes | the walk, as today; a continued walk judges the verdicts its `Continue` carries, never those its first part was sent |

No fact is held twice. A record lives only in the walk's state. Core holds only a reference to the paused state, never its contents. A grep of the design's types shows no record type outside `walk`.

### Decisions made outside Core's running job

| Decision | Made by | Facts it depends on | Does it see them, in order? |
| --- | --- | --- | --- |
| A rule's verdict at a node | the reader's interpreter | the node's and its neighbours' properties read in this walk; the flag | yes: it reads them itself, in the walk's order |
| `Met` against `until` | the reader | Core's line as sent | it sees Core's line as of the request. Core judges the end against its line at its turn (`held.held.met`), and reads again if a commit replaced it, as today |
| Where a pause falls | the reader | the budget Core sent | yes |
| A crossed window's API | the reader | hung state, class, Core's verdicts, a probe | as today (`api_of`) |

No decision a reader makes from its own earlier read guesses at a fact Core owns. The rules judge only what the walk read.

### Mechanisms added for speed

None. `reads` in the hop's cache request is NVDA's own base cache request (`UIAHandler/__init__.py` 545 to 555) applied to the walk's unconditional reads. The remote executor is the one candidate, and it waits for a measurement.

### Lifecycle states added and removed

- Added: the paused walk, held between requests.
- Removed: none. The `complete` flag and `include_subject` go, and no waiting state, timer or message is added.

### States: invalid values each new type can hold

| Type | Invalid value it can hold | Why a type does not remove it |
| --- | --- | --- |
| `Walk` | a list subject; a misplaced `ControllerFor` or `Normalize`; `Children::List` in a non-raw view | removing them by type would need one walk type per view and hop position, many more types for checks the parse makes once |
| `Test` | `Flag`, `First` or `Whom::Parent` in a shape that has no such node; `All` or `Any` of one | `Visit<G>` is generic per shape, but a per-shape `Test` would double the type. The parse refuses each |
| `Then::Read` | a property already in `reads` | it is a cross-field rule, so the parse refuses it |
| `UiaView::Where` | a matcher form UI Automation cannot express | `Matcher` is the one node test, so the parse refuses it |
| `Budget` | none: private fields, `Budget::new` refuses 0 and more than `MAX_NODES` | |
| `Back`, `Start`, `Direction`, `Steps` | none | |
| `Walked` on the wire | an end its shape cannot give; `under` in a line | the wire type is shared, and Core's per-shape parse refuses both |
| `Start` | `Enclosing` outside `Following` and `Preceding` in a `View::Uia` | one `Start` serves both shapes; the parse refuses it |
| `Hop` | `FindAll` or `ControllerFor` before the path's end; `FindFirst`, `FindAll` or `Normalize` outside their view | as for `Walk`: the parse refuses them |
| `Tree` | `Children::Walked` with `depth` 1, the same walk as a `Line(Sideways)` | the parse refuses it |

### Order

| Rule | Kept by |
| --- | --- |
| A walk is continued only after it paused, at most once | `Paused<S>`: made only by the parse of a `Paused` end, not `Clone`, consumed by `continue_walk`. The reader also removes the state as it continues, so a stale reference is `NotThere` |
| Each property of a node is read at most once per walk | every read goes through the node's record, which holds the read |
| A pause falls only just before a relation step in `Routing` or `Reaching` (section 4.4), never inside a visit | the interpreter checks the budget at that one point; the `After` read in `Visiting` has no check |
| `reads`, then `until`, then the rules in order | the `Visiting` state's sequence, in one function |
| An aborted walk answers no node | `Walked::Aborted` holds no nodes |

### Threads

| Resource | Used on | Blocked on | Dropped on |
| --- | --- | --- | --- |
| The nodes a paused walk holds (COM objects) | the worker that walked them | that worker, by its calls | that worker's arena, as kept nodes are now: a release goes to a thread allowed to block |
| The interpreter's state | that worker | nothing: it makes no call | that worker |

No thread is added.

### Lifetimes

| Resource | Owner | Until |
| --- | --- | --- |
| A paused walk | the worker's arena | Core drops its reference, continues it, or the worker or the reader ends |
| The nodes answered | the worker's arena, as kept nodes | Core drops their references, as now |
| A walk's records | the walk's state | the request's end, or the paused walk's |

### Failures

| Failure | Becomes |
| --- | --- |
| A hop's call fails, the object gone | the relation gives none: a path's `Missed`, a run's next step, a tree's child left out, as `in_its_window` does now |
| A parent read fails | `Edge::ParentFailed`, as today |
| A property read fails | the value's `AppFailure` in the record, absent to a test, as `matches` reads it now |
| A call refused by the gate | the step's refusal, as today |
| A `Continue` of a released or unknown walk | `NotThere`, as for a released node |
| A window gone as it is crossed | left out, as today |

### Test tools

| Tool | Can produce what reality cannot | Cannot produce what reality can |
| --- | --- | --- |
| The scripted API under the unit tests | a tree with a cycle, which only the budget ends; a tree that changes between parts in ways no application does | timing, and changes between a pause and its `Continue`, which recordings of live runs carry |
| Replay over recordings | none: it answers only recorded calls, and a call the log lacks is a miss | a walk's calls that no recording made, which the matrix and the end-to-end runs cover |

## 14. Speech

No sequence's speech changes, except where noted:

- **A dialog of more than 4,096 nodes.** Its description is now its whole text, where today it is cut, as NVDA has no cap.
- **A focus line deeper than 64 ancestors.** NVDA climbs 99 ancestors, its count of 100 including the focus, before it jumps to the desktop; the rewrite stops at `MAX_DEPTH`, 64, and goes on by plain windows. `steps: Most(99)` gives NVDA's line, so such a focus says NVDA's ancestors from 65 to 99 where it said plain windows. No recording holds such a line.
- **The focus line otherwise.** It is unchanged until the `WindowRoot` item switches it to `Container` (section 12).
