# The typed protocol: walk kinds, typed nodes and tells, the listener's fixes, one type per concept

This design replaces the walking steps of Core's protocol (`Related`, `Ancestors`, `Descendants`) with small walk kinds; makes the protocol's invalid values unwritable, nodes and tells typed by their API and source; ports the listener's handling of a `WinEvent` from NVDA; and leaves one type per concept across every crate of the rewrite, the API crates included. Dickson approved its three parts on 2026-12-11; everything else here is for review before it is built (Claude, 2026-12-11).

Site numbers are those of the audit of NVDA's 39 object-tree traversals (sections A1 to A7 for the relations, 1 to 39 for the walks), which the roadmap's items cite. Section 6 lists every site with its kinds and round trips.

## Assessment

- **Duplicate types.** A script lists every struct, enum, trait and type alias in the rewrite's crates (2,274 definitions, `replay` branch for the reader crates, `verbatim-recording` and `verbatim-live`) and groups them by concept (section 2). Fourteen concepts have more than one representation. The worst are: a node's API, written six times (`Backend`, two `Api` enums, two `Object` enums, the tell's `Told`); a UI Automation tree step, written five times (`TreeStep`, the reader's `Walk`, `verbatim_uia::Step`, `shape::Direction`, the remote operations' `NavigationDirection`); `accNavigate`'s direction as an `i32` in the raw trait and an enum in the reader; a text endpoint and unit twice each; the window a focus starts from twice (`WindowOf::Focused` and `Foreground`, unused, against Core's `work::Relation`); and MSAA's "gone, failed, abandoned" twice (`verbatim_ia2::Unanswered` and the raw trait's `Sent`). For each, section 2 names the one type that stays, its crate by tier, and what each copy becomes.
- **The API crates.** The raw API traits take windows, threads, processes, `accNavigate` directions and property ids as bare integers, and an MSAA object type that cannot say whether it is IAccessible2. Section 2.3 types them: a window is a non-zero `WindowHandle`, a direction an enum, and an IAccessible2 object a type of its own that converts into an MSAA object with no call, so an IAccessible2 query cannot be written on a plain MSAA object or a UI Automation element.
- **Walk kinds.** Eleven kinds, each one round trip and each an extension read op (section 4): `PathFrom`, `UiaControllerFor`, `Ia2Related`, `Ancestors`, `Siblings`, `FirstChildren`, `DocumentOrder`, `Flow`, `Subtree`, `UiaFind`, `UiaNormalize`, and `Resume` for a paused `Subtree` or find-all. A test inside the reader looks at one node; every test comparing nodes is Core's, applied to the answer. Which kind a walk uses is read off NVDA's code by one table (section 4.1). 31 of the 39 sites take one round trip whatever the tree's depth; eight take a fixed two to five (section 6).
- **Typed values.** A node reference is an enum by API in which IAccessible2 is a kind of MSAA object (section 3.1); every answer carries it, so Core never guesses an API. A tell is an enum by source whose events carry their own payloads, so a desktop switch without its payload cannot be written. Properties, matchers, text positions, counts and budgets are typed so that the run-time checks `Event::agrees`, `names_its_api`, `within_bounds`' count rules and the matcher's silent kind mismatch go.
- **The listener.** A `WinEvent` tell carries its window, the event's thread and its process; Core reads the window's facts at the drain, as NVDA's `shouldAcceptEvent` does. Every kind NVDA's pump takes is told, so `SetFilters` loses its filters. Calls per built `WinEvent` fall from 68 measured to at most 8 enumerated (section 11). The sequence "focus A, a state change, focus B" in one pump says NVDA's "A, B" where it says "B" today.
- **Decisions.** Two remain for Dickson (section 15); the rest are Claude's, each marked.

## 1. Rulings and inputs

- Dickson, 2026-12-11: the walk kinds as listed in section 4, each one round trip and each an extension read op; `Path` of at most 10 relations, unbuildable over 10; the rule that a test in the reader looks at one node; the first build carries only what today's callers and site 4 need, with every deferred kind complete enough here to build from.
- Dickson, 2026-12-11: typed values from the audit of invalid values; the node reference by API; the IA2 test once per object, carried in every answer; one tell type per source and kind; the stale `Backend` doc corrected.
- Dickson, 2026-12-11: an IAccessible2 object is an MSAA object, so every operation that takes an MSAA node takes an IAccessible2 node, and an IAccessible2-only operation takes only an IAccessible2 node; the same at the API crates.
- Dickson, 2026-12-11: a `WinEvent` tell carries only window, event thread and process, changing ADR 0003's ruling of 2026-11-12 that a tell carries the window facts the acceptance test reads; Core reads them at the drain.
- Dickson, 2026-12-11: `Container` in the focus line, once the `WindowRoot` item ports A7; site 34's previous descends to the deepest last child (a pending parity difference).
- Dickson's scope condition, 2026-12-11: the duplicate-type check covers every crate of the rewrite, the listener and the API crates included, not the old crates (`verbatim-core`, `verbatim-outpost`, `verbatim-listener`), which are being deleted.
- The replay build (`docs/design/recording.md` on branch `replay`, "The replay build's amendment"): the readers' decisions run in neutral code over raw API traits declared once by `api!` in `verbatim-recording`; it is landing now and touches the same reader files (section 12).
- `CLAUDE.md`, "Design principles" and "The principles in code"; `REVIEW.md`, "Reviewing a design" (section 16 holds its tables).

## 2. One type per concept

### 2.1 Method

`tp/types.py` in the session's scratchpad lists every `struct`, `enum`, `trait` and `type` in `verbatim-model`, `verbatim-core-rewrite`, `verbatim-core-shell`, `verbatim-core-shell-logic`, `verbatim-listener-logic-rewrite`, `verbatim-outpost-logic`, `verbatim-outpost-logic-rewrite`, `verbatim-uia`, `verbatim-uia-rops`, `verbatim-ia2`, `verbatim-win32` and `verbatim-process` on main, and `verbatim-reader-rules-rewrite`, `verbatim-reader-windows`, `verbatim-recording` and `verbatim-live` on `replay`. It groups them by eleven concept patterns (API, relation, property, role, state, event kind, object reference, window, process and thread, view and condition, miss and failure) and by names shared across crates. Each group was then read. The rewrite's listener is `verbatim-listener-logic-rewrite` with its Windows half in `verbatim-reader-windows`; `verbatim-outpost-logic` still uses the old `verbatim_model::tell` and is on the old path only.

Tiers (`xtask/src/tiers.rs`): a type that crosses a process boundary or that neutral code and a Windows crate share lives in `verbatim-model` or `verbatim-recording`, both platform-neutral; a type of the raw API calls lives in `verbatim-recording`, which declares the traits; logic-tier types stay in their logic crate.

### 2.2 The duplicates and what stays

| Concept | Copies today | Stays, and where | What each other copy becomes |
| --- | --- | --- | --- |
| The API an object is read through | `Backend` (`verbatim-model/src/tree.rs` 12); `answers::Api` (`verbatim-reader-rules-rewrite/src/answers.rs` 55); `node::Api` and `ApiChoice` (`node.rs` 112, 122); `values::Object<P>` (`values.rs` 59); `event::Object<E>` (`event.rs` 117); the tell's `Told` (`peer/tell.rs` 44); `Identity`'s `Which` (`peer/identity.rs` 36) | `Backend` in `verbatim-model`, as the value of Core's verdict on a window (Uia or Msaa: a window's choice, never IA2, which is per object). One generic enum `ByApi<U, M, W>` in `verbatim-model` for "an object in its API" (section 3.1), with `MsaaKind<A, I>` for IAccessible2 under MSAA | `answers::Api` becomes `Backend`. `node::Api` and `ApiChoice` stay as the reader's decision states (plain, decided, to probe), now `Option<Backend>` and its probe, named `WindowApi`. `values::Object<P>`, `event::Object<E>`, the arena's `HeldObject` and `NodeRef` are each `ByApi` over their own handles. `Which` is derived from `NodeRef`, never stored |
| A UI Automation tree step | `api::uia::TreeStep` (`verbatim-recording`); `platform::Walk` (reader); `verbatim_uia::Step` (`shape/by_id.rs` 39); `shape::Direction` (`verbatim-uia/src/shape/mod.rs` 578); `NavigationDirection` (`verbatim-uia-rops/src/opcode.rs` 351) | `TreeStep` in `verbatim-recording` | `Walk` and `verbatim_uia::Step` deleted, their users taking `TreeStep`. `shape::Direction` is used only by `verbatim-uia-rops` and `verbatim-ia2`'s old batch: deleted with them or replaced by `TreeStep`. `NavigationDirection` stays as the remote operations' opcode operand, since UI Automation's `NavigateDirection` has no normalize, made from `TreeStep` by one `TryFrom` |
| An `accNavigate` direction | `navdir: P<i32>` in `MsaaApi::navigate`; `platform::Direction` (reader `platform.rs` 345); `NavigateDirection` (`verbatim-ia2/src/acquire.rs` 1323, old path) | `NavDir` in `verbatim-recording`'s `api::msaa`, the raw trait's argument | `platform::Direction` deleted; `acquire.rs`'s goes with the old outpost |
| A walk relation of the protocol | old `batch::Relation`, re-exported by `peer/batch.rs` 22 | `peer::walk::Relation` (section 4.2) | old one stays only on the old path. Same-name, different fact: `peer::objects::Relation` (a window's relation to another) becomes `WindowRelation`; Core's `work::Relation` (which window a focus starts from) becomes `StartWindow` |
| The window a focus read starts from | `WindowOf::Focused`, `WindowOf::Foreground` (`peer/batch.rs` 92, no writer); Core's `work::Relation` (`machinery/work.rs` 207) | Core's, renamed `StartWindow`, read by Core's shell | `WindowOf::TopLevelOf`, `Focused`, `Foreground` deleted; `WindowOf` becomes the handle itself |
| A text endpoint; a text unit of the raw API | `api::uia::Endpoint` and `TextUnit` (`verbatim-recording`); reader `End` and `RangeUnit` (`platform.rs`); `verbatim_uia::text::Endpoint` | the `verbatim-recording` pair | reader `End`, `RangeUnit` and `verbatim_uia::text::Endpoint` deleted. The model's `text::TextUnit` stays: Core's unit, with NVDA's sentence, a different set |
| An MSAA text field | `api::msaa::TextField` (`verbatim-recording`); `verbatim_ia2::TextField` (`accessible.rs` 394) | `verbatim-recording`'s | `verbatim-ia2` takes it; `verbatim-live`'s mapping (`lib.rs` 564) goes |
| What `accNavigate` and its kin reached | `api::msaa::Reached<O>`; `verbatim_ia2::Reached` (`accessible.rs` 408) | `Reached<O>` in `verbatim-recording` | `verbatim-ia2` answers `Reached<Accessible>`; the mapping at `verbatim-live/src/lib.rs` 555 goes |
| A message sent to a window and its misses | `api::msaa::Sent` (Answer, Failed, Gone, Abandoned); `verbatim_ia2::Unanswered` (`window.rs` 61: Gone, Failed, Abandoned) | `Sent`'s three misses, as `SentMiss` in `verbatim-recording` | `verbatim-ia2` returns `Result<isize, SentMiss>`; the mapping at `verbatim-live/src/lib.rs` 706 goes |
| A UI Automation condition | `platform::Condition` (reader `platform.rs` 175: Raw, Control, Property(i32, Value), Not); old `batch::View` (Raw, Control) | `UiaCondition` in `verbatim-model`, its property a `UiaProperty` (section 3.2), since the protocol now carries conditions (`UiaFind`, `UiaWalker`) | the reader's `Condition` is that type; `View` goes with `Descendants` |
| A window handle | `WindowHandle(pub u64)` (`verbatim-model/src/event.rs` 52), 0 writable; `isize` in every raw trait, `RawWinEvent.hwnd`, `WinEvent.hwnd`, `FilterReads`; win32's `GuiThread` against the reader's `ThreadWindows` | `WindowHandle(NonZeroU64)`, private, `WindowHandle::new(isize) -> Option<Self>` the one parse; raw traits take `WindowHandle` and answer `Option<WindowHandle>` where Windows answers 0 | the `TODO(old crates)` at `event.rs` 45 is done by this build for the rewrite's crates; `GuiThread` replaced by `ThreadWindows` |
| A thread, a process, a run | `ThreadId(NonZeroU32)`, `Pid`, `ProcessKey`, `ProcessRun` (model); `u32` threads and pids in `WindowsApi::owner`, `gui_thread`, `console_host`, `ProcessApi::open`, `WinEvent.thread`; `ServingProcess` and `ServedBy`; win32's `Serving`, `Served` | the model's four, the raw traits taking `ThreadId` and `Pid` and answering `Option<ThreadId>` and `Option<Pid>` for Windows' 0 | win32's `Serving` and `Served` stay its raw reads only. The earlier audit's findings 1 to 4 (the session's `duplicate-types-audit.md`) are otherwise done on main: `Facet.thread` is a `ThreadId` now |
| An event's kind | `EventKind` (`verbatim-model/src/event_kind.rs` 13); the hook's `WinEventKind` (`verbatim-reader-rules-rewrite/src/win_event.rs` 157); the tell's `Payload` beside it | the per-source event enums of section 7.1, each variant carrying its payload, declared once by one macro that also generates the fieldless `EventKind` and its table row | `EventKind` becomes generated, never written by hand and never on the wire; `WinEventKind` becomes the generated `WinEvent`'s kind, its hook-only `DesktopName` a variant of the hook's install, not of an event; `Payload` deleted |
| An element's identity | `ElementKey` (`peer/tell.rs` 91) and `Identity::element`'s own non-empty check (the earlier audit's finding 9); `RuntimeId` | `ElementKey` | `Identity` holds the `NodeRef`'s key and no rule of its own |
| A miss of a read | `Reading = Result<Option<Value>, NoAnswer>` answering `Ok(None)` for "not of this API" (`peer/read.rs` 14) | `Reading` for "has none"; "not of this API" unwritable (section 3.2) | the 13 UI Automation-only and 6 MSAA-only `Ok(None)` answers go |

Types sharing a name with no shared fact (`Heard` 9 times, `Object` 12, `Element` 12, `Kind`, `Key`, `Read`, `Value`, `Condition` as type aliases inside `api!`, and the rest) are left, as the earlier audit judged its 36 same-name groups. Two pairs reviewed and kept: the reader's `Value` is the parse of the raw `Raw`, once, at the reader (a boundary pair); `StateSet` and `Role` have one representation each, `verbatim-uia`'s `RoleCore`, `States` and `RawUiaStates` being old-path or `mockapp` only.

### 2.3 Invalid values in the API crates and the raw traits

| Type or call | Invalid value it takes | Type that removes it |
| --- | --- | --- |
| `Objects::Object`, `MsaaApi` | an IAccessible2 call has no object type, so a port of IA2 would take any MSAA object | `Objects` gains `type Ia2: Clone + Debug` with `fn msaa(ia2: &Self::Ia2) -> Self::Object` (no call: the live type holds the `IAccessible2` beside its `IAccessible` at child 0). `MsaaApi` gains `ia2_of(object: Ob) -> Result<Option<I2>, P<i32>>`, NVDA's `QueryService` (`nvda/source/IAccessibleHandler/__init__.py` 326 to 348). A new `Ia2Api` takes `I2` only. Every `MsaaApi` call takes `Ob`, which an `I2` gives by `msaa` |
| `MsaaApi::ia2_of` on a simple child | NVDA never queries IA2 for a child id other than 0 (#2558, 335 to 337) | the neutral `Platform` makes no call for a child id other than 0 and answers no IA2; the raw call stays one call deciding nothing |
| any `UiaApi` call | an MSAA object | already unwritable: `El` and `Ob` are separate shapes |
| `MsaaApi::navigate(navdir: P<i32>)` | any integer | `P<NavDir>` |
| `window: P<isize>` (`WindowsApi`, `UiaApi::element_from_handle`, `provider_probe`, `MsaaApi::object_from_event`, `send_message`) | 0 | `P<WindowHandle>`; answers stay raw where Windows can answer 0 (`foreground`, `ancestor`, `ghost_of`), parsed to `Option<WindowHandle>` by neutral code |
| `UiaApi::cached`, `current`, `property_condition` with `property: P<i32>` | an id UI Automation does not define | `P<UiaProperty>` (section 3.2), whose ids are the table's UI Automation reads |
| `WindowsApi::owner -> (u32, u32)`, `console_host(client: P<u32>)`, `ProcessApi::open(pid: P<u32>)` | 0 for none, as an argument | arguments `ThreadId` and `Pid`; answers raw, parsed once |
| `verbatim_ia2::Accessible::of_event(hwnd: isize, ..)` | window 0 | `WindowHandle` |

The recording's lines change with these types (`WindowHandle` serializes as its number; `NavDir` as a name). No old recording is kept compatible (Claude's standing rule, memory "No old-dump compatibility"); the five recordings are made again (section 14).

## 3. Typed values in the protocol

### 3.1 Node references by API

```rust
/// An object in its API. IAccessible2 is a kind of MSAA object, as NVDA's
/// IAccessible2 objects are its `IAccessible` class with an `IAccessible2`
/// (`NVDAObjects/IAccessible/__init__.py` 1210, 1990, 2000, 2008, 2013).
pub enum ByApi<U, M, W> {
    Uia(U),
    Msaa(M),
    /// NVDA's plain `Window`: a window read by calls to Windows alone.
    Window(W),
}
pub enum MsaaKind<A, I> { Accessible(A), Ia2(I) }

pub type NodeRef = ByApi<UiaRef, MsaaRef, IdRef<PlainWindow>>;
pub type UiaRef = IdRef<UiaNode>;
pub type MsaaRef = MsaaKind<IdRef<MsaaNode>, Ia2Ref>;
pub type Ia2Ref = IdRef<Ia2Node>;

impl From<Ia2Ref> for MsaaRef { fn from(r: Ia2Ref) -> Self { MsaaKind::Ia2(r) } }
impl From<MsaaRef> for NodeRef { fn from(r: MsaaRef) -> Self { ByApi::Msaa(r) } }
impl From<UiaRef> for NodeRef { fn from(r: UiaRef) -> Self { ByApi::Uia(r) } }
```

- The reader tests IAccessible2 once, as the object is made (`ia2_of`), keeps the answer with the object in its arena, and answers every node with its variant. Core never asks.
- A step taking an MSAA node takes `Subject<MsaaRef>`, which an `Ia2Ref` gives by `From`; a step taking IAccessible2 only takes `Subject<Ia2Ref>`; a step valid for every API takes `Subject<NodeRef>`.
- On the wire an `IdRef` stays its number (`serde(transparent)`) and the variant tag carries the API. The arena answers a reference of the wrong kind `NotHeld::WrongKind`, a defect, as today (`arena.rs` 200 to 204): only a defect reaches it.
- `ByApi` is also the reader's live object (`values::Object<P> = ByApi<P::Element, MsaaKind<P::Object, P::Ia2>, WindowHandle>`), the event's object and the arena's held object, so one enum names the concept at every layer.
- A walk crossing windows answers each node in its own variant (`Vec<NodeRead<NodeRef>>`, mixed); Core matches per node. A step naming an earlier step's answer (`Subject::Earlier`) is typed by that answer's reference type: `Earlier<UiaRef>` may name only a step whose answer type holds `UiaRef` (`UiaFind`, `UiaNormalize`, a walk along a UI Automation walker), checked by `Batch::new` with today's answer-kind check (`names_earlier`, `gives_nodes`), extended to the reference type. That settles the `Subject::Result` question: references stay, typed.

### 3.2 Properties, reads and matchers per API

- `PropertyId` stays the one table (`verbatim-model/src/property.rs`). Each entry already says which APIs read it; `ia2` reads are added by the IAccessible2 item. Three parsed newtypes are made only from ids whose entry has that API's read: `UiaProperty`, `MsaaProperty` (which IAccessible2 objects read too) and `Ia2Property`.
- A read set is `ReadSet { common: Vec<PropertyId>, uia: Vec<UiaProperty>, msaa: Vec<MsaaProperty>, ia2: Vec<Ia2Property> }`, where `common` holds only ids every API reads; a node answers the lists of its variant. "Not of this API" is never asked, so `Ok(None)` again means "has none".
- `Matcher` tests only common ids, plus `Matcher::Uia(Box<UiaMatcher>)`, `Matcher::Msaa(..)`, `Matcher::Ia2(..)` whose branch holds for a node of that API alone and tests that API's ids; a node of another API does not match it, as NVDA's class-specific tests do not run on another class.
- `Matcher::Is` is typed by value: Core writes `Matcher::is::<props::Role>(Role::Dialog)`; the wire form `Is(PropertyId, PropertyValue)` is parsed at `Batch::new` with `value.kind() == id.entry().kind`, and an extension's TOML matcher by the same parse.

### 3.3 Subjects, counts, budgets and text positions

```rust
pub enum Subject<R> {
    Node(R),
    /// One node of an earlier step's answer, of the reference type R.
    Earlier(Earlier<R>),
    /// The program's focus or an event's element, sealed as today.
    Sealed(SealedSubject<R>),
}
pub struct Budget(NonZeroU16);   // at most MAX_NODES (4,096): nodes reached before a pause
pub struct Steps(NonZeroU8);     // at most 100, NVDA's focus-line count
pub struct Depth(NonZeroU8);     // levels below a subtree's start
pub enum Count { Units(Bounded<1, 32>), Whole(Bounded<1, MAX_WHOLE_UNITS>) }
```

- `Subject::Msaa { ids, redirect }` becomes `Sealed` for `MsaaRef`; `Subject::Window` takes a `WindowHandle` and a `Backend` (Core's verdict, the owner's value); `Subject::Plain` is `Subject<IdRef<PlainWindow>>` and so cannot be given to a text step, `Activate` or `TakeFocus`.
- A text position carries its text: `TextPos { text: TextRef, at: PosIn }`, `PosIn` one of `Caret`, `Start`, `End`, `Anchor(IdRef<Anchor>)`. The reader keeps each anchor in its text's own table, so an anchor of another text is not found there (`NotThere`), never compared and failed. A text step takes one `TextRef`, today a `UiaRef` (`TextRef = UiaRef` until the IAccessible2 text item adds `Ia2Ref`).
- `Caret.adopt` is deleted: Core always writes `None` (`machinery/caret.rs` 325, `features/editable_text.rs` 210).
- `Known` becomes `Known(NodeRef)`: `Known::Runtime` has no production writer (only `Identity::known`, which nothing calls) and `Known::Window` none; both go.
- `Payload::Progress.place`, "(0, 0) when it reports none", becomes `Option<(i32, i32)>`.

### 3.4 Stale documentation

The `Backend` doc ("Nothing above the outpost may branch on this", `verbatim-model/src/tree.rs` 5 to 11) is replaced: `Backend` is the value of Core's verdict on a window's API (ADR 0001, `books/dev/src/reference/adr/0001-focus.md`; `books/dev/src/explanation/architecture.md` D1), on which Core branches. Its "D6" and `NodeSnapshot.backend`'s (`tree.rs` 628 to 632) cite the extensions decision since the decisions were renumbered; they cite D1.

## 4. The walk kinds

### 4.1 Which kind a walk uses

Read off NVDA's code, one construct to one kind:

| NVDA's code | Kind |
| --- | --- |
| a fixed chain of attributes ending at one object (`obj.parent.parent.next.lastChild`, `simpleNext`, `labeledBy`) | `PathFrom` |
| UI Automation's `controllerFor` | `UiaControllerFor` |
| an IAccessible2 relation (`controllerFor`, `errorMessage`, `detailsRelations`) | `Ia2Related` |
| a loop over `parent` or `container` | `Ancestors` |
| a loop over `next` or `previous` | `Siblings` |
| a loop over `firstChild` | `FirstChildren` |
| a loop over NVDA's flattened order (`nextInFlow`, a browse-mode next or previous, a walker's next with its parent's next) | `DocumentOrder` |
| a loop over `flowsTo` or `flowsFrom` | `Flow` |
| a recursion or iteration over `children`, `recursiveDescendants`, or simple first child and next inside a recursion | `Subtree` |
| `findFirst` or `findAll` over descendants | `UiaFind` |
| `normalizeElement` | `UiaNormalize` |
| properties of objects already named | `Read` |

A test NVDA's loop makes on one node goes in the kind's `stop.at`, `enter` or `pause`; a test on two nodes (a sibling, the start, a parent) is Core's, over the answer; a read NVDA makes only after such a test is one more request for the whole walk, never one per node.

### 4.2 The types

```rust
/// Where a walk starts and the tree it sees. NVDA's object relations are
/// valid in every API; a UI Automation walker only from a UI Automation node.
pub enum Along {
    Tree { from: Subject<NodeRef>, view: TreeView },
    Uia { from: Subject<UiaRef>, walker: UiaWalker },
}
pub enum TreeView {
    /// NVDA's relations, each object in its window's API (`correctAPIForRelation`).
    Raw,
    /// NVDA's simple view: `presentationType` as two node-local matchers
    /// Core writes from its one port of it (section 4.6).
    Simple { unavailable: Matcher, content: Matcher },
}
pub enum UiaWalker { Raw, Control, Where(UiaCondition) }

/// What a walk reads of each node it answers, read lazily: a property is read
/// when a test first needs it, at most once per node per request.
pub struct Reads { pub always: ReadSet, pub when: Vec<(Matcher, ReadSet)> }

/// How a line of nodes ends.
pub struct Stop {
    /// Before a node Core names, by NVDA's equality; the met node is not answered.
    pub before: Vec<Known>,
    /// At the first node that matches, which is answered.
    pub at: Option<Matcher>,
    /// NVDA's bound, where it has one.
    pub most: Option<Steps>,
}

/// One relation, valid in every API (section 4.5).
pub enum Relation {
    Parent, Container, Next, Previous, FirstChild, LastChild, Child(u16),
    LabelledBy, NextSkipWindows,
}
/// At most 10 relations: `path![Parent, Next]` checks the count at compile
/// time; `TryFrom<Vec<Relation>>` at run time, in deserialization and in an
/// extension's parse.
pub struct Path(ArrayVec<Relation, 10>);

PathFrom { from: Subject<NodeRef>, view: TreeView, path: Path, reads: Reads }
    => Reached { Node(NodeRead), Missed { at: u8 } }
UiaControllerFor { from: Subject<UiaRef>, reads: Reads } => Vec<NodeRead<UiaRef>>
Ia2Related<R: Ia2Relation> { from: Subject<Ia2Ref>, reads: Reads } => R::Answer
    // ControllerFor and ErrorMessage: Option<NodeRead<MsaaRef>>; Details: Vec<NodeRead<MsaaRef>>

Ancestors { along: Along, by: Up, include_start: bool, stop: Stop, reads: Reads } => Line
Siblings { along: Along, direction: Direction, stop: Stop, reads: Reads } => Line
FirstChildren { along: Along, stop: Stop, reads: Reads } => Line
DocumentOrder { along: Along, direction: Direction, past_own_subtree: bool,
                within: Option<Known>, stop: Stop, reads: Reads } => Line
Flow { from: Subject<Ia2Ref>, direction: Direction, stop: Stop, reads: Reads } => Line<MsaaRef>
pub enum Up { Parent, Container }
pub enum Direction { Forward, Back }

Subtree { along: Along, enter: Matcher, depth: Option<Depth>, order: Order,
          pause: Option<Pause>, reads: Reads, budget: Budget } => Walked<SubtreeWalk>
pub struct Pause { pub at: Matcher, pub from_depth: Depth }
pub enum Order { Depth, Breadth }

UiaFind<F: FindScope> { from: Subject<UiaRef>, condition: UiaCondition, reads: Reads, budget: Budget }
    // First: Option<NodeRead<UiaRef>>; All: Walked<FindAllWalk>
UiaNormalize { from: Subject<UiaRef>, walker: UiaWalker, reads: Reads } => Option<NodeRead<UiaRef>>

Resume<K: Paused> { paused: IdRef<Paused<K>>, budget: Budget } => Walked<K>

pub struct Line<R = NodeRef> { pub nodes: Vec<NodeRead<R>>, pub end: LineEnd, pub probes: Vec<Probe> }
pub enum LineEnd { Before(u32), Matched, Most, Exhausted, Edge(Edge) }
pub enum Edge { ProcessBoundary, ParentFailed { why: NoAnswer, from: Option<WindowHandle> },
                PlainFrom(WindowHandle), Msaa(WindowHandle) }
pub struct Walked<K> { pub nodes: Vec<Placed>, pub probes: Vec<Probe>, pub end: WalkEnd<K> }
pub struct Placed { pub node: NodeRead, pub parent: Option<u32> }
pub enum WalkEnd<K> { Done, Paused { why: PauseWhy, walk: IdRef<Paused<K>> } }
pub enum PauseWhy { Matched, Budget }
pub struct NodeRead<R = NodeRef> { pub node: R, pub window: NodeWindow, pub values: PropertyReads }
```

- Every field is meaningful whatever the others hold; the parse refuses nothing for a combination. The bounds are in the types (`Path`, `Budget`, `Steps`, `Depth`). `Pause` groups its matcher with the depth it applies from, so neither stands alone.
- Core's standing verdicts travel once in the request (`Batch.verdicts`), filled as it is sent (today's `with_verdicts`, `peer/plan.rs` 231), and each `Resume`'s request carries them as they stand then; `Ancestors.verdicts` and `Windows::Cross` go.
- `Stop.before` is the one place the reader compares a node with another: with nodes Core names, by NVDA's equality, since only the reader holds the live objects (today's `until` and `IsOneOf`, `node.rs` 1185 to 1270).

### 4.3 Reads, and where a pause falls

- A node is reached, then `reads.always` is read (in UI Automation, through the hop's cache request, NVDA's base cache request, `UIAHandler/__init__.py` 551 to 554), then `stop`, `enter` and `pause` are tested, each property read lazily into the node's record, then each `when` whose matcher holds is read. A node is never read twice in one request (today's `descend` reads every answered node twice, `execute.rs` 1002 and 1024).
- In `TreeView::Raw` a path's hops read nothing. In `TreeView::Simple` every node a hop or move passes is tested with the view's matchers, as NVDA reads `presentationType` (`NVDAObjects/__init__.py` 909 to 980).
- A pause falls only just before a relation step, when the nodes reached have reached `budget`, or at a node matching `pause.at` at `pause.from_depth` or deeper, after its reads. A visit is never split, so a walk run in one part and in several reaches the same nodes in the same order (the earlier `Traverse` design's section 4.4, kept).
- `Resume` consumes its `Paused<K>` (made only by the parse of a `Paused` end, not `Clone`): a walk is resumed at most once, and only after it paused. The reader removes the state as it resumes, so a stale reference answers `NotThere`.
- Held state exists only where a kind can exceed its cap: a `Subtree` (a stack of levels and fetched `children` lists) and a find-all (the array of one `FindAll` call). A line resumes from its last node with a new request, holding nothing.

### 4.4 Extensions

Each kind is one op of the extension `read` interface (`docs/design/rewrite/extensions-design.md`, "Typed reads in one request"; `docs/design/rewrite/extension-api-additions.md`), in place of `related`, `ancestors` and `descendants`: `path-from`, `uia-controller-for`, `ia2-related`, `ancestors`, `siblings`, `first-children`, `document-order`, `flow`, `subtree`, `uia-find`, `uia-normalize`, `resume`. A path is a `list<relation>` refused over 10 at the boundary; matchers stay TOML text parsed by Core; the paused walk is a resource handle the instance drops. One `read` stays one `Wants` and one `Resume` of the extension's lane. The two documents are changed by the build that lands the kinds (item 1 of "Who decides" is the WIT, approved in this form on 2026-12-11).

### 4.5 The relations

Each is defined in the reader as NVDA defines it, valid in every API unless stated.

- **`Parent`, `Next`, `Previous`, `FirstChild`, `LastChild`**: MSAA `IAccessible/__init__.py` 1229 to 1370 (a simple child's parent is child 0; `accParent` with the window hack; `accNavigate` with the first and last child's `AccessibleChildren` fallback; `correctAPIForRelation`); UI Automation `UIA/__init__.py` 2136 to 2209 by `RawViewWalker` with the base cache request; a plain window `window/__init__.py` 255 to 292. Today's `related`, `msaa_related` and `Finder::parent` (`node.rs` 714 to 866), generalised.
- **`Container`**: `parent`, except an MSAA window root, whose container is `findGroupboxObject` (`IAccessibleHandler/__init__.py` 1137 to 1164; `IAccessible/__init__.py` 2336 to 2341): earlier sibling windows by `GW_HWNDPREV` until none or a self-loop, each window's class, `BS_GROUPBOX` style and visibility read by plain calls; for a candidate only, its client object's role and location; the first whose rectangle contains the subject's wins, else the parent. The reader reads the subject's rectangle once into its record. Lands with the `WindowRoot` item.
- **`Child(i)`**: `accChild(i + 1)`, falling back to `children[i]` (`IAccessible/__init__.py` 1423 to 1431); UI Automation's `children[i]`.
- **`LabelledBy`**: an IAccessible2 object's `LABELLED_BY` relation, else `accNavigate(NAVRELATION_LABELLED_BY)` (`IAccessible/__init__.py` 1209 to 1227); UI Automation's `LabeledBy` (`UIA/__init__.py` 2492 to 2503); a plain window none.
- **`NextSkipWindows`**: site 9's `_getNextSkipWindows` (`IAccessible/__init__.py` 2377 to 2387): `next`, else the parent if its role is a window and that parent's `next` if its role is a window, then that one's first child.
- **IAccessible2 relations (`Ia2Related`, `Flow`)**: the relation's targets, normalized (`IAccessible/__init__.py` 1984 to 2017): `controllerFor` and `errorMessage` the first target, `detailsRelations` all, `flowsTo` and `flowsFrom` the first target.
- **`DocumentOrder`**: forward, the view's first child (none when `past_own_subtree`), else the next sibling, else the view's parent repeatedly until one has a next sibling; back, the previous sibling then its last child repeatedly to the deepest, else the view's parent. `within` ends it `Exhausted` without visiting the node it names. Site 16's `nextInFlow` and `previousInFlow`; site 34's next and previous (`UIAHandler/browseMode.py` 394 to 463), its previous descending to the deepest last child as Dickson ruled.
- **MSAA-only relations**, `ActiveChild` (`accFocus`, 1744), `NodeChildOf` and `Embeds` (`mozilla.py` 173 to 187, 211 to 232): one kind, `MsaaPathFrom { from: Subject<MsaaRef>, path: Path<MsaaRelation> }` with `MsaaRelation = Relation | ActiveChild | NodeChildOf | Embeds`, landing with the Mozilla item.
- **UI Automation's walker steps** (`UiaWalker`): one walker call each, `GetParentElement` and the rest with the walker's condition, `NormalizeElement` for `UiaNormalize`; `FindFirst` and `FindAll` with `TreeScope_Descendants` one call each.

### 4.6 The simple view

`presentationType` (`NVDAObjects/__init__.py` 909 to 980) reads states, role, landmark, role text, a static text's whole text, name and description, with the configuration. Core writes `TreeView::Simple`'s two matchers from its one port of it, overrides included (`WindowRoot` 2317 to 2323, UI Automation 2121 to 2127, and MSHTML, Mozilla, Office and NVDA's own windows by their items). It needs, added with the `toggleSimpleReviewMode` item: properties `Landmark`, `RoleText` (IAccessible2's `roledescription` attribute, `ia2Web.py` 194; MSHTML's, `MSHTML.py` 1128; UI Automation's aria `roledescription`, `UIA/web.py` 410), `StoryBlank` (the whole text empty or white space, by NVDA's `TextInfo` choice: IA2 text, a UI Automation text pattern's document range, an edit window's text, else `basicText`) and `WindowRoot` (MSAA, `OBJID_WINDOW` and child 0 with the window role), and `Matcher::Blank(PropertyId)` (absent, empty or white space, `not x or x.isspace()`). NVDA's display model, which a UI Automation window element with the window role reads, is not ported; the reader reads `basicText` there, a gap of sites 6, 12 and 14 to 17 until the display model is.

## 5. What requests and answers look like

**Site 1, the focus line** (`api.py` 80 to 160), sent with the focus's read in one batch:

```rust
let focus = plan.add(Read::<FocusRead>::of(token));             // token: Subject<UiaRef>, sealed
let line = plan.add(Ancestors::<EnteredRead> {
    along: Along::Tree { from: Subject::Earlier(focus.node()), view: TreeView::Raw },
    by: Up::Parent,                    // Up::Container once the WindowRoot item ports A7
    include_start: false,
    stop: Stop { before: old_line.known(), at: None, most: Some(Steps::new(99)?) },
    reads: Reads::always::<EnteredRead>(),
});
// Answer: Line { nodes: [NodeRead { node: ByApi::Uia(r7), .. }, NodeRead { node: ByApi::Msaa(MsaaKind::Accessible(r8)), .. }],
//               end: LineEnd::Before(2), probes: [] }
```

**Site 4, the dialog text** (`behaviors.py` 92 to 187), four requests:

```rust
// 1: the walk. A focused non-container below the top level pauses it, for Core to
//    judge NVDA's `allowFocusedDescendants` by its own Dialog class choice.
Subtree::<DialogChild> {
    along: Along::Tree { from: dialog.into(), view: TreeView::Raw },
    enter: Matcher::all([is_any_of::<props::Role>(CONTAINERS), not(has(State::Invisible)), not(has(State::Unavailable))]),
    depth: None, order: Order::Depth,
    pause: Some(Pause { at: Matcher::all([has(State::Focused), not(is_any_of::<props::Role>(CONTAINERS))]),
                        from_depth: Depth::new(2)? }),
    reads: Reads::always::<StatesRole>(),
    budget: Budget::MAX,
}
// Answer: Walked { nodes: [Placed { node, parent: None }, ..], end: WalkEnd::Done, probes }
//   or WalkEnd::Paused { why: Matched, walk }: Core aborts (drops `walk`) when the
//   paused node's container is a Dialog, else sends Resume { paused: walk, budget }.
// 2: Read::<Name> of the nodes past the role and previous-sibling rules (Core's).
// 3: Read::<Name> of the next siblings NVDA compares (a kept name, a next sibling of no listed role).
// 4: the whole texts of the kept nodes, with NVDA's basicText fallback.
```

**A navigator move** (site 15, `globalCommands.py` 1769), next in simple review:

```rust
PathFrom::<ObjectSpeech> { from: navigator.into(), view: core.simple_view(), path: path![Next],
                           reads: Reads::always::<ObjectSpeech>() }
// Answer: Reached::Node(NodeRead { node: ByApi::Msaa(MsaaKind::Ia2(r12)), window, values })
//      or Reached::Missed { at: 0 }
```

**UI Automation quick navigation** (site 34, `UIAHandler/browseMode.py` 232 to 485), next heading from the caret, one batch:

```rust
let at = plan.add(EnclosingElement { text: doc_text.clone(), at: PosIn::Caret });    // text step, answers UiaRef and whether it lies past the position
let walker = UiaWalker::Where(UiaCondition::or([heading_condition, UiaCondition::runtime_id(root_key)]));
plan.add_if(at.lies_past(), DocumentOrder::<Item> {
    along: Along::Uia { from: Subject::Earlier(at.element()), walker: walker.clone() },
    direction: Direction::Forward, past_own_subtree: false, within: Some(Known(root.into())),
    stop: Stop { before: vec![], at: None, most: Some(Steps::new(8)?) }, reads: Reads::always::<Item>(),
});
plan.add_if(at.encloses(), DocumentOrder::<Item> { past_own_subtree: true, .. });
// Answer: Line<UiaRef> { nodes: up to 8 candidates, end: Most }. Core reads each candidate's
// range (rangeFromChild) in one request and judges it; it resumes from the last with a new line.
```

**A `WinEvent` tell**, a focus in Notepad's Save dialog:

```rust
ListenerTell::WinEvent(WinEventTell {
    event: WinEvent::Focus,
    ids: MsaaIds { window: WindowHandle::new(0x0004_07A2).unwrap(), object: -4, child: 0 },
    thread: ThreadId::new(9184).unwrap(),        // idEventThread
    process: ProcessKey::Run(ProcessRun { pid: Pid(7720), created: 134_098_431_222_017_441 }),
    at: Time(18_204_117),
})
// A desktop switch: WinEvent::DesktopSwitch { input_desktop_open: true }, its window the desktop.
```

## 6. The 39 sites

"Batch" means steps of one request joined by step references or conditions. "First" marks what the first build carries.

| Site | Kinds | Round trips |
| --- | --- | --- |
| A1 to A5, the relations | section 4.5 | n/a |
| A6, `presentationType` | `TreeView::Simple` (4.6) | n/a |
| A7, `findGroupboxObject` | `Relation::Container`, `Up::Container` | n/a |
| G0, single property reads of a related object | `PathFrom` of one relation (first: Parent, Next, Previous, FirstChild, LastChild in Raw) | 1 |
| 1, focus ancestry (first) | `Ancestors(Parent, then Container)` with the focus's `Read` | 1 |
| 2, focus-entered speech | site 1's walk, per-class reads as `Reads.when` (IA role client, ids, `WS_SYSMENU`, a status bar's value) | 1 with site 1 |
| 3, IAccessible focus acceptance (first, `focused_above`) | `Ancestors(Parent, include_start, stop.at: focused)` | 1 |
| 4, dialog text (first) | section 5 | 4, plus 1 per focused node below the top level |
| 5, IAccessible alert | batch: `Read(ChildCount)`, `Subtree(enter all, reads States, Role)` guarded on a non-empty alert; the chosen nodes' object speech | 2 |
| 6, notification bar | batch: `PathFrom(FirstChild, Simple)`, `Siblings(Forward, Simple, include start by a Read)` from it; the spoken ones' object speech | 2 (1 for `event_show`) |
| 7, status bar | batch: `Ancestors(Parent, include_start, stop.at: role StatusBar)` from the hit test, `Subtree(depth 1, reads Name, Value)` from its last node | 1 |
| 8, mouse and screen explorer | `Ancestors(Parent, include_start, stop.at: not transparent)` | 1 |
| 9, groupbox description | `PathFrom(NextSkipWindows)` reading Name, Role; again past a graphic of the groupbox's name; again reading Name from a static text | 2, or 3 with the graphic |
| 10, review activate | an action per node, Core's loop | 1 per attempt |
| 11, parent tree interceptor | `Ancestors(Parent, stop.before: Core's tree interceptor roots)` | 1 |
| 12, flat review position | as 11 in `Simple`; `getScreenPosition`: `Ancestors(Parent, include_start, stop.at: window object)` | 1 |
| 13, menu ancestry | `Ancestors(Parent, include_start, stop.before: last focus)`, reading nothing | 1 |
| 14, simple relations | `PathFrom(one relation, Simple)` | 1 |
| 15, navigator moves | `PathFrom(one relation, Raw or Simple)` | 1 |
| 16, next and previous in flow | `DocumentOrder(Simple, most 1)` | 1 |
| 17, say all by objects | `Subtree(Simple, enter all, budget as speech wants)`, `Resume` | 1 per part |
| 18, fake table navigation | `Siblings(stop.at: width not 0)`; first and last row `PathFrom(Parent, FirstChild or LastChild)`; a column by number `Read(ChildCount)` then `PathFrom(Child(i))` | 1; 2 for a column |
| 19, candidate lists | batch of `Siblings(Back)` and `Siblings(Forward)`, `stop.at: not a visible candidate` | 1 |
| 20, focusable container | `Subtree(pause.at: focusable, from depth 1)` | 1 |
| 21, IA2 table | `Ancestors(Parent, stop.at: has a table)` | 1 |
| 22, MSAA position fallback | `PathFrom(Parent)` reading `ChildCount` | 1 |
| 23, tree view item count | `Read(ChildCount)` | 1 |
| 24, Qt active child | `Read(ChildCount)`; then `Siblings(Forward, include start by a PathFrom(FirstChild), most: the count, stop.at: focused or selected)` | 2 |
| 25, Office symbol list | `Siblings(stop.at: static text with no shortcut)`; the toolbar's count a `Read` | 1 |
| 26, Mozilla overlay choice | `PathFrom(Parent)`; `Ancestors(Parent, stop.at: not an outline item)` | 1 |
| 27, math | `Subtree(depth 1)` reading the IA2 `tag` | 1 |
| 28, UI Automation ancestors by condition | `UiaNormalize(Where(..))`; `UiaFind<First>` | 1 |
| 29, replaced content | batch: `UiaNormalize`, `Ancestors(Along::Uia, include_start, stop.before: root)` from it, aria reads as `Reads.when(non-empty name)`; the range's text after | 1, plus the text |
| 30, text ancestry fields | `Ancestors(Parent, include_start, stop.before: document root)` reading the field set | 1 |
| 31, tree interceptor membership | `Ancestors(Parent or Container, include_start, stop.before: root, stop.at: the node-local part)`; Core tests the combo-box parent and goes on from the last node if it fails | 1, plus 1 per false candidate |
| 32, compound documents | `FirstChildren(stop.at: focusable)`; `Flow(stop.at: not selected)`; `Flow(stop.before: end)`; `Flow(most 1)`; `PathFrom(Child(i))` | 1 |
| 33, input composition | `PathFrom(Parent)` or `PathFrom(path![Parent, Parent])` reading the class | 1 |
| 34, UI Automation quick navigation | no position: `UiaFind<All>`, `Resume`; up: batch `UiaNormalize`, `Ancestors(Along::Uia)`; next and previous: section 5 | 1 per batch of items, plus 1 for their ranges |
| 35, web and Word documents | site 34's; a list's count `PathFrom(FirstChild)` in a control walker, as `Along::Uia` needs: `FirstChildren(Along::Uia { walker: Control }, most 1)` reading `SetSize` | 1 |
| 36, status bar searches | LibreOffice `Subtree(depth 5, enter five roles, pause.at: status bar)`; VS Code `Subtree(Breadth, pause.at: status bar or its id)`; Explorer, Notepad, Calculator `FirstChildren(Along::Uia { walker: Where(..) }, most 1)`; Mail `UiaFind<First>`; texts `Subtree(depth 1 or 2)` | 1 |
| 37, ancestor searches | each an `Ancestors` with its stop; Total Commander's second walk from the first's last node in one batch; neighbour rules as at 31 | 1, plus 1 per false candidate |
| 38, fixed relation paths | `PathFrom` | 1 |
| 39, children until a condition | `Subtree(depth 1, pause.at: keyboard focus)`; Excel's drop-down `Siblings(Back)` over plain windows (`Along::Tree` from a `Window` node) | 1 |

Sites above one round trip, and why: 4 (names after the sibling rules, next names after the names, texts after both), 5 and 6 (object speech of the chosen nodes), 9 (comparisons with the groupbox's own name), 10 (an action is not a read), 18 and 24 (a count sets an index or a bound), 31 and 37 (a neighbour rule failed), 34 (the range decides acceptance).

The first build carries: the types of section 3; `PathFrom` with the five raw relations; `Ancestors` with `Parent`; `Subtree` in `TreeView::Raw` and `UiaWalker::Raw` with `Resume`; `UiaControllerFor`. Each deferred part, its sites, its roadmap items and its section here:

| Deferred | Sites | Roadmap items | Section |
| --- | --- | --- | --- |
| `TreeView::Simple`, its properties and `Matcher::Blank` | 6, 12, 14 to 17, 19 | `docs/roadmap/product.md`: `toggleSimpleReviewMode`, `reviewMode_next`, the four `navigatorObject_` moves, the in-flow moves; `docs/roadmap/extensions.md`: read the active window; `docs/roadmap/configurability.md`: `event_show` on `MSCandUI21` | 4.2, 4.6 |
| `Siblings`, `FirstChildren` | 6, 18, 19, 24, 25, 32, 35, 36, 39 | the items naming those sites | 4.2 |
| `DocumentOrder` | 16, 34 | the in-flow moves; `UIAWebTreeInterceptor` (`docs/roadmap/browse.md`) | 4.5 |
| `UiaNormalize`, `UiaFind`, `UiaWalker::Where`, `UiaCondition` on the wire | 28, 29, 34, 36 | `UIAWebTreeInterceptor`, `UIAWebTextInfo`; the selection in a list the focus controls (`docs/roadmap/product.md`) | 4.2, 4.5 |
| `Container` | 1, 31 | `WindowRoot` (`docs/roadmap/product.md`); `event_gainFocus` on browse mode | 4.5 |
| `NextSkipWindows` | 9 | `Groupbox` (`docs/roadmap/product.md`) | 4.5 |
| `Order::Breadth` | 36 | VS Code's module (`docs/roadmap/browse.md`) | 4.2 |
| `Child(i)`, `Flow`, `Ia2Related`, `LabelledBy`, `MsaaPathFrom` | 18, 32, A2, A5 | LibreOffice's document (`docs/roadmap/office.md`), `RowWithFakeNavigation`, Mozilla, the IAccessible2 items | 4.5 |
| `UiaControllerFor`'s first selected item | Excel (`NVDAObjects/UIA/excel.py` 430) | the Excel item (`docs/roadmap/office.md`) | today's `Related(FirstSelectedItem)` has no caller; it returns as a UI Automation element-valued property |

## 7. Tells and the listener

### 7.1 One tell type per source

```rust
pub enum ListenerTell { WinEvent(WinEventTell), UiaFocus(UiaFocusTell), Uia(UiaTell), Hung(HungTell) }
pub struct WinEventTell { pub event: WinEvent, pub ids: MsaaIds, pub thread: ThreadId,
                          pub process: ProcessKey, pub at: Time }
pub enum WinEvent { Focus, Foreground, MenuStart, MenuEnd, PopupStart, PopupEnd, SwitchEnd,
                    DesktopSwitch { input_desktop_open: bool }, Alert, NameChange, ValueChange,
                    StateChange, DescriptionChange, Selection, SelectionAdd, SelectionRemove,
                    SelectionWithin, Show, Hide, Destroy, SystemCaret }
pub struct UiaFocusTell { pub element: Told, pub cached: PropertyReads, pub window: Box<WindowFacts>,
                          pub checked: Checked, pub process: ProcessKey, pub at: Time }
pub struct UiaTell { pub event: UiaEvent, pub element: Told, pub cached: PropertyReads,
                     pub window: TellWindow, pub process: ProcessKey, pub at: Time }
pub enum UiaEvent { MenuOpened, ElementSelected, WindowOpened,
                    Notification { text: String, kind: NotificationKind, processing: NotificationProcessing, activity: String },
                    Progress { percent: Percent, place: Option<(i32, i32)> },
                    PropertyChanged { property: UiaProperty, value: Reading }, TextChanged, TextSelectionChanged }
pub enum FollowTell { /* an outpost's: Told::Node only */ Changed { node: UiaRef, event: FollowEvent } }
pub enum Told { Element { token: IdRef<Token>, runtime_id: ElementKey }, Followed { runtime_id: ElementKey } }
```

- `Event::agrees`, `names_its_api` and `well_formed`'s window checks (`machinery/event.rs` 145 to 191) go: a kind and its payload, a kind and its object's API, `checked` on a tell that cannot have it, and an outpost's `Told::Element` are unwritable. A listener's `Told::Node` and an outpost's MSAA tell cannot be written either, since each source has its own type.
- The macro that declares `WinEvent`, `UiaEvent` and the terminal and console events also generates `EventKind`, its table row (teller, source, merge, cached properties) and `kind()`, so the table and the tells cannot disagree, and `EventKind` is not sent.

### 7.2 The listener's fixes

| Fix | NVDA | Verbatim after |
| --- | --- | --- |
| A `WinEvent` tell carries window, object and child, the event's thread, its process | the callback reads only `IsWindow` and `GetClassName` (`IAccessibleHandler/internalWinEventHandler.py` 113, 138); acceptance runs at the pump (`eventHandler.py` 481 to 599) | `heard_win` builds `WinEventTell` from the hook's event; `named_window`'s `acceptance`, `Front::read`, the hung window's facts and the root's `Front::judge` (`event.rs` 374 to 447, 697 to 740 on `replay`; `listener-logic-rewrite/src/lib.rs` 556 to 559) go. Core's drain reads the window's facts (`drain.rs` 303 to 333, already made for every MSAA event); `Thing::told` and `chosen_told`'s class (`thing.rs` 134, `what.rs` 848 to 860) take them from that read |
| The window object of an event is its client, but for a destroy; window 0 is the desktop; a gone window of an end is the desktop | 105 to 136 | kept in the hook's `filter` (`win_event.rs`), its one `IsWindow` read |
| Every kind NVDA's pump takes is told | the limiter takes every hooked kind (`orderedWinEventLimiter.py` 43 to 79) and the pump ends a focus run at an accepted generic event (`IAccessibleHandler/__init__.py` 1061 to 1092) | `SetFilters` loses its `Filters` (section 8), and the root's `passes` kind test and the probe feature's filters go; `passes` keeps its ignored processes. Core's limiter (`pump.rs`) caps generic events at ten per thread as NVDA's does |
| Class drops in the hook alone, with the class it already read | 138 to 183: `EXCEL7` objects above 0, the IME candidate window's menu events, `Progman` and `Shell_TrayWnd` foregrounds, `MSNHiddenWindowClass` | `win_event.rs`'s `filter` keeps its drops, adds `MSNHiddenWindowClass` and drops the shell's foreground outright; `takes_of_class` (`lib.rs` 214 to 235) goes. The menu-bar focus stays in Core's limiter alone (`pump.rs` 289 to 294), as NVDA's is in its limiter (`orderedWinEventLimiter.py` 59 to 62); the hook's copy goes |
| One foreground read | the callback reads none; the pump's deferral reads it (233 to 263) | the hook's `shown_in_front` read stays the one read (a Verbatim rule of its own, the focus design's "A dialog read once it is shown"); the root's second read and judgement go |
| A destroy keeps only a window object's, with the process from the event's thread | `processDestroyWinEvent` in the callback, no reads (`IAccessibleHandler/__init__.py` 911 to 940) | the hook keeps a destroy of object 0, child 0 only; the listener reads the process from `idEventThread` (`OpenThread`, `GetProcessIdOfThread`), as the old listener did (`crates/verbatim-listener/src/listener/tells.rs` 505 to 511), so a gone window's destroy is no longer lost |
| `ShellForeground` removed | dropped at the callback (164 to 182) | settled from the code: the rewrite's keyboard hook takes a `ForegroundView` that nothing in the rewrite sets (`crates/verbatim-core-shell/src/keys.rs` 45) and reads the window in front itself when it is unset (`verbatim-input-windows/src/hook.rs` 246 to 266); the old listener's use (`tells.rs` 491 to 531) is old-path only. The kind, its hook rule (`win_event.rs`) and its arms in Core (`acceptance.rs` 122, `focus.rs` 165, `kinds.rs`, `what.rs` 925) go |
| The limiter keyed by the event's thread | `(eventID, window, objectID, childID, threadID)`, `threadID` the event's (`internalWinEventHandler.py` 69 to 76, 192) | `pump.rs`'s `Key.thread` is `WinEventTell.thread`; `Owner::Unread` goes |
| The desktop switch's input desktop | `processDesktopSwitchWinEvent` reads `OpenInputDesktop` (786 to 813) | read in the hook's callback as the replay build now does (`event.rs` `win_heard` on `replay`), carried in `WinEvent::DesktopSwitch` |

The hung report stays: the listener still tells `Hung` for a hung window (one `IsHungAppWindow`), since Core judges stalls.

## 8. What the replaced code takes in and gives out

Found by grep over the rewrite's crates for each type and field (`Related`, `Ancestors`, `Descendants`, `Walk`, `Windows`, `Known`, `WalkEnd`, `SetFilters`, `Filters`, `passes`, `ShellForeground`, `takes_of_class`, `adopt`, `WindowOf::`, `Known::Runtime`, `Payload`, `agrees`, `names_its_api`), then each caller and callee followed.

| Old input or output | Who relies on it | Maps to |
| --- | --- | --- |
| `Related { relation, set }` | API matrix (`msaa/step_related.rs`, `common.rs`, `contract/mod.rs`), reader tests, `reader-windows/src/programs/table.rs` 28; no Core caller | `PathFrom` one relation; `UiaControllerFor`; `FirstSelectedItem` to the Excel item (section 6) |
| `Ancestors.until`, `WalkEnd::Met(i)` | Core's focus line (`peer/plan.rs` 375 `of_event`, via `cx.rs` 694), `read_and_commit` (`machinery/focus.rs` 1342), the completion (`plan.rs` 418) | `Stop.before`, `LineEnd::Before(i)` |
| `Ancestors.depth`, `WalkEnd::PlainFrom` | the focus line (`MAX_DEPTH` 64) | `Stop.most` (99, NVDA's), `Edge::PlainFrom` |
| `Ancestors.include_subject` | `completion` (true) | `include_start` |
| `Ancestors.verdicts`, `Windows::Cross { verdicts }`, `with_verdicts` | Core's verdicts | `Batch.verdicts` |
| `Ancestry.probes`, `Descended.probes` | Core writes them as verdicts | `Line.probes`, `Walked.probes` |
| `WalkEnd::Top`, `ProcessBoundary`, `ParentFailed`, `Msaa` | the focus line, the completion, the listener's stop at an MSAA window | `LineEnd::Exhausted`, `Edge`'s variants, unchanged in meaning |
| `focused_above` (`machinery/focus.rs` 1119), `Ancestors` to the top reading states | NVDA's `shouldAllowIAccessibleFocusEvent` | `Ancestors(include_start: false, stop.at: focused)` (site 3), stopping at the first |
| `Descendants { walk: Walk { depth, view, matcher, prune, descend, include_subject, limit, nodes, windows } }` | the dialog (`features/announcement/dialog.rs` 52, Control view, `descend`, Cross), the dump (`machinery/dump.rs` 267, Raw, `Windows::Raw`) | the dialog: site 4's `Subtree`; the dump: `Subtree(Along::Uia { walker: Raw })`, a window subject by an earlier `Read`. `matcher`, `prune` (no production user) go; `limit` and `nodes` become `Budget` |
| `Descended.complete` | nobody (the dialog ignores it: a dialog past 4,096 nodes gives a cut text) | `WalkEnd::Paused`, which Core must handle; the dialog resumes |
| `Descendant.parent`, `root` | the dialog's and dump's tree parse | `Placed.parent`; `root` goes (one start) |
| `found.holds` for a later condition | batch conditions | true when a walk answered a node or met a known one, as today |
| `Known::Runtime`, `Known::Window`, `Identity::known` | no production writer | deleted |
| `WindowOf::TopLevelOf`, `Focused`, `Foreground` | no production writer | deleted; Core's `StartWindow` is the one |
| `Caret.adopt` | always `None` | deleted |
| `Tell { kind, payload, object, window, checked, process }` | Core's intake (`reducer.rs` 1509 to 1587, `machinery/event.rs`), queue merge (`MergeKey`), pump, drain, acceptance, `what.rs`, `thing.rs`, the listener's crew | section 7.1's types; `MergeKey` from `kind()` and the object |
| An MSAA tell's window facts | `pump.rs` 228 (thread), `what.rs` 848 (class), `thing.rs` 134 (root, root owner, class), `focus.rs` 152 to 197 (returns `Unsorted` before reading them) | the event's thread; the drain's read |
| `ListenerAsk::SetFilters(Filters)`, answered `Replied::FiltersSet` once the start's registrations are made; the readiness stage "its listener's first filters are set" (`reducer.rs` 240, 612); `Owner::Filters` and `filters_failed` (1473 to 1485, 1880 to 1885); `features.rs` 414 | Core's startup, which relies on it for "the listener's registrations are made", and the probe feature's tests | the same ask with its payload removed, `ListenerAsk::Registered` answered `Replied::Registered` once the start's registrations are made: Core's readiness and `filters_failed` (renamed `registration_failed`) keep their meaning; `Filters` and the probe feature's filters go; their tests become tests that every kind is told |
| The root's `takes` kind table and destroy shape (`lib.rs` 153 to 211) | every `WinEvent` | the hook's `filter`, whose kinds are the hook's install |
| `ShellForeground` | none in the rewrite (section 7.2) | deleted |
| The listener's per-application probes of the last half second (`lib.rs` 97 to 104) | the UI Automation focus check | unchanged: a copy that can only cost a probe call, outside this design |

What else relied on the old steps, each given a test that passes on the old code first: `WalkEnd`'s six ends through the focus job; `found.holds` after a walk that met a known node and one that answered none; the listener's stop at an MSAA window (`tests/msaa.rs`); the probe test (`tests/msaa.rs` 642).

## 9. Further invalid values removed

Beside sections 3 and 7: `Walk.limit <= nodes` (one `Budget`); `Walk.view` with an MSAA start (a `UiaWalker` only in `Along::Uia`); `Follow.node` and `extra` become `UiaRef` (an MSAA node registered nothing, `execute.rs` 48 to 85); `Matcher::IsAnyOf(_, [])`, `All([])`, `Any([])` take `NonEmpty`; `FindText.limit` and `calls` become `NonZero`. Left to the text design: the text steps' `whole`, `trim`, `char_offset` and `through` combinations.

## 10. Speech

| Sequence | NVDA | Verbatim today | Verbatim after |
| --- | --- | --- | --- |
| Focus A, a state change in the foreground application, focus B, within one pump | "A, B" (the accepted state change ends the focus run, `IAccessibleHandler/__init__.py` 1061 to 1092) | "B" (the filters remove the state change) | "A, B" |
| Return from a UAC prompt, the lock screen or Ctrl+Alt+Delete | the focus, 200 ms after the return | nothing on main (every desktop switch dropped as malformed); the focus on `replay`, which reads the input desktop | the focus, as NVDA, now unwritable otherwise |
| A dialog of more than 4,096 nodes | the whole text | a cut text | the whole text |
| A focus line deeper than 64 ancestors | 99 ancestors, then the desktop | 64, then plain windows | NVDA's |
| Site 34's previous item (when built) | descends one level (`UIAHandler/utils.py` 81 to 95) | not built | the deepest last child, as Dickson ruled: a pending parity difference |
| Every other sequence | | | unchanged |

The parity entry `docs/parity/backends.md` (approved 2026-10-20), which states "A, B" against "B" for the old outpost path, is rewritten by the build as matching NVDA; `docs/design/live-focus.md` section 6.8 is then true. Site 34's entry is added as pending when its item is built.

## 11. Cost

- **Calls per `WinEvent`.** Measured today (`dialog_in_notepad`): 68 or 69 calls per built event, 224 built of 697 callbacks, about 1 ms each, 193 then dropped; 108 of 122 window destroys lost. NVDA's callback makes 2 (`IsWindow`, `GetClassName`). After, per event the hook keeps: its class read and `IsWindow` (2, NVDA's), the window's thread and process (`GetWindowThreadProcessId`, 1) or for a destroy the event thread's process (2), the process's run (`OpenProcess` and its creation time, 2, as `program` reads today), `IsHungAppWindow` (1), and for a desktop switch `OpenInputDesktop` (1): at most 8. The build measures it on the re-made recording.
- **Messages.** Every kind NVDA's pump takes is told, so in `dialog_in_notepad` the listener's tells to Core rise from 51 to about 244 (the 193 now told), each one pipe message (0.1 to 0.3 ms both ways, the round-trip study); Core's limiter drops what NVDA's drops, and the drain's window reads are made only for the events it keeps, as today.
- **Core's thread.** The drain already reads every kept event's windows (1,536 calls in the scenario); no read is added there.
- **Round trips** per site: section 6. A round trip measured 0.89 to 1.17 ms median in debug with recording on. The dialog text takes 4 (about 4 ms) where today takes 1, and its reads per node fall from about ten (225 MSAA property reads, 47 ms of today's 399 ms walk) to NVDA's two.
- **No mechanism is added for speed.** No thread, lock or timer is added.

## 12. Order against the replay build

The replay build (branch `replay`) is landing the raw API traits and rewriting `verbatim-reader-rules-rewrite`'s `event.rs`, `node.rs`, `platform.rs` and `answers.rs`, `verbatim-reader-windows` and `verbatim-live`. Everything here touches those files, so the build starts when it lands, in three parts, each landing whole (memory "No gaps between builds"):

1. The API crates and raw traits (section 2.3) and the duplicates of section 2.2, with the five recordings made again: they change the recording's lines, which part 2's replays need.
2. Typed node references, subjects, properties and matchers (section 3), the typed tells and the listener's fixes (section 7), with Core's drain taking the window facts.
3. The walk kinds' first build (section 6) with site 4.

Nothing starts before the replay build lands; this design's review runs meanwhile.

## 13. Size

| Part | Today (lines) | After (estimated) | NVDA (lines) |
| --- | --- | --- | --- |
| Walk types and executor (`peer/batch.rs`, `peer/step.rs`, `execute.rs`, `node.rs` walks) | about 950 | about 900 first build, 1,050 with the simple view | about 590: relations (330), `simple*` (65), `getDialogText` (96), `setFocusObject`'s loop (80), `shouldAllowIAccessibleFocusEvent` (19) |
| A `WinEvent`'s path to Core (`win_event.rs` 675 and `event.rs`'s `WinEvent` part on `replay`, the root's `takes`, `passes` and filters) | about 1,000 | about 750 | about 285: the callback (127), the limiter (128), `processDestroyWinEvent` (30) |
| Tells (`peer/tell.rs` 267, `peer/window.rs` 219, Core's `event.rs` checks) | about 650 | about 550, the macro included | n/a |

About 1.6 times NVDA's lines for the walks and 2.6 times for the `WinEvent` path, whose remainder is the hook's install, the recording and the typed boundary. Figures to report, not a gate.

## 14. Tests

From the rewrite's "Three kinds of test" (`docs/design/rewrite/design.md`):

- **Unit tests** of each walk kind's executor over the scripted API, one per end, per pause point and per relation, and a walk run in one part and in several giving equal answers; each shown failing first on an executor broken on purpose (one that reads a record twice, or pauses mid-visit). Unit tests of the listener's filter for each class drop and destroy shape. Compile-fail tests: an `Ia2Related` on a `MsaaRef` or `UiaRef`; a `UiaFind` on a `NodeRef`; `path!` of 11 relations; a `WinEvent::DesktopSwitch` without its payload; a text step on a plain window.
- **Replay**: the five recordings, made again after part 1, replay through the new kinds and tells with unchanged speech but for section 10's first row, which the build records a scenario for ("focus A, a state change, focus B").
- **The API matrix**: one row per relation in each API and per walk kind, replacing the `Related` and `Ancestors` rows; one for `ia2_of`.
- **End to end**: the dialog and focus scenarios unchanged; the desktop switch scenario.

## 15. Decisions

For Dickson:

1. **The extension read op's WIT** (item 1, a public contract): the twelve ops of section 4.4 replace `related`, `ancestors` and `descendants` in `docs/design/rewrite/extensions-design.md` and `extension-api-additions.md`. Recommended as written; it follows the kinds he approved, so the question is only whether he wants the WIT text itself reviewed before the build edits the two documents.
2. **`SetFilters` loses its payload** (item 4, a change to a kind of request): it becomes `Registered`, still answered once the listener's start registrations are made, so Core's readiness keeps waiting for them; no kind is added. Recommended: approve; it follows from "every kind NVDA's pump takes is told".

Claude's (Claude, 2026-12-11), each reversible:

- `ByApi` and `MsaaKind` as the one "object in its API" enum at every layer; `Backend` kept as the window verdict.
- Each duplicate's surviving type and crate in section 2.2, and the raw traits' typed arguments of section 2.3 (a change to the recording's lines).
- Matchers per API by `Matcher::Uia`, `Msaa` and `Ia2` branches over a common core.
- `Stop.before` as the one node-to-node comparison inside the reader.
- `Pause.from_depth` for site 4, so a dialog's focused button at the top level does not pause the walk.
- `Earlier<R>` references kept and typed, settling `Subject::Result`.
- `EventKind` generated from the tell enums and taken off the wire.
- The roadmap's 50 citations of the planned traversal design now cite this one, and the skeleton item names the walk kinds.

Found while settling `ShellForeground`, outside this design: nothing in the rewrite sets the keyboard hook's `ForegroundView`; the hook falls back to the window in front.

## 16. The tables

### Facts added or changed

| Fact | Owner | Writers | Readers |
| --- | --- | --- | --- |
| An object's API and whether it is IAccessible2 | the reader's arena record of the object | the reader, once, as it makes the object (`ia2_of`) | Core, from each answer's `NodeRef` variant |
| A paused walk's state | the reader's worker arena, under `IdRef<Paused<K>>` | the executor, as it pauses | the executor, as it resumes |
| A node's record within a request | the request's walk state | the executor, once per property | the walk's tests and its answer |
| A `WinEvent`'s window facts | Core's drain read (`Shell::acceptance`) | Core's shell | the drain's acceptance, `Thing::told`, `chosen_told` |
| A `WinEvent`'s thread | the tell | the hook (`idEventThread`) | Core's limiter |
| The kinds told | the hook's install (`LISTENER_KINDS`) | none at run time | the hook |
| Core's verdicts | Core | Core, as each request is sent | the walk, per request |

No fact is held twice: the MSAA tell's window facts move from the tell to the drain's read alone (grep: `tell.window` keeps no MSAA reader after section 8's rows); `Filters` has no copy left; the IA2 answer lives in the arena and the reference's variant, which is its reading, not a copy that can change (an object's IAccessible2 interface does not come and go).

### Decisions made outside Core's running job

| Decision | Made by | Facts | Sees them in order? |
| --- | --- | --- | --- |
| A node's `stop.at`, `enter`, `pause` | the reader | that node's properties | yes, it reads them |
| `Stop.before` | the reader | Core's nodes as sent | as of the request; Core judges the end at its turn and reads again if a commit replaced its line, as today |
| Where a pause falls | the reader | the budget and `pause` | yes |
| A crossed window's API | the reader | hung state, class, Core's verdicts, a probe | as today (`api_of`) |
| A `WinEvent`'s class drop, its window object's show in front | the hook | the window's class; the foreground | yes; the show rule is the focus design's marked guess, which can only delay speech |

### Mechanisms added for speed

None.

### Lifecycle states added and removed

Added: the paused walk (two kinds only, held in the worker's arena). Removed: the listener's filters (the startup ask stays, as `Registered`); `Descended.complete`; the MSAA tell's window facts carried from callback to drain.

### States: invalid values each new type can hold

| Type | Invalid value | Why a type does not remove it |
| --- | --- | --- |
| `IdRef<UiaNode>` and its kin on the wire | an id the arena holds as another kind | the wire carries a number; only a defect writes it, answered `NotHeld::WrongKind` |
| `Stop.before` | a node of another reader generation | a dynamic fact, answered as not met, as today (`links.rs` 787 to 801) |
| `UiaCondition` | a condition UI Automation refuses (a value of another type than the property's) | built by typed constructors per property; the wire form parsed once at `Batch::new` |
| `Matcher::Uia(..)` in a walk that meets no UI Automation node | none invalid: it does not match | |
| `Budget`, `Steps`, `Depth`, `Path`, `Count` | none: private fields, bounded constructors | |
| `WinEventTell.ids.window` | a window gone by the drain | a dynamic fact: the drain's read answers it gone, as NVDA's `shouldAcceptEvent` sees |

### Order

| Rule | Kept by |
| --- | --- |
| A walk resumes at most once, only after it paused | `Paused<K>`: not `Clone`, consumed by `Resume`; the reader removes the state as it resumes |
| A property of a node is read at most once per request | the node's record |
| A pause falls only before a relation step, never inside a visit | one check point in the executor |
| An IAccessible2 query only after the object is proven IAccessible2 | `Ia2Api` takes `I2`, made only by `ia2_of` |
| A `WinEvent`'s facts are read after it is drained, never before | the tell has no field for them |

### Threads

| Resource | Used on | Blocked on | Dropped on |
| --- | --- | --- | --- |
| The COM objects a paused walk holds | the worker that walked them | that worker | that worker's arena; a release goes to a thread allowed to block, as kept nodes do |
| The live `Ia2` object (`IAccessible2` and its `IAccessible`) | the worker that made it | that worker | as any held object |
| The hook's class and process reads | the hook thread | nothing that sends an application a message | |

No thread is added.

### Lifetimes

| Resource | Owner | Until |
| --- | --- | --- |
| A paused walk | the worker's arena | Core drops its reference or resumes it, or the worker or reader ends |
| A node's record | the request's walk state | the request's end, or the paused walk's |
| An anchor | its text's table in the arena | Core drops it or the text's node is released |

### Failures

| Failure | Becomes |
| --- | --- |
| A relation's call fails or its object is gone | the relation gives none: `Reached::Missed`, a line's next step, a subtree's child left out |
| A parent read fails | `Edge::ParentFailed` |
| A property read fails | `Reading`'s `NoAnswer`, absent to a test, as today |
| `ia2_of` fails or answers a null | not IAccessible2, as NVDA treats a failed or null `QueryService` (`IAccessibleHandler/__init__.py` 340 to 346) |
| A `Resume` of a released or unknown walk | `NotThere` |
| The event thread's process cannot be read for a destroy | the destroy is not told, logged |
| The drain's window read fails | the event dropped `Unread`, as today |

### Test tools

| Tool | Can produce what reality cannot | Cannot produce what reality can |
| --- | --- | --- |
| The scripted API | a cycle in a tree, a tree changing between pause and resume in ways no application does; an IAccessible2 object at a simple child | timing between a pause and its resume, which the recordings carry |
| Replay over recordings | none: it answers only recorded calls | calls no recording made, which the matrix and end-to-end runs cover |
