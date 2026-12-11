# The typed protocol: walk kinds, typed nodes and tells, the listener's fixes, one type per concept

This design replaces the walking steps of Core's protocol (`Related`, `Ancestors`, `Descendants`) with small walk kinds; makes the protocol's invalid values unwritable, nodes, answers and tells typed by their API and source; ports the listener's handling of a `WinEvent` from NVDA; and leaves one type per concept across every crate of the rewrite, the API crates included. Dickson approved its three parts on 2026-12-11; everything else here is for review before it is built (Claude, 2026-12-11).

Site numbers are those of the audit of NVDA's 39 object-tree traversals (sections A1 to A7 for the relations, 1 to 39 for the walks), which the roadmap's items cite. Section 6 lists every site with its kinds and round trips.

## Assessment

- **Duplicate types.** A script lists every struct, enum, trait and type alias in the rewrite's crates (2,299 definitions, `replay` branch at 161fcaa91 for the reader crates, `verbatim-raw`, `verbatim-recording` and `verbatim-live`) and groups them by concept (section 2). Sixteen concepts have more than one representation. The worst are: a node's API, written six times; a UI Automation tree step, five times; Windows' window reads written as two traits over the same calls (`RawWindows` beside `WindowsApi`); a process's raw answer twice (`ProcessRaw` beside `ProcessApi`); `accNavigate`'s direction as an `i32` in the raw trait and an enum in the reader. For each, section 2 names the one type that stays, its crate by tier, and what each copy becomes.
- **The API crates.** The raw traits in `verbatim-raw` take windows, threads, processes, `accNavigate` directions, `GetAncestor` flags and property ids as bare integers. Section 2.3 types them, with the argument types moved into `verbatim-raw` itself, which `verbatim-model` then re-exports (section 2.1 says why). An IAccessible2 object is a type of its own that converts into an MSAA object with no call.
- **Walk kinds.** Thirteen kinds, each one round trip and each an extension read op (section 4). Each kind is generic over the tree it walks, so its answer holds the reference type of that tree: a walk along a UI Automation walker answers `UiaRef`s and cannot answer an MSAA edge. Relations are split by where NVDA defines them: the five with simple forms, those of every API, the one of MSAA's group box. A test inside the reader looks at one node; every test comparing nodes is Core's, except comparison with nodes Core names. 31 of the 39 sites take one round trip; eight take a fixed two to five (section 6).
- **Typed values.** Node references are an enum by API in which IAccessible2 is a kind of MSAA object; subjects carry their sealed forms by reference type, so a window read in the wrong API, a sealed IAccessible2 object or a backend beside a verdict cannot be written. A paused walk is a reference that is not `Clone` and is moved into `Resume`. Text positions name their text by their own variant. Answer indexes are parsed once against the request. Section 17 lists every type with the invalid values tried against it.
- **The listener.** A `WinEvent` tell carries the event's own arguments and nothing read for it but what NVDA's callback reads; Core's drain reads the window's process and hung state, as NVDA's pump does. Calls in the hook fall from 68 measured per built event to 2 (3 for an end on the desktop or a desktop switch), NVDA's own; a destroy reads nothing. Every kind NVDA's pump takes is told, six more than today, and `SetFilters` is replaced by the existing `Barrier`. The listener's sends follow NVDA's pump request, so Core wakes for `WinEvent`s about as often as NVDA's pump runs (section 11).
- **Decisions.** Three remain for Dickson (section 15): the extension read op's WIT, moving process opening and exit from the listener to Core's shell (NVDA's application module handling), and the listener's send timing. The rest are Claude's, each marked.

## 1. Rulings and inputs

- Dickson, 2026-12-11: the walk kinds as listed in section 4, each one round trip and each an extension read op; `Path` of at most 10 relations, unbuildable over 10; the rule that a test in the reader looks at one node; the first build carries only what today's callers and site 4 need, with every deferred kind complete enough here to build from.
- Dickson, 2026-12-11: typed values from the audit of invalid values; the node reference by API; the IA2 test once per object, carried in every answer; one tell type per source and kind; the stale `Backend` doc corrected.
- Dickson, 2026-12-11: an IAccessible2 object is an MSAA object, so every operation that takes an MSAA node takes an IAccessible2 node, and an IAccessible2-only operation takes only an IAccessible2 node; the same at the API crates.
- Dickson, 2026-12-11: a `WinEvent` tell carries no window facts, changing ADR 0003's ruling of 2026-11-12 that a tell carries the window facts the acceptance test reads; Core reads them at the drain.
- Dickson, 2026-12-11: `Container` in the focus line, once the `WindowRoot` item ports A7; site 34's previous descends to the deepest last child.
- Dickson's scope condition, 2026-12-11: the duplicate-type check covers every crate of the rewrite, the listener and the API crates included, not the old crates (`verbatim-core`, `verbatim-outpost`, `verbatim-listener`), which are being deleted. One trait per boundary.
- The coordinator's rulings on the review, 2026-12-11: no call NVDA never makes; a `WinEvent` tell carries the event's own arguments and only what NVDA's callback reads, plus what NVDA's pump reads for that kind where that is cheapest without repeating Core's drain; no process field and no creation-time read on the tell; a destroy reads nothing; `RawWindows`, `ProcessRaw` and `ProcessState` merge into the API traits; a paused walk's reference is moved into `Resume`; `Barrier` is used if it covers the startup's need; the listener's wake-ups are kept to NVDA's.
- The replay build (`docs/design/recording.md` on branch `replay`, "The replay build's amendment"): the readers' decisions run in neutral code over raw API traits declared once by `api!` in `verbatim-raw`, re-exported by `verbatim-recording`; it is landing now and touches the same reader files (section 12).
- `CLAUDE.md`, "Design principles" and "The principles in code"; `REVIEW.md`, "Reviewing a design" (section 16 holds its tables).

## 2. One type per concept

### 2.1 Method and crates

`tp/types.py` in the session's scratchpad lists every `struct`, `enum`, `trait` and `type` in `verbatim-model`, `verbatim-core-rewrite`, `verbatim-core-shell`, `verbatim-core-shell-logic`, `verbatim-listener-logic-rewrite`, `verbatim-outpost-logic`, `verbatim-outpost-logic-rewrite`, `verbatim-uia`, `verbatim-uia-rops`, `verbatim-ia2`, `verbatim-win32` and `verbatim-process` on main, and `verbatim-reader-rules-rewrite`, `verbatim-reader-windows`, `verbatim-raw`, `verbatim-recording` and `verbatim-live` on `replay` at 161fcaa91, then groups them by eleven concept patterns (API, relation, property, role, state, event kind, object reference, window, process and thread, view and condition, miss and failure) and by names shared across crates; each group was read, and each trait's methods were compared with every other trait's. The rewrite's listener is `verbatim-listener-logic-rewrite` with its Windows half in `verbatim-reader-windows`; `verbatim-outpost-logic` still uses the old `verbatim_model::tell` and is on the old path only.

Where each type lives, by `xtask/src/tiers.rs`:

- **The raw calls' argument and answer types live in `verbatim-raw`.** It is platform-neutral (`tiers.rs` 69) and depends on serde alone; the raw traits it declares can take only types of crates it depends on. It gains `WindowHandle`, `ThreadId` and `Pid` (moved from `verbatim-model`), `NavDir`, `Ancestor`, `GuiThreadOf`, `UiaPropertyId` and `UiaAttributeId` beside its existing `TreeStep`, `Endpoint`, `TextUnit`, `TextField` and `Reached`. `verbatim-model` gains the edge to `verbatim-raw` and re-exports the three ids at their present paths, so no user of them changes. Both crates are neutral, so the edge is allowed ("A platform-neutral crate reaches only platform-neutral workspace crates", `tiers.rs` 17), and there is no cycle, since `verbatim-raw` depends on no workspace crate but `workspace-hack`. The other direction, `verbatim-raw` depending on `verbatim-model`, is rejected: it would put the whole protocol under the crate that fixes a recording's lines, so a change to a protocol type could change a recording's lines unseen.
- A type that crosses a process boundary, or that neutral code and a Windows crate share and the raw calls do not take, lives in `verbatim-model`. Logic-tier types stay in their logic crate.

### 2.2 The duplicates and what stays

| Concept | Copies today | Stays, and where | What each other copy becomes |
| --- | --- | --- | --- |
| The API an object is read through | `Backend` (`verbatim-model/src/tree.rs` 12); `answers::Api` (`verbatim-reader-rules-rewrite/src/answers.rs` 55); `node::Api` and `ApiChoice` (`node.rs` 112, 122); `values::Object<P>` (`values.rs` 59); `event::Object<E>` (`event.rs` 117); the tell's `Told` (`peer/tell.rs` 44); `Identity`'s `Which` (`peer/identity.rs` 36) | `Backend` in `verbatim-model`, as the value of Core's verdict on a window (Uia or Msaa: a window's choice, never IA2, which is per object). One generic enum `ByApi<U, M, W>` in `verbatim-model` for "an object in its API" (section 3.1), with `MsaaKind<A, I>` for IAccessible2 under MSAA | `answers::Api` becomes `Backend`. `node::Api` and `ApiChoice` stay as the reader's decision states (plain, decided, to probe), now `Option<Backend>` and its probe, named `WindowApi`. `values::Object<P>`, `event::Object<E>`, the arena's `HeldObject` and `NodeRef` are each `ByApi` over their own handles. `Which` is derived from `NodeRef`, never stored |
| Windows' reads of windows | `WindowsApi` (`verbatim-raw/src/api.rs` 860 to 895, 16 calls); `RawWindows` (`verbatim-reader-rules-rewrite/src/answers/windows.rs` 52, the same calls and `process`), with impls in `composed.rs` 1051 (an adapter over `WindowsApi`), `verbatim-scenario-replay/src/untyped.rs` 203 and `verbatim-win32/src/system_windows.rs` 61 | `WindowsApi` in `verbatim-raw`, its arguments typed by section 2.3 | `RawWindows` and its three impls deleted. Core's shell's `Composing<R>` takes `R: WindowsApi` as the readers' platform does; the live impl is `verbatim-live`'s, the replay's `Replayed`'s; the untyped replay goes with the untyped recording |
| A process's raw answer | `ProcessApi` (`verbatim-raw/src/api/others.rs` 13 to 19: open, exit code, created, image); `ProcessRaw` and the parse `ProcessState` (`answers/windows.rs` 100 to 140) | `ProcessApi`; the parse stays as one neutral function over its answers, its result Core's shell's process record (section 7.3) | `ProcessRaw` deleted. `ProcessApi::created` goes (NVDA never reads a creation time); `exit_code` becomes `alive`, NVDA's zero wait (`appModuleHandler.py` 609 to 620) |
| A UI Automation tree step | `api::uia::TreeStep` (`verbatim-raw`); `platform::Walk` (reader); `verbatim_uia::Step` (`shape/by_id.rs` 39); `shape::Direction` (`verbatim-uia/src/shape/mod.rs` 578); `NavigationDirection` (`verbatim-uia-rops/src/opcode.rs` 351) | `TreeStep` in `verbatim-raw`; the protocol's `Step` (section 4.2) is its five moves, `Normalize` being its own kind | `Walk` and `verbatim_uia::Step` deleted, their users taking `TreeStep`. `shape::Direction` is used only by `verbatim-uia-rops` and `verbatim-ia2`'s old batch: deleted with them or replaced by `TreeStep`. `NavigationDirection` stays as the remote operations' opcode operand, made from `TreeStep` by one `TryFrom` |
| An `accNavigate` direction | `navdir: P<i32>` in `MsaaApi::navigate`; `platform::Direction` (reader `platform.rs` 345); `NavigateDirection` (`verbatim-ia2/src/acquire.rs` 1323, old path) | `NavDir` in `verbatim-raw` | `platform::Direction` deleted; `acquire.rs`'s goes with the old outpost |
| A `GetAncestor` flag | `which: P<u32>` in `WindowsApi::ancestor`; the reader's `Ancestor` (`platform.rs` 313) | `Ancestor` in `verbatim-raw` | the reader takes it from there |
| A walk relation of the protocol | old `batch::Relation`, re-exported by `peer/batch.rs` 22 | `Step`, `Relation` and `MsaaRelation` (section 4.2) | old one stays only on the old path. Same-name, different fact: `peer::objects::Relation` (a window's relation to another) becomes `WindowRelation`; Core's `work::Relation` (which window a focus starts from) becomes `StartWindow` |
| The window a focus read starts from | `WindowOf::Focused`, `WindowOf::Foreground` (`peer/batch.rs` 92, no writer); Core's `work::Relation` (`machinery/work.rs` 207) | Core's, renamed `StartWindow`, read by Core's shell | `WindowOf` deleted; a window subject is the handle itself (section 3.3) |
| A text endpoint; a text unit of the raw API | `api::uia::Endpoint` and `TextUnit` (`verbatim-raw`); reader `End` and `RangeUnit` (`platform.rs`); `verbatim_uia::text::Endpoint` | the `verbatim-raw` pair | reader `End`, `RangeUnit` and `verbatim_uia::text::Endpoint` deleted. The model's `text::TextUnit` stays: Core's unit, with NVDA's sentence, a different set |
| An MSAA text field | `api::msaa::TextField` (`verbatim-raw`); `verbatim_ia2::TextField` (`accessible.rs` 394) | `verbatim-raw`'s | `verbatim-ia2` takes it; `verbatim-live`'s mapping (`lib.rs` 564) goes |
| What `accNavigate` and its kin reached | `api::msaa::Reached<O>`; `verbatim_ia2::Reached` (`accessible.rs` 408) | `Reached<O>` in `verbatim-raw` | `verbatim-ia2` answers `Reached<Accessible>`; the mapping at `verbatim-live/src/lib.rs` 555 goes |
| A message sent to a window and its misses | `api::msaa::Sent` (Answer, Failed, Gone, Abandoned); `verbatim_ia2::Unanswered` (`window.rs` 61: Gone, Failed, Abandoned) | `Sent`'s three misses, as `SentMiss` in `verbatim-raw` | `verbatim-ia2` returns `Result<isize, SentMiss>`; the mapping at `verbatim-live/src/lib.rs` 706 goes |
| A UI Automation condition | `platform::Condition` (reader `platform.rs` 175: Raw, Control, Property(i32, Value), Not); old `batch::View` (Raw, Control) | `UiaCondition` in `verbatim-model`, its leaves typed properties, with no view variant (section 4.2) | the reader's `Condition` is that type; the views are `UiaWalker`'s; `View` goes with `Descendants` |
| A window handle | `WindowHandle(pub u64)` (`verbatim-model/src/event.rs` 52), 0 writable; `isize` in every raw trait, `RawWinEvent.hwnd`, `WinEvent.hwnd`, `FilterReads`; win32's `GuiThread` against the reader's `ThreadWindows` | `WindowHandle(NonZeroU64)` in `verbatim-raw`, private, `WindowHandle::new(isize) -> Option<Self>` the one parse; raw traits take `WindowHandle` and answer `Option<WindowHandle>` where Windows answers 0 | the `TODO(old crates)` at `event.rs` 45 is done for the rewrite's crates; `GuiThread` replaced by `ThreadWindows` |
| A thread, a process, a run | `ThreadId(NonZeroU32)`, `Pid`, `ProcessKey`, `ProcessRun` (model); `u32` threads and pids in `WindowsApi::owner`, `gui_thread`, `console_host`, `ProcessApi::open`, `WinEvent.thread`; `ServingProcess` and `ServedBy`; win32's `Serving`, `Served` | `ThreadId` and `Pid` in `verbatim-raw`, `ProcessKey` and `ProcessRun` in the model; the raw traits take `ThreadId` and `Pid` and answer `Option` of them for Windows' 0 | win32's `Serving` and `Served` stay its raw reads only. `ProcessRun.created` becomes the shell's generation of its open handle (section 7.3) |
| An event's kind | `EventKind` (`verbatim-model/src/event_kind.rs` 13); the hook's `WinEventKind` (`verbatim-reader-rules-rewrite/src/win_event.rs` 157); the tell's `Payload` beside it | the per-source event enums of section 7.1, each variant carrying its payload, declared once by one macro that also generates the fieldless `EventKind` and its table row | `EventKind` becomes generated, never written by hand and never on the wire; `WinEventKind` becomes the generated `WinEvent`'s kind, its hook-only `DesktopName` a variant of the hook's install, not of an event; `Payload` deleted |
| An element's identity | `ElementKey` (`peer/tell.rs` 91) and `Identity::element`'s own non-empty check; `RuntimeId` | `ElementKey` | `Identity` holds the `NodeRef`'s key and no rule of its own |
| A miss of a read | `Reading = Result<Option<Value>, NoAnswer>` answering `Ok(None)` for "not of this API" (`peer/read.rs` 14) | `Reading` for "has none"; "not of this API" unwritable (section 3.2) | the 13 UI Automation-only and 6 MSAA-only `Ok(None)` answers go |

Types sharing a name with no shared fact (`Heard` 9 times, `Object` 12, `Element` 12, `Kind`, `Key`, `Read`, `Value`, `Condition` as type aliases inside `api!`, and the rest) are left, as the earlier audit judged its 36 same-name groups. Pairs reviewed and kept as a boundary's raw form and its one parse: the reader's `Value` of the raw `Raw`; a walk's wire answer and Core's parsed answer (section 4.2); `UiaPropertyId` and the table's `UiaProperty` (section 3.2). `StateSet` and `Role` have one representation each, `verbatim-uia`'s `RoleCore`, `States` and `RawUiaStates` being old-path or `mockapp` only.

### 2.3 Invalid values in the API crates and the raw traits

| Type or call | Invalid value it takes | Type that removes it |
| --- | --- | --- |
| `Objects::Object`, `MsaaApi` | an IAccessible2 call has no object type, so a port of IA2 would take any MSAA object | `Objects` gains `type Ia2: Clone + Debug` with `fn msaa(ia2: &Self::Ia2) -> Self::Object` (no call: the live type holds the `IAccessible2` beside its `IAccessible`). `MsaaApi` gains `ia2_of(object: Ob) -> Result<Option<I2>, P<i32>>`, NVDA's `QueryService` (`nvda/source/IAccessibleHandler/__init__.py` 326 to 348). A new `Ia2Api` takes `I2` only. Every `MsaaApi` call takes `Ob`, which an `I2` gives by `msaa` |
| `MsaaApi::ia2_of` on a simple child | NVDA never queries IA2 for a child id other than 0 (#2558, 335 to 337) | unwritable: an `Ob` is an `IAccessible` at `CHILDID_SELF`; a simple child exists only in neutral code as `MsaaObject::Child { of: O, id: SimpleChild }`, which holds no `Ob` of its own to give `ia2_of` |
| any `UiaApi` call | an MSAA object | already unwritable: `El` and `Ob` are separate shapes |
| `MsaaApi::navigate(navdir: P<i32>)` | any integer | `P<NavDir>` |
| `WindowsApi::ancestor(which: P<u32>)` | any integer | `P<Ancestor>` |
| `WindowsApi::gui_thread(thread: P<u32>)`, 0 meaning the foreground thread | a thread 0 that means something else | `P<GuiThreadOf>`, `Foreground` or `Of(ThreadId)` |
| `window: P<isize>` (`WindowsApi`, `UiaApi::element_from_handle`, `provider_probe`, `MsaaApi::object_from_event`, `send_message`) | 0 | `P<WindowHandle>`; answers stay raw where Windows can answer 0 (`foreground`, `ancestor`, `ghost_of`), parsed to `Option<WindowHandle>` by neutral code |
| `UiaApi::cached`, `current`, `property_condition`, `cache_request(properties: P<Vec<i32>>)`, `current_elements(property: P<i32>)` | an integer that is no property id | `P<UiaPropertyId>`, the raw id beside the table: a newtype of UI Automation's `PROPERTYID`, made from the table's `UiaProperty` by `From` or from a number for an id the table lacks (`NativeWindowHandle` in the base cache request). A number cannot be refused by type, since UI Automation registers property ids at run time (`IUIAutomationRegistrar::RegisterProperty`); an id it does not know is its own `E_INVALIDARG`, which the call's `Result` already carries |
| `UiaApi::attribute_value(attribute: P<i32>)` | as above, for text attributes | `P<UiaAttributeId>`, the same shape |
| `WindowsApi::owner -> (u32, u32)`, `console_host(client: P<u32>)`, `ProcessApi::open(pid: P<u32>)` | 0 for none, as an argument | arguments `ThreadId` and `Pid`; answers `Option` of them |
| `verbatim_ia2::Accessible::of_event(hwnd: isize, ..)` | window 0 | `WindowHandle` |

The recording's lines change with these types (`WindowHandle` serializes as its number; `NavDir` and `Ancestor` as names). No old recording is kept compatible (memory "No old-dump compatibility"); the five recordings are made again (section 14).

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

pub type NodeRef = ByApi<UiaRef, MsaaRef, PlainRef>;
pub type UiaRef = IdRef<UiaNode>;
pub type MsaaRef = MsaaKind<IdRef<MsaaNode>, Ia2Ref>;
pub type Ia2Ref = IdRef<Ia2Node>;
pub type PlainRef = IdRef<PlainWindow>;

impl From<Ia2Ref> for MsaaRef { fn from(r: Ia2Ref) -> Self { MsaaKind::Ia2(r) } }
impl From<MsaaRef> for NodeRef { fn from(r: MsaaRef) -> Self { ByApi::Msaa(r) } }
impl From<UiaRef> for NodeRef { fn from(r: UiaRef) -> Self { ByApi::Uia(r) } }
impl From<PlainRef> for NodeRef { fn from(r: PlainRef) -> Self { ByApi::Window(r) } }
```

- The reader tests IAccessible2 once, as the object is made (`ia2_of`), keeps the answer with the object in its arena, and answers every node with its variant. Core never asks.
- A step taking an MSAA node takes `Subject<MsaaRef>`, which an `Ia2Ref` gives by `From`; a step taking IAccessible2 only takes `Subject<Ia2Ref>`; a step valid for every API takes `Subject<NodeRef>`.
- On the wire an `IdRef` stays its number (`serde(transparent)`) and the variant tag carries the API. The arena answers a reference of the wrong kind `NotHeld::WrongKind`, a defect, as today (`arena.rs` 200 to 204): only a defect reaches it.
- `ByApi` is also the reader's live object (`values::Object<P> = ByApi<P::Element, MsaaKind<MsaaObject<P::Object>, P::Ia2>, WindowHandle>`), the event's object and the arena's held object, so one enum names the concept at every layer.

### 3.2 Properties, reads and matchers per API

- `PropertyId` stays the one table (`verbatim-model/src/property.rs`). Each entry already says which APIs read it; `ia2` reads are added by the IAccessible2 item. Three parsed newtypes are made only from ids whose entry has that API's read: `UiaProperty`, `MsaaProperty` (which IAccessible2 objects read too) and `Ia2Property`. `UiaProperty` converts into the raw `UiaPropertyId` by `From`; no table is written twice.
- A read set is `ReadSet<R>`, typed by the reference type it is read from: `ReadSet<UiaRef>` holds common ids and `UiaProperty`s, `ReadSet<MsaaRef>` common ids and `MsaaProperty`s, `ReadSet<Ia2Ref>` those and `Ia2Property`s, and `ReadSet<NodeRef>` common ids with one list per API, each read only from a node of its variant. A UI Automation read on a walk that can answer only MSAA nodes cannot be written, and "not of this API" is never asked, so `Ok(None)` again means "has none".
- `Matcher` tests only common ids, plus `Matcher::Uia(Box<UiaMatcher>)`, `Matcher::Msaa(..)`, `Matcher::Ia2(..)` whose branch holds for a node of that API alone and tests that API's ids; a node of another API does not match it, as NVDA's class-specific tests do not run on another class.
- `Matcher::Is` is typed by value: Core writes `Matcher::is::<props::Role>(Role::Dialog)`; the wire form `Is(PropertyId, PropertyValue)` is parsed at `Batch::new` with `value.kind() == id.entry().kind`, and an extension's TOML matcher by the same parse, into a private-field `Is` that only the typed constructor and the parse make.

### 3.3 Subjects, counts, budgets and text positions

```rust
/// What a reference type's subject may be, besides a node and an earlier answer.
pub trait Ref { type Sealed; }
impl Ref for UiaRef  { type Sealed = SealedUia; }
impl Ref for MsaaRef { type Sealed = SealedMsaa; }
impl Ref for Ia2Ref  { type Sealed = Never; }          // no sealed IAccessible2 object exists
impl Ref for PlainRef { type Sealed = WindowHandle; }   // today's Subject::Plain
impl Ref for NodeRef { type Sealed = SealedNode; }

pub enum Subject<R: Ref> { Node(R), Earlier(Earlier<R>), Sealed(R::Sealed) }

pub enum SealedUia { Token(IdRef<Token>, Seal), Window(WindowHandle) }      // the window's element
pub enum SealedMsaa { Event { ids: MsaaIds, redirect: Redirect }, Window(WindowHandle) } // its client object
pub enum SealedNode { Uia(SealedUia), Msaa(SealedMsaa), Plain(WindowHandle), Focus(Seal) }
pub enum Earlier<R> { Answer(StepPlace<R>), Item { of: StepPlace<R>, index: u32 } }
pub enum Never {}

pub struct Budget(NonZeroU16);   // at most MAX_NODES (4,096): nodes reached before a pause
pub struct Steps(NonZeroU8);     // at most 100, NVDA's focus-line count
pub struct Depth(NonZeroU8);     // levels below a subtree's start
pub enum Count { Units(Bounded<1, 32>), Whole(Bounded<1, MAX_WHOLE_UNITS>) }

pub enum TextPos { Caret(TextRef), Start(TextRef), End(TextRef), Anchor(AnchorRef) }
```

- Today's `Subject` maps: `Node` to `Node`; `Token` to `SealedUia::Token`; `Msaa { ids, redirect }` to `SealedMsaa::Event`; `Window { which: Handle(h), backend, visible }` to `SealedUia::Window(h)` or `SealedMsaa::Window(h)`, the backend being the subject's type, so a window read in one API and named for another cannot be written, and no backend is held beside `Batch.verdicts`; `visible` goes (every writer writes `false`: `dump.rs` 268, `focus.rs` 1093, 1238, 1447, `plan.rs` 419); `Plain` to `Subject<PlainRef>::Sealed`, which no text step, `Activate` or `TakeFocus` takes; `Focus` to `SealedNode::Focus` (its answer may be of any API, `execute.rs` 807); `Result` and `Item` to `Earlier`.
- `StepPlace<R>` is made only by `Plan::add`, from a step whose answer holds `R`; that settles `Subject::Result`: references stay, typed by the plan. An `Earlier::Item`'s index past its list is a run-time fact (the list's length is the reader's), answered `NotThere`.
- A text position names its text by its own variant: a caret, start or end by the `TextRef`, an anchor by itself, since the reader keeps each anchor in its text's own table and knows its text. A position of one text paired with another text cannot be written. A text step takes one `TextRef`, today a `UiaRef` (`TextRef = UiaRef` until the IAccessible2 text item adds `Ia2Ref`).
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
| a fixed chain of attributes ending at one object (`obj.parent.parent.next.lastChild`, `simpleNext`, `labeledBy`, `activeChild`) | `PathFrom` |
| a group box's `_getNextSkipWindows` | `MsaaRelated` |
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
| the child of a text range at a position (`getChildren` on a range with `rangeFromChild`) | `ChildAt` |
| properties of objects already named | `Read` |

A test NVDA's loop makes on one node goes in the kind's `stop.at`, `enter` or `pause`; a test on two nodes (a sibling, the start, a parent) is Core's, over the answer, except a comparison with a node Core names (`Known`), which only the reader can make since only it holds the live objects; a read NVDA makes only after such a test is one more request for the whole walk, never one per node.

### 4.2 The types

```rust
/// The tree a walk sees, and so the reference type of its answers.
pub trait Tree { type Ref: Ref; type Edge; type Crossed; }
/// NVDA's relations, each object in its window's API (`correctAPIForRelation`).
pub struct RawTree { pub from: Subject<NodeRef> }
/// NVDA's simple view (section 4.6).
pub struct SimpleTree { pub from: Subject<NodeRef>, pub view: SimpleView }
/// A UI Automation walker, from a UI Automation node only.
pub struct UiaTree { pub from: Subject<UiaRef>, pub walker: UiaWalker }
// RawTree and SimpleTree: Ref = NodeRef, Edge = Edge, Crossed = Vec<Probe>
// UiaTree: Ref = UiaRef, Edge = UiaEdge, Crossed = ()

pub struct SimpleView { unavailable: Matcher, content: Matcher }   // private; Core's one port writes it
pub enum UiaWalker { Raw, Control, Where(UiaCondition) }
/// Property conditions only: the raw and control views are UiaWalker's.
pub enum UiaCondition { Property(UiaIs), And(NonEmpty<UiaCondition>), Or(NonEmpty<UiaCondition>), Not(Box<UiaCondition>) }

/// What a walk reads of each node it answers, read lazily: a property is read
/// when a test first needs it, at most once per node per request.
pub struct Reads<R> { pub always: ReadSet<R>, pub when: Vec<(Matcher, ReadSet<R>)> }

/// How a line of nodes ends.
pub struct Stop {
    /// Before a node Core names, by NVDA's equality; the met node is not answered.
    pub before: Vec<Known>,
    /// At the first node that matches, which is answered.
    pub at: Option<Matcher>,
    /// NVDA's bound, where it has one.
    pub most: Option<Steps>,
}

/// The five moves with simple forms (`NVDAObjects/__init__.py` 982 to 1046).
pub enum Step { Parent, Next, Previous, FirstChild, LastChild }
/// The relations NVDA's base `NVDAObject` defines, valid in every API (section 4.5).
pub enum Relation { Step(Step), Container, Child(u16), LabelledBy, ActiveChild }
/// Relations NVDA defines only on an MSAA class.
pub enum MsaaRelation { NextSkipWindows }
/// At most 10: `path![Parent, Next]` checks the count at compile time;
/// `TryFrom<Vec<_>>` at run time, in deserialization and in an extension's parse.
pub struct Path<S>(ArrayVec<S, 10>);

PathFrom::Raw { from: Subject<NodeRef>, path: Path<Relation>, reads: Reads<NodeRef> } => Reached<NodeRef>
PathFrom::Simple { from: Subject<NodeRef>, view: SimpleView, path: Path<Step>, reads: Reads<NodeRef> } => Reached<NodeRef>
MsaaRelated { from: Subject<MsaaRef>, relation: MsaaRelation, reads: Reads<NodeRef> } => Option<NodeRead<NodeRef>>
UiaControllerFor { from: Subject<UiaRef>, reads: Reads<UiaRef> } => Vec<NodeRead<UiaRef>>
Ia2Related<K: Ia2Relation> { from: Subject<Ia2Ref>, reads: Reads<MsaaRef> } => K::Answer
    // ControllerFor and ErrorMessage: Option<NodeRead<MsaaRef>>; Details: Vec<NodeRead<MsaaRef>>

Ancestors<T: Tree> { up: Up<T>, include_start: bool, stop: Stop, reads: Reads<T::Ref> } => Line<T>
pub enum Up<T> { Parent(T), Container(RawTree) }   // container only in NVDA's raw relations
Siblings<T: Tree> { along: T, direction: Direction, stop: Stop, reads: Reads<T::Ref> } => Line<T>
FirstChildren<T: Tree> { along: T, stop: Stop, reads: Reads<T::Ref> } => Line<T>
DocumentOrder<T: Tree> { along: T, way: Way, within: Option<Known>, stop: Stop, reads: Reads<T::Ref> } => Line<T>
Flow { from: Subject<Ia2Ref>, direction: Direction, stop: Stop, reads: Reads<MsaaRef> } => Line<Ia2Flow>
pub enum Direction { Forward, Back }
/// Whether the start lies past the position (forward) or before it (back),
/// NVDA's `goneNextOnce` and `gonePreviousOnce` (`UIAHandler/browseMode.py` 352, 456).
pub enum Way { Forward { start_past: bool }, Back { start_before: bool } }

Subtree<T: Tree> { along: T, enter: Matcher, levels: Levels, order: Order, reads: Reads<T::Ref>, budget: Budget }
    => Walked<T>
pub struct Levels { depth: Option<Depth>, pause: Option<Pause> }   // private; Levels::new refuses from_depth > depth
pub struct Pause { pub at: Matcher, pub from_depth: Depth }
pub enum Order { Depth, Breadth }

UiaFind::First { from: Subject<UiaRef>, condition: UiaCondition, reads: Reads<UiaRef> } => Option<NodeRead<UiaRef>>
UiaFind::All { from: Subject<UiaRef>, condition: UiaCondition, reads: Reads<UiaRef>, budget: Budget } => Walked<UiaFound>
UiaNormalize { from: Subject<UiaRef>, walker: UiaWalker, reads: Reads<UiaRef> } => Option<NodeRead<UiaRef>>
ChildAt { at: TextPos, edge: TextEdge, root: Known, reads: Reads<UiaRef> } => Option<ChildAtAnswer>
pub enum TextEdge { Start, End }
pub struct ChildAtAnswer { pub child: NodeRead<UiaRef>, pub past: bool }

Resume<K> { paused: PausedWalk<K>, budget: Budget } => Walked<K>

pub struct NodeRead<R> { pub node: R, pub window: NodeWindow, pub values: PropertyReads }
pub enum Reached<R> { Node(NodeRead<R>), Missed { at: PathIx } }
pub struct Line<T: Tree> { pub nodes: Vec<NodeRead<T::Ref>>, pub end: LineEnd<T::Edge>, pub crossed: T::Crossed }
pub enum LineEnd<E> { Before(Known), Matched, Most, Exhausted, Edge(E) }
pub enum Edge { ProcessBoundary, ParentFailed { why: NoAnswer, from: Option<WindowHandle> },
                PlainFrom(WindowHandle), Msaa(WindowHandle) }
pub enum UiaEdge { Failed { why: NoAnswer } }
pub struct Walked<K> { pub nodes: WalkedTree<K>, pub end: WalkEnd<K> }
pub enum WalkEnd<K> { Done, Paused { why: PauseWhy, walk: PausedWalk<K> } }
pub enum PauseWhy { Matched, Budget }
/// Not Clone: moved into Resume. Its drop releases the reader's state.
pub struct PausedWalk<K>(IdRef<Paused<K>>);
```

- The kinds are generic over the tree; on the wire each is one variant per tree (`Siblings::Raw`, `Siblings::Simple`, `Siblings::Uia`), so a request's tree and its answer's reference type travel together and Core's parse of the answer yields `Line<UiaTree>` for a UI Automation walk, with no MSAA arm to match.
- **Wire answers and parsed answers.** A walk's wire answer carries indexes: `Before(u32)` into the request's `Stop.before`, `Missed { at: u8 }` into the path, `parent: Option<u32>` per subtree node. Core parses each answer once against the request it sent (as `Batch::new` parses a request): an index past its list, or a parent not earlier than its child, is a malformed answer, a defect. The parsed types hold no index: `LineEnd::Before` holds the `Known` itself, `PathIx` is private and made only by the parse, and `WalkedTree` is a tree whose nodes hold their children.
- `Levels` and `Path` are made only by constructors that check their bounds, which deserialization and an extension's parse call; `Budget`, `Steps` and `Depth` are bounded in their types.
- Core's standing verdicts travel once in the request (`Batch.verdicts`), filled as it is sent (today's `with_verdicts`, `peer/plan.rs` 231), and each `Resume`'s request carries them as they stand then; `Ancestors.verdicts` and `Windows::Cross` go.
- The reader compares a node with another only against nodes Core names (`Stop.before`, `within`, `ChildAt.root`), by NVDA's equality, since only the reader holds the live objects (today's `until` and `IsOneOf`, `node.rs` 1185 to 1270).

### 4.3 Reads, and where a pause falls

- A node is reached, then `reads.always` is read (in UI Automation, through the hop's cache request, NVDA's base cache request, `UIAHandler/__init__.py` 547 to 553), then `stop`, `enter` and `pause` are tested, each property read lazily into the node's record, then each `when` whose matcher holds is read. A node is never read twice in one request (today's `descend` reads every answered node twice, `execute.rs` 1002 and 1024).
- In `RawTree` a path's hops read nothing. In `SimpleTree` every node a hop or move passes is tested with the view's matchers, as NVDA reads `presentationType` (`NVDAObjects/__init__.py` 909 to 980).
- A pause falls only just before a relation step, when the nodes reached have reached `budget`, or at a node matching `pause.at` at `pause.from_depth` or deeper, after its reads. A visit is never split, so a walk run in one part and in several reaches the same nodes in the same order (the earlier `Traverse` design's section 4.4, kept).
- **A paused walk's reference.** `PausedWalk<K>` wraps the `IdRef` and is not `Clone`; it is made only by Core's parse of a `Paused` end, and `Resume` takes it by value. A resume that pauses again answers a new `PausedWalk` for the reader's same state under a new id; one that ends answers `Done` and the reader drops the state. So a walk cannot be resumed twice or before it paused, by type. Dropping the `PausedWalk` drops the `IdRef`, whose release reaches the keeper worker as any reference's does (`peer/ids.rs` 19 to 60, 232 to 241). A late answer of an abandoned request is still parsed, which makes the `PausedWalk` and drops it at once, so the reader's state is released then.
- Held state exists only where a kind can exceed its cap: a `Subtree` (a stack of levels and fetched `children` lists) and a find-all (the array of one `FindAll` call). A line resumes from its last node with a new request, holding nothing.

### 4.4 Extensions

Each kind is one op of the extension `read` interface (`docs/design/rewrite/extensions-design.md`, "Typed reads in one request"; `docs/design/rewrite/extension-api-additions.md`), in place of `related`, `ancestors` and `descendants`: `path-from`, `msaa-related`, `uia-controller-for`, `ia2-related`, `ancestors`, `siblings`, `first-children`, `document-order`, `flow`, `subtree`, `uia-find`, `uia-normalize`, `child-at`, `resume`. A path is a `list<relation>` refused over 10 at the boundary; the tree is a variant whose UI Automation case takes a UI Automation node handle; matchers stay TOML text parsed by Core; the paused walk is a resource handle the instance owns and passes to `resume` by value. One `read` stays one `Wants` and one `Resume` of the extension's lane. The two documents are changed by the build that lands the kinds (item 1 of "Who decides", section 15).

### 4.5 The relations

Each is defined in the reader as NVDA defines it.

- **`Step`s in `RawTree`: `Parent`, `Next`, `Previous`, `FirstChild`, `LastChild`**: MSAA `IAccessible/__init__.py` 1229 to 1370 (a simple child's parent is child 0; `accParent` with the window hack; `accNavigate` with the first and last child's `AccessibleChildren` fallback; `correctAPIForRelation`), with the Mozilla document's parent fallback to `NAVRELATION_NODE_CHILD_OF` (`NVDAObjects/IAccessible/mozilla.py` 170 to 187) added by the Mozilla item; UI Automation `UIA/__init__.py` 2136 to 2209 by `RawViewWalker` with the base cache request; a plain window `window/__init__.py` 255 to 292. Today's `related`, `msaa_related` and `Finder::parent` (`node.rs` 714 to 866), generalised.
- **`Step`s in `SimpleTree`**: `simpleParent`, `simpleNext`, `simplePrevious`, `simpleFirstChild`, `simpleLastChild` (`NVDAObjects/__init__.py` 982 to 1046), each passing nodes the view leaves out.
- **`Step`s in `UiaTree`**: the walker's call with its condition, `GetParentElement` and the rest; `NormalizeElement` for `UiaNormalize`; `FindFirst` and `FindAll` with `TreeScope_Descendants` one call each.
- **`children`, which `Subtree` walks**: MSAA `AccessibleChildren` (`IAccessible/__init__.py` 1372); UI Automation the cached children of NVDA's base cache request with `TreeScope_Children` (`UIA/__init__.py` 2211 to 2229), a request that sets no tree filter (no `TreeFilter` in NVDA's source) and so has UI Automation's default, the control view; each child in its window's API. This is not the raw view NVDA's `parent` and `next` walk, so `Subtree` in `RawTree` walks UI Automation children in the control view, as today's dialog walk does. In `SimpleTree`, simple first child then simple next; in `UiaTree`, the walker's first child then next.
- **`Container`**: `parent` (`NVDAObjects/__init__.py` 684), except an MSAA window root, whose container is `findGroupboxObject` (`IAccessibleHandler/__init__.py` 1137 to 1164; `IAccessible/__init__.py` 2336 to 2341): earlier sibling windows by `GW_HWNDPREV` until none or a self-loop, each window's class, `BS_GROUPBOX` style and visibility read by plain calls; for a candidate only, its client object's role and location; the first whose rectangle contains the subject's wins, else the parent. Lands with the `WindowRoot` item. Not in `SimpleTree` or `UiaTree`, which have no container.
- **`Child(i)`**: `accChild(i + 1)`, falling back to `children[i]` (`IAccessible/__init__.py` 1423 to 1431); UI Automation's `children[i]`; a plain window none.
- **`LabelledBy`**: an IAccessible2 object's `LABELLED_BY` relation, else `accNavigate(NAVRELATION_LABELLED_BY)` (`IAccessible/__init__.py` 1209 to 1227); UI Automation's `LabeledBy` (`UIA/__init__.py` 2492 to 2503); the base's none (`NVDAObjects/__init__.py` 1088).
- **`ActiveChild`**: MSAA `accFocus` (`IAccessible/__init__.py` 1744); the base's none (`NVDAObjects/__init__.py` 1054).
- **`MsaaRelation::NextSkipWindows`**: site 9's `_getNextSkipWindows` (`IAccessible/__init__.py` 2377 to 2387), defined on NVDA's `Groupbox` class: `next`, else the parent if its role is a window and that parent's `next` if its role is a window, then that one's first child. Core writes it only for a node it has classed as a group box.
- **IAccessible2 relations (`Ia2Related`, `Flow`)**: the relation's targets, normalized (`IAccessible/__init__.py` 1984 to 2017): `controllerFor` and `errorMessage` the first target, `detailsRelations` all, `flowsTo` and `flowsFrom` the first target.
- **`DocumentOrder`**: `Way::Forward { start_past }`: when `start_past`, the start is answered if the tree takes it (in a `UiaTree`, if the walker's condition holds of it, NVDA's `isUIAElementInWalker`) and its first child is walked; otherwise its subtree is passed. Then the first child, else the next sibling, else the parent repeatedly until one has a next sibling (`UIAHandler/browseMode.py` 456 to 485). `Way::Back { start_before }`: when `start_before`, the deepest last child of the start, else the start if the tree takes it; then the previous sibling and its deepest last child; with none, the parent, answered (`browseMode.py` 352 to 391). `within` ends it `Exhausted` at the node it names without answering it. Site 16's `nextInFlow` and `previousInFlow` use it with `start_past` and `start_before` true.
- **`ChildAt`**: NVDA's narrowing loop for site 34 (`browseMode.py` 287 to 351 backward, 394 to 455 forward): the range from the position to the document's end (or start), the range's first (or last) child, its `rangeFromChild`, and while that child's range reaches past the position (`CompareEndpoints`), the range moved to the child's start (or end) and its children fetched again; then the child compared with `root`, the document's root, giving none when equal; then whether the child's range lies past (or before) the position. Every test is on the one child, its range and the position, or a comparison with the node Core names.

### 4.6 The simple view

`presentationType` (`NVDAObjects/__init__.py` 909 to 980) reads states, role, landmark, role text, a static text's whole text, name and description, with the configuration. Core writes `SimpleView`'s two matchers from its one port of it, overrides included (`WindowRoot` 2317 to 2323, UI Automation 2121 to 2127, and MSHTML, Mozilla, Office and NVDA's own windows by their items); `SimpleView`'s fields are private and its one constructor is that port. It needs, added with the `toggleSimpleReviewMode` item: properties `Landmark`, `RoleText` (IAccessible2's `roledescription` attribute, `ia2Web.py` 194; MSHTML's, `MSHTML.py` 1128; UI Automation's aria `roledescription`, `UIA/web.py` 410), `StoryBlank` (the whole text empty or white space, by NVDA's `TextInfo` choice: IA2 text, a UI Automation text pattern's document range, an edit window's text, else `basicText`) and `WindowRoot` (MSAA, `OBJID_WINDOW` and child 0 with the window role), and `Matcher::Blank(PropertyId)` (absent, empty or white space, `not x or x.isspace()`). NVDA's display model, which a UI Automation window element with the window role reads, is not ported; the reader reads `basicText` there, a gap of sites 6, 12 and 14 to 17 until the display model is.

## 5. What requests and answers look like

**Site 1, the focus line** (`api.py` 80 to 160), sent with the focus's read in one batch:

```rust
let focus = plan.add(Read::<FocusRead>::of(Subject::Sealed(SealedNode::Uia(SealedUia::Token(token, seal)))));
let line = plan.add(Ancestors::<RawTree> {
    up: Up::Parent(RawTree { from: Subject::Earlier(focus.node()) }),  // Up::Container once WindowRoot ports A7
    include_start: false,
    stop: Stop { before: old_line.known(), at: None, most: Some(Steps::new(99)?) },
    reads: Reads::always::<EnteredRead>(),
});
// Parsed answer: Line<RawTree> { nodes: [NodeRead { node: ByApi::Uia(r7), .. },
//                                        NodeRead { node: ByApi::Msaa(MsaaKind::Accessible(r8)), .. }],
//                                end: LineEnd::Before(known_desktop), crossed: vec![] }
```

**Site 4, the dialog text** (`behaviors.py` 92 to 187), four requests:

```rust
// 1: the walk. A focused, visible, available non-container below the top level pauses it,
//    for Core to judge NVDA's `allowFocusedDescendants` by its own Dialog class choice.
let shown = Matcher::all([not(has(State::Invisible)), not(has(State::Unavailable))]);
Subtree::<RawTree> {
    along: RawTree { from: dialog.into() },
    enter: Matcher::all([shown.clone(), is_any_of::<props::Role>(CONTAINERS)]),
    levels: Levels::new(None, Some(Pause {
        at: Matcher::all([shown, has(State::Focused), not(is_any_of::<props::Role>(CONTAINERS))]),
        from_depth: Depth::new(2)?,
    }))?,
    order: Order::Depth,
    reads: Reads::always::<StatesRole>(),
    budget: Budget::MAX,
}
// Parsed answer: Walked<RawTree> { nodes: WalkedTree, end: WalkEnd::Done }
//   or WalkEnd::Paused { why: Matched, walk }: Core aborts (drops `walk`) when the paused
//   node's container is a Dialog, else sends Resume { paused: walk, budget } (the move).
// 2: Read::<Name> of the nodes past the role and previous-sibling rules (Core's).
// 3: Read::<Name> of the next siblings NVDA compares (a kept name, a next sibling of no listed role).
// 4: the whole texts of the kept nodes, with NVDA's basicText fallback.
```

**A navigator move** (site 15, `globalCommands.py` 1769), next in simple review:

```rust
PathFrom::Simple { from: navigator.into(), view: core.simple_view(), path: path![Step::Next],
                   reads: Reads::always::<ObjectSpeech>() }
// Parsed answer: Reached::Node(NodeRead { node: ByApi::Msaa(MsaaKind::Ia2(r12)), window, values })
//             or Reached::Missed { at: PathIx(0) }
```

**UI Automation quick navigation** (site 34, `UIAHandler/browseMode.py` 232 to 485), next heading from the caret, one batch:

```rust
let at = plan.add(ChildAt { at: TextPos::Caret(doc_text.clone()), edge: TextEdge::End,
                            root: Known(root.into()), reads: Reads::none() });
let walker = UiaWalker::Where(UiaCondition::Or(nonempty![heading_condition, UiaCondition::runtime_id(root_key)]));
plan.add_if(at.some(), DocumentOrder::<UiaTree> {
    along: UiaTree { from: Subject::Earlier(at.child()), walker },
    way: Way::Forward { start_past: at.past() },          // NVDA's goneNextOnce, from ChildAt's answer
    within: Some(Known(root.into())),
    stop: Stop { before: vec![], at: None, most: Some(Steps::new(8)?) },
    reads: Reads::always::<Item>(),
});
// Parsed answer: Line<UiaTree> { nodes: Vec<NodeRead<UiaRef>> (up to 8 candidates),
//                                end: LineEnd::Most, crossed: () }.
// Core reads each candidate's range (rangeFromChild) in one request and judges it;
// it goes on from the last with a new line.
```

`at.past()` is a step condition of the batch, true when `ChildAt` answered `past: true`; `Way::Forward { start_past }` takes it as a batch value, written by `Plan::add_if`'s value form.

**A `WinEvent` tell**, a focus in Notepad's Save dialog:

```rust
ListenerTell::WinEvent(WinEventTell {
    event: WinEvent::Focus,
    ids: MsaaIds { window: WindowHandle::new(0x0004_07A2).unwrap(), object: ObjectId::CLIENT, child: ChildId::SELF },
    thread: ThreadId::new(9184).unwrap(),        // idEventThread
    at: Time(18_204_117),                        // dwmsEventTime
})
// A desktop switch: WinEvent::DesktopSwitch { input_desktop_open: true }, its window the desktop.
// A destroy: WinEvent::Destroy, object and child the window's own, nothing read.
```

## 6. The 39 sites

"Batch" means steps of one request joined by step references or conditions. "First" marks what the first build carries.

| Site | Kinds | Round trips |
| --- | --- | --- |
| A1 to A5, the relations | section 4.5 | n/a |
| A6, `presentationType` | `SimpleTree` (4.6) | n/a |
| A7, `findGroupboxObject` | `Relation::Container`, `Up::Container` | n/a |
| G0, single property reads of a related object | `PathFrom::Raw` of one relation (first: the five `Step`s) | 1 |
| 1, focus ancestry (first) | `Ancestors(Up::Parent, then Up::Container)` with the focus's `Read` | 1 |
| 2, focus-entered speech | site 1's walk, per-class reads as `Reads.when` (IA role client, ids, `WS_SYSMENU`, a status bar's value) | 1 with site 1 |
| 3, IAccessible focus acceptance (first, `focused_above`) | `Ancestors(Up::Parent, include_start: true, stop.at: focused)`, NVDA testing the object itself first (`IAccessible/__init__.py` 882 to 885) | 1 |
| 4, dialog text (first) | section 5 | 4, plus 1 per focused node below the top level |
| 5, IAccessible alert | batch: `Read(ChildCount)`, `Subtree(enter all, reads States, Role)` guarded on a non-empty alert; the chosen nodes' object speech | 2 |
| 6, notification bar | batch: `PathFrom::Simple(FirstChild)`, `Siblings(SimpleTree, Forward)` from it; the spoken ones' object speech | 2 (1 for `event_show`) |
| 7, status bar | batch: `Ancestors(include_start, stop.at: role StatusBar)` from the hit test, `Subtree(depth 1, reads Name, Value)` from its last node | 1 |
| 8, mouse and screen explorer | `Ancestors(include_start, stop.at: not transparent)` | 1 |
| 9, groupbox description | `MsaaRelated(NextSkipWindows)` reading Name, Role; again past a graphic of the groupbox's name; again reading Name from a static text | 2, or 3 with the graphic |
| 10, review activate | an action per node, Core's loop | 1 per attempt |
| 11, parent tree interceptor | `Ancestors(stop.before: Core's tree interceptor roots)` | 1 |
| 12, flat review position | as 11 in `SimpleTree`; `getScreenPosition`: `Ancestors(include_start, stop.at: window object)` | 1 |
| 13, menu ancestry | `Ancestors(include_start, stop.before: last focus)`, reading nothing | 1 |
| 14, simple relations | `PathFrom::Simple(one step)` | 1 |
| 15, navigator moves | `PathFrom::Raw` or `PathFrom::Simple`, one relation | 1 |
| 16, next and previous in flow | `DocumentOrder(SimpleTree, most 1)` | 1 |
| 17, say all by objects | `Subtree(SimpleTree, enter all, budget as speech wants)`, `Resume` | 1 per part |
| 18, fake table navigation | `Siblings(stop.at: width not 0)`; first and last row `PathFrom::Raw(Parent, FirstChild or LastChild)`; a column by number `Read(ChildCount)` then `PathFrom::Raw(Child(i))` | 1; 2 for a column |
| 19, candidate lists | batch of `Siblings(Back)` and `Siblings(Forward)`, `stop.at: not a visible candidate` | 1 |
| 20, focusable container | `Subtree(pause.at: focusable, from depth 1)` | 1 |
| 21, IA2 table | `Ancestors(stop.at: has a table)` | 1 |
| 22, MSAA position fallback | `PathFrom::Raw(Parent)` reading `ChildCount` | 1 |
| 23, tree view item count | `Read(ChildCount)` | 1 |
| 24, Qt active child | `Read(ChildCount)`; then `Siblings(Forward, most: the count, stop.at: focused or selected)` from a `PathFrom::Raw(FirstChild)` | 2 |
| 25, Office symbol list | `Siblings(stop.at: static text with no shortcut)`; the toolbar's count a `Read` | 1 |
| 26, Mozilla overlay choice | `PathFrom::Raw(Parent)`; `Ancestors(stop.at: not an outline item)` | 1 |
| 27, math | `Subtree(depth 1)` reading the IA2 `tag` | 1 |
| 28, UI Automation ancestors by condition | `UiaNormalize(Where(..))`; `UiaFind::First` | 1 |
| 29, replaced content | batch: `UiaNormalize`, `Ancestors(UiaTree, include_start, stop.before: root)` from it, aria reads as `Reads.when(non-empty name)`; the range's text after | 1, plus the text |
| 30, text ancestry fields | `Ancestors(include_start, stop.before: document root)` reading the field set | 1 |
| 31, tree interceptor membership | `Ancestors(Parent or Container, include_start, stop.before: root, stop.at: the node-local part)`; Core tests the combo-box parent and goes on from the last node if it fails | 1, plus 1 per false candidate |
| 32, compound documents | `FirstChildren(stop.at: focusable)`; `Flow(stop.at: not selected)`; `Flow(stop.before: end)`; `Flow(most 1)`; `PathFrom::Raw(Child(i))` | 1 |
| 33, input composition | `PathFrom::Raw(Parent)` or `path![Parent, Parent]` reading the class | 1 |
| 34, UI Automation quick navigation | no position: `UiaFind::All`, `Resume`; up: batch `UiaNormalize`, `Ancestors(UiaTree)`; next and previous: `ChildAt` then `DocumentOrder(UiaTree)`, section 5 | 1 per batch of items, plus 1 for their ranges |
| 35, web and Word documents | site 34's; a list's count: `FirstChildren(UiaTree { walker: Control }, most 1)` reading `SetSize` | 1 |
| 36, status bar searches | LibreOffice `Subtree(depth 5, enter five roles, pause.at: status bar)`; VS Code `Subtree(Breadth, pause.at: status bar or its id)`; Explorer, Notepad, Calculator `FirstChildren(UiaTree { walker: Where(..) }, most 1)`; Mail `UiaFind::First`; texts `Subtree(depth 1 or 2)` | 1 |
| 37, ancestor searches | each an `Ancestors` with its stop; Total Commander's second walk from the first's last node in one batch; neighbour rules as at 31 | 1, plus 1 per false candidate |
| 38, fixed relation paths | `PathFrom::Raw` | 1 |
| 39, children until a condition | `Subtree(depth 1, pause.at: keyboard focus)`; Excel's drop-down `Siblings(RawTree, Back)` over plain windows, from a `PlainRef` subject | 1 |

Sites above one round trip, and why: 4 (names after the sibling rules, next names after the names, texts after both), 5 and 6 (object speech of the chosen nodes), 9 (comparisons with the groupbox's own name), 10 (an action is not a read), 18 and 24 (a count sets an index or a bound), 31 and 37 (a neighbour rule failed), 34 (the range decides acceptance).

The first build carries: the types of section 3; `PathFrom::Raw` with the five `Step`s; `Ancestors<RawTree>` with `Up::Parent`; `Subtree<RawTree>` and `Subtree<UiaTree>` with walker `Raw`, with `Resume`; `UiaControllerFor`. Each deferred part, its sites, its roadmap items and its section here:

| Deferred | Sites | Roadmap items | Section |
| --- | --- | --- | --- |
| `SimpleTree`, `PathFrom::Simple`, its properties and `Matcher::Blank` | 6, 12, 14 to 17, 19 | `docs/roadmap/product.md`: `toggleSimpleReviewMode`, `reviewMode_next`, the four `navigatorObject_` moves, the in-flow moves; `docs/roadmap/extensions.md`: read the active window; `docs/roadmap/configurability.md`: `event_show` on `MSCandUI21` | 4.2, 4.5, 4.6 |
| `Siblings`, `FirstChildren` | 6, 18, 19, 24, 25, 32, 35, 36, 39 | the items naming those sites | 4.2 |
| `DocumentOrder`, `ChildAt` | 16, 34 | the in-flow moves; `UIAWebTreeInterceptor` (`docs/roadmap/browse.md`) | 4.5 |
| `UiaNormalize`, `UiaFind`, `UiaWalker::Where`, `UiaCondition` on the wire | 28, 29, 34, 36 | `UIAWebTreeInterceptor`, `UIAWebTextInfo`; the selection in a list the focus controls (`docs/roadmap/product.md`) | 4.2, 4.5 |
| `Container` | 1, 31 | `WindowRoot` (`docs/roadmap/product.md`); `event_gainFocus` on browse mode | 4.5 |
| `MsaaRelated` | 9 | `Groupbox` (`docs/roadmap/product.md`) | 4.5 |
| `Order::Breadth` | 36 | VS Code's module (`docs/roadmap/browse.md`) | 4.2 |
| `Child(i)`, `LabelledBy`, `ActiveChild`, `Flow`, `Ia2Related`, the Mozilla parent fallback | 18, 32, A2, A5 | LibreOffice's document (`docs/roadmap/office.md`), `RowWithFakeNavigation`, Mozilla, the IAccessible2 items | 4.5 |
| `UiaControllerFor`'s first selected item | Excel (`NVDAObjects/UIA/excel.py` 430) | the Excel item (`docs/roadmap/office.md`) | today's `Related(FirstSelectedItem)` has no caller; it returns as a UI Automation element-valued property |

## 7. Tells and the listener

### 7.1 One tell type per source

```rust
pub enum ListenerTell { WinEvent(WinEventTell), UiaFocus(UiaFocusTell), Uia(UiaTell), Hung(HungTell) }
/// The WinEvent's own arguments, nothing read for it.
pub struct WinEventTell { pub event: WinEvent, pub ids: MsaaIds, pub thread: ThreadId, pub at: Time }
pub enum WinEvent {
    Focus, Foreground, MenuStart, MenuEnd, PopupStart, PopupEnd, SwitchEnd, ScrollingStart,
    DesktopSwitch { input_desktop_open: bool }, Alert, NameChange, ValueChange, StateChange,
    DescriptionChange, Selection, SelectionAdd, SelectionRemove, SelectionWithin, Show, Hide,
    Destroy, SystemCaret, LiveRegionChange,
    Ia2CaretMoved, Ia2DocumentLoadComplete, Ia2AttributeChanged, Ia2PageChanged,
}
pub struct UiaFocusTell { pub element: Told, pub cached: PropertyReads, pub window: Box<WindowFacts>,
                          pub checked: Checked, pub pid: Pid, pub at: Time }
pub struct UiaTell { pub event: UiaEvent, pub element: Told, pub cached: PropertyReads,
                     pub window: TellWindow, pub pid: Pid, pub at: Time }
pub enum UiaEvent { MenuOpened, ElementSelected, WindowOpened,
                    Notification { text: String, kind: NotificationKind, processing: NotificationProcessing, activity: String },
                    Progress { percent: Percent, place: Option<(i32, i32)> },
                    PropertyChanged(Changed), TextChanged, TextSelectionChanged }
/// A property and its value, its kind the property's: private, made by the
/// typed constructor and by the one parse that checks the kind.
pub struct Changed { property: UiaProperty, value: Reading }
pub enum FollowTell { Changed { node: UiaRef, event: FollowEvent } }
pub enum Told { Element { token: IdRef<Token>, runtime_id: ElementKey }, Followed { runtime_id: ElementKey } }
```

- `Event::agrees`, `names_its_api` and `well_formed`'s window checks (`machinery/event.rs` 145 to 191) go: a kind and its payload, a kind and its object's API, `checked` on a tell that cannot have it, and an outpost's `Told::Element` are unwritable. A listener's `Told::Node` and an outpost's MSAA tell cannot be written either, since each source has its own type.
- The macro that declares `WinEvent`, `UiaEvent` and the terminal and console events also generates `EventKind`, its table row (teller, source, merge, cached properties) and `kind()`, so the table and the tells cannot disagree, and `EventKind` is not sent.
- `HungTell` stays for UI Automation events alone; a `WinEvent`'s hung window is read by Core's drain (section 7.2).
- The UI Automation tells carry the element's process id as UI Automation reports it, read through the cache request they already make, and no run: Core's shell owns runs (section 7.3).

### 7.2 The listener's fixes

| Fix | NVDA | Verbatim after |
| --- | --- | --- |
| A `WinEvent` tell carries the event's own arguments | the callback reads `IsWindow`, `GetDesktopWindow` and `GetClassName` (`IAccessibleHandler/internalWinEventHandler.py` 113, 127, 138); the pump reads the rest per event: `IsWindow`, `GhostWindowFromHungWindow`, `IsHungAppWindow` (`IAccessibleHandler/__init__.py` 550, 557, 570), then `shouldAcceptEvent`'s class and process (`eventHandler.py` 491, 494) | `heard_win` builds `WinEventTell` from the hook's arguments; `named_window`'s `acceptance`, `stamped`'s process, program and hung reads, `Front::read` and the root's `Front::judge` (`event.rs` 374 to 447, 697 to 740 on `replay`; `listener-logic-rewrite/src/lib.rs` 556 to 559, 600 to 610) go. Core's drain reads the window's facts (`drain.rs` 303 to 333, already made for every MSAA event, its process in `Facet`, `peer/window.rs` 41 to 47) and adds NVDA's two hung reads to the same shell work, once per distinct window per drain; a hung window's event is dropped there and starts Core's stall judgement as the `Hung` tell does today |
| Each event's window object is its client, but for a destroy; window 0 is the desktop; a gone window of an end is the desktop | 101 to 136 | kept in the hook's `filter` (`win_event.rs`) |
| Every kind NVDA's pump takes is told | NVDA hooks every kind of its map (`internalWinEventHandler.py` 34 to 63, 217) and its pump ends a focus run at any accepted generic event (`IAccessibleHandler/__init__.py` 1061 to 1092) | `LISTENER_KINDS` gains `ScrollingStart`, `LiveRegionChange` and the four IAccessible2 kinds; the root's `passes` kind test and the probe feature's filters go; `SetFilters` goes (section 8). Core's limiter (`pump.rs`) caps generic events at ten per thread as NVDA's does |
| Class drops in the hook alone, with the class it already read | 138 to 183: `EXCEL7` objects above 0, the IME candidate window's menu events, `Progman` and `Shell_TrayWnd` foregrounds, `MSNHiddenWindowClass` | `win_event.rs`'s `filter` keeps its drops, adds `MSNHiddenWindowClass` and drops the shell's foreground outright; `takes_of_class` (`lib.rs` 214 to 235) goes. The menu-bar focus stays in Core's limiter alone (`pump.rs` 289 to 294), as NVDA's is in its limiter (`orderedWinEventLimiter.py` 59 to 62); the hook's copy goes |
| One foreground read | NVDA reads the foreground for a foreground event at the pump (`IAccessibleHandler/__init__.py` 835) | the hook's `shown_in_front` read goes, since NVDA's callback makes none: a show is told, and Core judges the focus design's "A dialog read once it is shown" from the foreground its drain already reads (`acceptance`'s `foreground`); the root's second read and judgement go |
| A destroy reads nothing | `processDestroyWinEvent` in the callback makes no call (`IAccessibleHandler/__init__.py` 911 to 940) | the hook tells a destroy of object 0 and child 0, the only destroy NVDA acts on (the IME candidate rule, 924 to 940), with its window and thread; Core's drain reads nothing for it and judges it against its focus's window. The thread-to-process reads go, and no destroy is lost for its window being gone |
| `ShellForeground` removed | dropped at the callback (164 to 182) | the rewrite's keyboard hook takes a `ForegroundView` that nothing sets (`crates/verbatim-core-shell/src/keys.rs` 45) and reads the window in front itself when it is unset (`verbatim-input-windows/src/hook.rs` 246 to 266); the old listener's use (`tells.rs` 491 to 531) is old-path only. The kind, its hook rule and its arms in Core (`acceptance.rs` 122, `focus.rs` 165, `kinds.rs`, `what.rs` 925) go |
| The limiter keyed by the event's thread | `(eventID, window, objectID, childID, threadID)`, `threadID` the event's (`internalWinEventHandler.py` 69 to 76, 192) | `pump.rs`'s `Key.thread` is `WinEventTell.thread`; `Owner::Unread` goes |
| The desktop switch's input desktop | `processDesktopSwitchWinEvent` reads `OpenInputDesktop` (786 to 813) | read in the hook as the replay build does (`WindowsApi::input_desktop_opens`), the one pump read made there: Core's drain does not read it, and it keeps `DesktopSwitch` unwritable without its payload |
| Ignored processes | none: NVDA's own windows are its own process | the root's `root_ignored` goes with its read; Core's drain, which reads the window's and its root's process, drops an ignored process's event (Core already holds the list, `core-shell/src/first.rs` 98) |

### 7.3 Processes, the NVDA way

NVDA learns an application's process from a window at the pump: `appModuleHandler.update(getWindowThreadProcessID(window))` at a focus, foreground or show (`IAccessibleHandler/__init__.py` 633, 722, 869), which makes its application module once per process and opens the process then (`appModuleHandler.py` 241 to 256, 179, 508). It learns that a process ended at each focus change: `setFocusObject` calls `cleanup` (`api.py` 103), which asks each module's process handle with a zero wait (`appModuleHandler.py` 272 to 290, 609 to 620) and ends the dead ones' modules (`handleAppTerminate`, 284).

Verbatim after, with no process on the `WinEvent` tell: Core's drain reads the window's process (already, `Facet`); Core's shell opens a process the first time a pid reaches it, from a `WinEvent`'s window or a UI Automation tell's pid, reading its image once, and keeps the handle in its process table; the held handle keeps the pid from being reused, so a run is the pid with the table's generation of that open, and no creation time is read. At each focus commit Core's shell asks each held handle with a zero wait, NVDA's `isAlive`, and an ended one becomes the application record's `Exited`, as `ProcessExited` is today. The listener's process records, its waits, its run check on each tell and the messages `FromListener::Process` and `ProcessExited` go.

What the planned items need from it: the application's ending (the outposts' "an outpost ends only when its application exits", `docs/roadmap/product.md` 640, and NVDA's `event_appModule_loseFocus` and `handleAppTerminate`) comes from the focus commit's zero waits, as NVDA's does; the IME candidate items (`docs/roadmap/configurability.md`, "Input composition and IME candidates") need the destroy of a candidate window's object with its window (NVDA's rule, `IAccessibleHandler/__init__.py` 924 to 940), which the destroy tell carries, and the shows of the candidate classes, which Core's drain accepts by the class it reads (`eventHandler.py` 506 to 514). Neither needs a process on the tell.

An ended process is noticed at the next focus commit rather than at once, as in NVDA; an outpost of an exited application lives until then. Moving the opening and the exit from the listener to Core's shell is Dickson's (section 15).

## 8. What the replaced code takes in and gives out

Found by grep over the rewrite's crates for each type and field (`Related`, `Ancestors`, `Descendants`, `Walk`, `Windows`, `Known`, `WalkEnd`, `Subject`, `SetFilters`, `Filters`, `passes`, `ShellForeground`, `takes_of_class`, `adopt`, `WindowOf::`, `Known::Runtime`, `Payload`, `agrees`, `names_its_api`, `RawWindows`, `ProcessRaw`, `ProcessState`, `FromListener::Process`, `ProcessExited`, `stamped`), then each caller and callee followed.

| Old input or output | Who relies on it | Maps to |
| --- | --- | --- |
| `Related { relation, set }` | API matrix (`msaa/step_related.rs`, `common.rs`, `contract/mod.rs`), reader tests, `reader-windows/src/programs/table.rs` 28; no Core caller | `PathFrom::Raw` one relation; `UiaControllerFor`; `FirstSelectedItem` to the Excel item (section 6) |
| `Ancestors.until`, `WalkEnd::Met(i)` | Core's focus line (`peer/plan.rs` 375 `of_event`, via `cx.rs` 694), `read_and_commit` (`machinery/focus.rs` 1342), the completion (`plan.rs` 418) | `Stop.before`, `LineEnd::Before(Known)` |
| `Ancestors.depth`, `WalkEnd::PlainFrom` | the focus line (`MAX_DEPTH` 64) | `Stop.most` (99, NVDA's), `Edge::PlainFrom` |
| `Ancestors.include_subject` | `completion` (true) | `include_start` |
| `Ancestors.verdicts`, `Windows::Cross { verdicts }`, `with_verdicts` | Core's verdicts | `Batch.verdicts` |
| `Ancestry.probes`, `Descended.probes` | Core writes them as verdicts | `Line.crossed`, the parsed tree's probes |
| `WalkEnd::Top`, `ProcessBoundary`, `ParentFailed`, `Msaa` | the focus line, the completion, the listener's stop at an MSAA window | `LineEnd::Exhausted`, `Edge`'s variants, unchanged in meaning |
| `focused_above` (`machinery/focus.rs` 1119), `Ancestors` to the top reading states | NVDA's `shouldAllowIAccessibleFocusEvent` | site 3's `Ancestors(include_start: true, stop.at: focused)`, stopping at the first |
| `Descendants { walk: Walk { depth, view, matcher, prune, descend, include_subject, limit, nodes, windows } }` | the dialog (`features/announcement/dialog.rs` 52, Control view, `descend`, Cross), the dump (`machinery/dump.rs` 267, Raw, `Windows::Raw`) | the dialog: site 4's `Subtree<RawTree>`, whose UI Automation children are the control view's as today; the dump: `Subtree<UiaTree>` with walker `Raw` from `SealedUia::Window`. `matcher`, `prune` (no production user) go; `limit` and `nodes` become `Budget` |
| `Descended.complete` | nobody (the dialog ignores it: a dialog past 4,096 nodes gives a cut text) | `WalkEnd::Paused`, which Core must handle; the dialog resumes |
| `Descendant.parent`, `root` | the dialog's and dump's tree parse | the parsed `WalkedTree`; `root` goes (one start) |
| `found.holds` for a later condition | batch conditions | true when a walk answered a node or met a known one, as today |
| `Subject::Node`, `Token`, `Msaa`, `Plain` | every step | `Node`, `SealedUia::Token`, `SealedMsaa::Event`, `Subject<PlainRef>` (section 3.3) |
| `Subject::Window { which, backend, visible }` | `dump.rs` 268, `focus.rs` 1093, 1238, 1447, `plan.rs` 419, `batch/parse.rs` 271, 305, `batch.rs` 1151 | `SealedUia::Window` or `SealedMsaa::Window` by the backend each writes; `visible` goes, every writer writing `false` |
| `Subject::Focus` | `focus_of` (`plan.rs` 469), `execute.rs` 807 | `SealedNode::Focus` |
| `Subject::Result`, `Item` | batch steps naming earlier answers | `Earlier::Answer`, `Earlier::Item`, typed by `StepPlace<R>` |
| `Known::Runtime`, `Known::Window`, `Identity::known` | no production writer | deleted |
| `WindowOf::TopLevelOf`, `Focused`, `Foreground` | no production writer | deleted; Core's `StartWindow` is the one |
| `Caret.adopt` | always `None` | deleted |
| `RawWindows` and its impls (`composed.rs` 1051, `verbatim-scenario-replay/src/untyped.rs` 203, `verbatim-win32/src/system_windows.rs` 61) | Core's shell's `Composing` (`core-shell-logic/src/lib.rs` 25 to 140), the reader's acceptance (`event.rs` 714), the untyped replay | `WindowsApi`; each test of `Composing` over a scripted `RawWindows` runs over a scripted `WindowsApi` |
| `ProcessRaw`, `ProcessState`, `process_state` | the listener's program read (`stamped`), its records | `ProcessApi`'s answers and the one parse, in Core's shell's process table (section 7.3) |
| `Tell { kind, payload, object, window, checked, process }` | Core's intake (`reducer.rs` 1509 to 1587, `machinery/event.rs`), queue merge (`MergeKey`), pump, drain, acceptance, `what.rs`, `thing.rs`, the listener's crew | section 7.1's types; `MergeKey` from `kind()` and the object |
| An MSAA tell's window facts and hung report | `pump.rs` 228 (thread), `what.rs` 848 (class), `thing.rs` 134 (root, root owner, class), `focus.rs` 152 to 197, Core's stall judgement (`HungWindow`) | the event's thread; the drain's read, with its hung reads |
| An MSAA tell's `process` and the listener's `apps`, `FromListener::Process`, `ProcessExited` (`reducer.rs` 1335 to 1362; tests `front.rs` 855, `peers.rs` 833 to 915, `msaa.rs` 107, `latency.rs` 212) | Core's application records (`machinery/applications.rs` 52, 54), outposts' assignment by run | Core's shell's process table and its zero waits (section 7.3); the tests' process messages become the shell's work answers |
| `ListenerAsk::SetFilters(Filters)`, answered `FiltersSet` once the start's registrations are made; the readiness stage "its listener's first filters are set" (`reducer.rs` 240, 612); `Owner::Filters` and `filters_failed` (1473 to 1485, 1880 to 1885); `features.rs` 414 | Core's startup, which relies on it for "the listener's registrations are made", and the probe feature's tests | `ListenerAsk::Barrier`, which the listener answers `Idle` only once its desktop registration is made and no work is left (`listener-logic-rewrite/src/lib.rs` 80 to 86, 385 to 396); a failed registration ends the listener with `StartFailed` (290 to 299), which answers it as today. Core's readiness waits on it; `filters_failed` becomes the barrier's failure, and `SetFilters`, `FiltersSet`, `Filters`, the `Registering` list's filters and `set_filters` go |
| The root's `takes` kind table and destroy shape (`lib.rs` 153 to 211) | every `WinEvent` | the hook's `filter`, whose kinds are the hook's install |
| `ShellForeground` | none in the rewrite (section 7.2) | deleted |
| The listener's per-application probes of the last half second (`lib.rs` 97 to 104) | the UI Automation focus check | unchanged but keyed by pid: a copy that can only cost a probe call, outside this design |

What else relied on the old steps, each given a test that passes on the old code first: `WalkEnd`'s six ends through the focus job; `found.holds` after a walk that met a known node and one that answered none; the listener's stop at an MSAA window (`tests/msaa.rs`); the probe test (`tests/msaa.rs` 642); an application's exit ending its record (`tests/peers.rs` 843); the readiness waiting for the listener's registration.

`Barrier` covers the startup: it is answered only after the registration, and a start with no work answers it then. It also waits for work the listener holds; at Core's start the listener holds none but what Core asked, so the readiness is not later. No kind of request is added; one is removed.

## 9. Further invalid values removed

Beside sections 3, 4 and 7: `Walk.limit <= nodes` (one `Budget`); `Walk.view` with an MSAA start (a `UiaWalker` only in `UiaTree`); `Follow.node` and `extra` become `UiaRef` (an MSAA node registered nothing, `execute.rs` 48 to 85); `Matcher::IsAnyOf(_, [])`, `All([])`, `Any([])` and `UiaCondition`'s `And` and `Or` take `NonEmpty`; `FindText.limit` and `calls` become `NonZero`. Left to the text design: the text steps' `whole`, `trim`, `char_offset` and `through` combinations, and a range's two ends of two texts (section 17).

## 10. Speech

| Sequence | NVDA | Verbatim today | Verbatim after |
| --- | --- | --- | --- |
| Focus A, a state change (or another accepted event of a kind now told) in the foreground application, focus B, within one pump | "A, B" (the accepted event ends the focus run, `IAccessibleHandler/__init__.py` 1061 to 1092) | "B" (the filters remove the state change) | "A, B" |
| Return from a UAC prompt, the lock screen or Ctrl+Alt+Delete | the focus, 200 ms after the return | nothing on main (every desktop switch dropped as malformed); the focus on `replay`, which reads the input desktop | the focus, as NVDA |
| A dialog of more than 4,096 nodes | the whole text | a cut text | the whole text |
| A focus line deeper than 64 ancestors | 99 ancestors, then the desktop | 64, then plain windows | NVDA's |
| An application exits while another keeps the focus | its module ends at the next focus change | its records end at once | at the next focus commit, as NVDA |
| Site 34's previous item (when built) | the deepest last child in the walker (`UIAHandler/browseMode.py` 365 to 372) | not built | as NVDA |
| Every other sequence | | | unchanged |

The parity entry `docs/parity/backends.md` (approved 2026-10-20), which states "A, B" against "B" for the old outpost path, is rewritten by the build as matching NVDA; `docs/design/live-focus.md` section 6.8 is then true.

## 11. Cost

### Calls per `WinEvent`

Measured today (`dialog_in_notepad`): 68 or 69 calls per built event, 224 built of 697 callbacks, about 1 ms each, 193 then dropped; 108 of 122 window destroys lost.

| Kind | NVDA, callback | NVDA, pump | Verbatim after, hook | Verbatim after, Core's drain |
| --- | --- | --- | --- | --- |
| Destroy | 0 (`processDestroyWinEvent`, 911 to 940) | none (not queued) | 0 | 0 |
| Any other, window live | `IsWindow` (114), `GetClassName` (138): 2 | `IsWindow` (550), `GhostWindowFromHungWindow` (557), `IsHungAppWindow` (570), `GetClassName` (`eventHandler.py` 491), `GetWindowThreadProcessId` (494): 5 | `IsWindow`, `GetClassName`: 2 | its acceptance read (today's, which includes the class and process), plus the ghost and hung reads: 2 more per distinct window per drain |
| An end with window 0 or gone | `IsWindow` when non-zero, `GetDesktopWindow` (127), `GetClassName`: 2 or 3 | as any other, of the desktop | the same: 2 or 3 | as any other |
| Foreground | as any other | plus `GetForegroundWindow` (835) | as any other | the foreground is in the acceptance read already |
| Alert | as any other | plus `GetAncestor` and `GetClassName` (`eventHandler.py` 517 to 518) | as any other | the parent's class is in the acceptance read already |
| Desktop switch | as an end on the desktop | `OpenInputDesktop` and `CloseDesktop` (793 to 795) | plus `OpenInputDesktop` and its close: 4 or 5 | none |
| A process first seen | none | `OpenProcess` once and the image once, as the module is made (`appModuleHandler.py` 145, 179) | none | `OpenProcess` and the image once per process; at each focus commit one zero wait per held process (`api.py` 103) |

The hook's calls are NVDA's callback's, plus the desktop switch's two pump calls. Core's drain makes per distinct window per drain what NVDA's pump makes per event; its acceptance read is today's and reads more of the window than NVDA's `shouldAcceptEvent` (root, root owner, styles), outside this design. The image name is read by `QueryFullProcessImageNameW` where NVDA walks a process snapshot, once per process either way. The build measures every count on the re-made recording.

### Wake-ups per event

NVDA's out-of-context hook runs its callback on its main thread (`internalWinEventHandler.py` 217, flags 0), one wake per event; the callback only adds to the limiter and requests a pump, at once for a focus, else at most 10 ms later, coalescing every request until it runs (`core.py` 55, 1180 to 1199): one more wake per pump.

Today, per told event: the hook thread's callback (NVDA's one), the listener root's wake, one pipe message waking Core's reader thread, and a reducer step. Telling 193 more events in `dialog_in_notepad` would add 193 of each of the last three if sent one by one.

After: the listener's root sends on NVDA's pump request. A focus, foreground or desktop switch tell sends at once, with every tell queued before it; any other tell, when no send is pending, schedules one 10 ms later; every tell arriving meanwhile joins it. The send is one `FromListener::Event` message whose payload becomes a non-empty list of tells, the same kind of message. Per burst that is one root wake for its timer, one pipe message, one Core reader wake and one reducer step, which queues the tells and makes Core's own pump request (`pump.rs` 20 to 22, NVDA's rule ported once there) dated from the first tell's `at`, so a batch already delayed is pumped at once and no event waits 10 ms twice. Wake-ups of Core per `WinEvent` burst thus match NVDA's one per pump; the hook thread's per-event wake is NVDA's callback's. The root's send timer is the one timer added, as NVDA's own pump request is one timer; the build measures Core's wakes per scenario against the count of pumps NVDA's rule gives on the same recording.

### Other costs

- **Round trips** per site: section 6. A round trip measured 0.89 to 1.17 ms median in debug with recording on. The dialog text takes 4 (about 4 ms) where today takes 1, and its reads per node fall from about ten (225 MSAA property reads, 47 ms of today's 399 ms walk) to NVDA's two.
- **Core's thread**: the drain's acceptance read adds two calls per distinct window per drain and reads windows of events it was not told before; the shell's process work adds one open per new process and one zero wait per held process per focus commit. Not measured yet; the build measures them on the re-made recordings.
- No lock or thread is added.

## 12. Order against the replay build

The replay build (branch `replay`) is landing the raw API traits in `verbatim-raw` and rewriting `verbatim-reader-rules-rewrite`'s `event.rs`, `node.rs`, `platform.rs` and `answers.rs`, `verbatim-reader-windows` and `verbatim-live`. Everything here touches those files, so the build starts when it lands, in three parts, each landing whole (memory "No gaps between builds"):

1. The API crates and raw traits (section 2.3), the move of the ids into `verbatim-raw`, `RawWindows` and `ProcessRaw` merged, and the other duplicates of section 2.2, with the five recordings made again: they change the recording's lines, which part 2's replays need.
2. Typed node references, subjects, properties and matchers (section 3), the typed tells, the listener's fixes and Core's shell's process table (section 7), with Core's drain taking the window facts.
3. The walk kinds' first build (section 6) with site 4.

Nothing starts before the replay build lands; this design's review runs meanwhile.

## 13. Size

| Part | Today (lines) | After (estimated) | NVDA (lines) |
| --- | --- | --- | --- |
| Walk types and executor (`peer/batch.rs`, `peer/step.rs`, `execute.rs`, `node.rs` walks) | about 950 | about 950 first build, 1,100 with the simple view | about 590: relations (330), `simple*` (65), `getDialogText` (96), `setFocusObject`'s loop (80), `shouldAllowIAccessibleFocusEvent` (19) |
| A `WinEvent`'s path to Core (`win_event.rs` 675 and `event.rs`'s `WinEvent` part on `replay`, the root's `takes`, `passes`, filters and process records) | about 1,150 | about 650 | about 285: the callback (127), the limiter (128), `processDestroyWinEvent` (30) |
| Processes (the listener's records and waits; Core's shell's table after) | about 250 | about 150 | about 120: `update`, `cleanup`, `getAppModuleFromProcessID`, `isAlive`, the handle's open |
| Tells (`peer/tell.rs` 267, `peer/window.rs` 219, Core's `event.rs` checks) | about 650 | about 550, the macro included | n/a |

About 1.6 times NVDA's lines for the walks and 2.3 times for the `WinEvent` path, whose remainder is the hook's install, the recording and the typed boundary. Figures to report, not a gate.

## 14. Tests

From the rewrite's "Three kinds of test" (`docs/design/rewrite/design.md`):

- **Unit tests** of each walk kind's executor over the scripted API, one per end, per pause point and per relation, and a walk run in one part and in several giving equal answers; each shown failing first on an executor broken on purpose (one that reads a record twice, or pauses mid-visit). Core's answer parse, one test per index kind, each shown failing on an answer with an index past its list. Unit tests of the listener's filter for each class drop and destroy shape, and of the root's send timing (a focus sends at once with what is queued; others join one send). Core's shell's process table: a new pid opened once; an ended one found at the focus commit.
- **Compile-fail tests**, one per row of section 17 marked "compile-fail".
- **Replay**: the five recordings, made again after part 1, replay through the new kinds and tells with unchanged speech but for section 10's first and fifth rows, for which the build records scenarios ("focus A, a state change, focus B"; an application exiting in the background).
- **The API matrix**: one row per relation in each API and per walk kind, replacing the `Related` and `Ancestors` rows; one for `ia2_of`; one for UI Automation's children in the control view.
- **End to end**: the dialog and focus scenarios unchanged; the desktop switch scenario.

## 15. Decisions

For Dickson:

1. **The extension read op's WIT** (item 1, a public contract): the fourteen ops of section 4.4 replace `related`, `ancestors` and `descendants` in `docs/design/rewrite/extensions-design.md` and `extension-api-additions.md`. Recommended as written.
2. **Processes opened and ended by Core's shell** (item 3, which process runs which work): the listener stops opening processes and waiting on them; Core's shell opens each when its drain first sees its pid and asks each with a zero wait at each focus commit, as NVDA's application module handler does (section 7.3). An exited application's outpost then ends at the next focus commit rather than at once. Recommended: approve; it follows from the tell carrying no process, and it leaves one owner of runs.
3. **The listener's send on NVDA's pump request** (item 3): the root holds tells up to 10 ms, sending at once on a focus, so Core wakes once per burst (section 11). Recommended: approve; the alternative, a send per tell, adds about 193 Core wakes in `dialog_in_notepad`.

Claude's (Claude, 2026-12-11), each reversible:

- `ByApi` and `MsaaKind` as the one "object in its API" enum at every layer; `Backend` kept as the window verdict.
- Each duplicate's surviving type and crate in section 2.2; the raw ids moved into `verbatim-raw` with the model re-exporting them; `UiaPropertyId` as the raw id beside the table (a change to the recording's lines).
- The kinds generic over `RawTree`, `SimpleTree` and `UiaTree`; relations split into `Step`, `Relation` and `MsaaRelation`; `ChildAt` as its own kind for site 34's narrowing.
- Wire answers with indexes, parsed once by Core into index-free answers.
- Matchers per API by `Matcher::Uia`, `Msaa` and `Ia2` branches over a common core; `ReadSet` typed by reference.
- Comparison with Core-named nodes as the one node-to-node test inside the reader.
- `Pause.from_depth` for site 4, so a dialog's focused button at the top level does not pause the walk.
- `SetFilters` replaced by the existing `Barrier`.
- `EventKind` generated from the tell enums and taken off the wire.
- The roadmap's 50 citations of the planned traversal design now cite this one, and the skeleton item names the walk kinds.

Found while settling `ShellForeground`, outside this design: nothing in the rewrite sets the keyboard hook's `ForegroundView`; the hook falls back to the window in front.

## 16. The tables

### Facts added or changed

| Fact | Owner | Writers | Readers |
| --- | --- | --- | --- |
| An object's API and whether it is IAccessible2 | the reader's arena record of the object | the reader, once, as it makes the object (`ia2_of`) | Core, from each answer's `NodeRef` variant |
| A paused walk's state | the reader's worker arena, under the `PausedWalk`'s id | the executor, as it pauses | the executor, as it resumes |
| A node's record within a request | the request's walk state | the executor, once per property | the walk's tests and its answer |
| A `WinEvent`'s window facts, process and hung state | Core's drain read (`Shell::acceptance`) | Core's shell | the drain's acceptance, `Thing::told`, `chosen_told`, the stall judgement |
| A process's run and whether it lives | Core's shell's process table | Core's shell, at the drain's first sight and each focus commit | Core's application records |
| A `WinEvent`'s thread | the tell | the hook (`idEventThread`) | Core's limiter |
| The kinds told | the hook's install (`LISTENER_KINDS`) | none at run time | the hook |
| Core's verdicts | Core | Core, as each request is sent | the walk, per request |

No fact is held twice, checked by grep after the moves: the MSAA tell's window facts and process move to the drain's read alone (`tell.window` and `tell.process` keep no MSAA reader after section 8's rows); runs move from the listener's `apps` to Core's shell's table (the listener keeps no record of a run); `Filters` has no copy left; a window subject's backend is its type, not a field beside `Batch.verdicts`; the IA2 answer lives in the arena and the reference's variant, which is its reading, not a copy that can change (an object's IAccessible2 interface does not come and go).

### Decisions made outside Core's running job

| Decision | Made by | Facts | Sees them in order? |
| --- | --- | --- | --- |
| A node's `stop.at`, `enter`, `pause` | the reader | that node's properties | yes, it reads them |
| `Stop.before`, `within`, `ChildAt.root` | the reader | Core's nodes as sent | as of the request; Core judges the end at its turn and reads again if a commit replaced its line, as today |
| Where a pause falls | the reader | the budget and `pause` | yes |
| A crossed window's API | the reader | hung state, class, Core's verdicts, a probe | as today (`api_of`) |
| A `WinEvent`'s class drop | the hook | the window's class | yes, it reads it |
| When the root sends | the listener's root | the kinds of the tells queued | yes; a send's timing can only delay or group tells, never change one |

### Mechanisms added for speed

The root's send timer (section 11), to keep Core's wakes to NVDA's pump count; NVDA has the same timer.

### Lifecycle states added and removed

Added: the paused walk (two kinds only, held in the worker's arena); the root's pending send (none or pending until a time). Removed: the listener's filters and `SetFilters`; the listener's process records and waits (moved to Core's shell's table, one owner); `Descended.complete`; the MSAA tell's window facts carried from callback to drain.

### States: invalid values each new type can hold

Section 17 lists every type with what was tried.

### Order

| Rule | Kept by |
| --- | --- |
| A walk resumes at most once, only after it paused | `PausedWalk<K>`: not `Clone`, made only by the parse, moved into `Resume` |
| A property of a node is read at most once per request | the node's record |
| A pause falls only before a relation step, never inside a visit | one check point in the executor |
| An IAccessible2 query only after the object is proven IAccessible2 | `Ia2Api` takes `I2`, made only by `ia2_of` |
| A `WinEvent`'s facts are read after it is drained, never before | the tell has no field for them |
| Tells reach Core in the hook's order | the root's queue is one list, sent whole |

### Threads

| Resource | Used on | Blocked on | Dropped on |
| --- | --- | --- | --- |
| The COM objects a paused walk holds | the worker that walked them | that worker | that worker's arena; a release goes to a thread allowed to block, as kept nodes do |
| The live `Ia2` object (`IAccessible2` and its `IAccessible`) | the worker that made it | that worker | as any held object |
| The hook's class reads | the hook thread | nothing that sends an application a message | |
| Process handles | Core's shell's blocking work | the open, a zero wait | the shell's work, at the exit or Core's end |

No thread is added.

### Lifetimes

| Resource | Owner | Until |
| --- | --- | --- |
| A paused walk | the worker's arena | Core drops its `PausedWalk` or resumes it, or the worker or reader ends |
| A node's record | the request's walk state | the request's end, or the paused walk's |
| An anchor | its text's table in the arena | Core drops it or the text's node is released |
| A process handle | Core's shell's table | the zero wait finds it ended, or Core ends |
| The root's pending send | the listener's root | its time, or a focus tell |

### Failures

| Failure | Becomes |
| --- | --- |
| A relation's call fails or its object is gone | the relation gives none: `Reached::Missed`, a line's next step, a subtree's child left out |
| A parent read fails | `Edge::ParentFailed` or `UiaEdge::Failed` |
| A property read fails | `Reading`'s `NoAnswer`, absent to a test, as today |
| `ia2_of` fails or answers a null | not IAccessible2, as NVDA treats a failed or null `QueryService` (`IAccessibleHandler/__init__.py` 340 to 346) |
| A `Resume` of a walk the reader no longer holds (its worker ended) | `NotThere` |
| A wire answer's index past its list | a malformed answer, a defect, as any |
| The drain's window read fails | the event dropped `Unread`, as today |
| A process cannot be opened | the table records it unopenable, as `ProcessKey::Unopenable` today |

### Test tools

| Tool | Can produce what reality cannot | Cannot produce what reality can |
| --- | --- | --- |
| The scripted API | a cycle in a tree, a tree changing between pause and resume in ways no application does; an IAccessible2 object at a simple child | timing between a pause and its resume, which the recordings carry |
| Replay over recordings | none: it answers only recorded calls | calls no recording made, which the matrix and end-to-end runs cover |

## 17. Every type tried

Each type this design defines or changes, with the invalid values tried against it. "Compile-fail" marks a compile-fail test the build writes; "parse" a value the one parse refuses at its boundary; "run time" a value no type can refuse, with why.

| Type | Invalid value tried | Result |
| --- | --- | --- |
| `NodeRef`, `MsaaRef`, `Ia2Ref` | an IAccessible2-only step on an MSAA or UI Automation node | compile-fail: `Ia2Related` and `Flow` take `Subject<Ia2Ref>`, which no other reference converts into |
| `NodeRef` | a reference whose number the arena holds as another kind | run time: the wire carries a number; only a defect writes it, answered `NotHeld::WrongKind` |
| `Subject<Ia2Ref>` | a sealed IAccessible2 object | compile-fail: its `Sealed` is `Never` |
| `Subject<UiaRef>` | a window read in MSAA | compile-fail: `SealedUia::Window` reads UI Automation by its type |
| `Subject<PlainRef>` | a text step, `Activate` or `TakeFocus` on a plain window | compile-fail |
| `Earlier<R>` | an earlier step whose answer holds another reference type | compile-fail: `StepPlace<R>` is made by `Plan::add` from the step's answer type |
| `Earlier::Item` | an index past its list | run time: the list's length is known only when it runs; `NotThere` |
| `Step`, `Relation`, `MsaaRelation` | `Container`, `LabelledBy` or `Child(i)` in the simple view; `NextSkipWindows` on a UI Automation node or plain window; `Container` along a UI Automation walker | compile-fail: `PathFrom::Simple` takes `Path<Step>`; `MsaaRelated` takes `Subject<MsaaRef>`; `Up::Container` takes only `RawTree` |
| `MsaaRelation` | `NextSkipWindows` on an MSAA node that is no group box | run time: the class is Core's choice, so Core writes it only for a node it classed as one; on another node it runs NVDA's algorithm, which is defined on any MSAA object |
| `Path<S>` | 11 relations; 0 relations | compile-fail for `path!`; parse for `TryFrom` and deserialization; an empty path answers the start itself, which is valid |
| `Line<T>` | an MSAA edge or probes in a UI Automation walker's answer | compile-fail: `UiaTree::Edge` is `UiaEdge` and `Crossed` is `()` |
| `Line<T>`, `Walked<K>`, `Reached<R>` | `Before(i)`, `Missed { at }` or a node's parent past its list | parse: Core's answer parse refuses it; the parsed types hold the `Known` itself, a private `PathIx` and a tree |
| `Way` | backward with a forward-only flag | compile-fail: each direction has its own flag |
| `Levels` | a pause from a depth past the walk's depth | parse: `Levels::new` refuses it, and deserialization calls it |
| `UiaFind` | a budget on a find-first | compile-fail: `UiaFind::First` has no budget |
| `UiaWalker`, `UiaCondition` | `Where(Raw)` beside `Raw` | compile-fail: `UiaCondition` has no view variant |
| `UiaCondition` | `And([])`; a property with a value of another kind | compile-fail for the empty list (`NonEmpty`); the leaf `UiaIs` is made by the typed constructor per property or by the parse at `Batch::new` |
| `ReadSet<R>` | a UI Automation property read from a walk that answers only MSAA nodes | compile-fail: `ReadSet<MsaaRef>` holds no `UiaProperty` |
| `Matcher::Is` | a property with a value of another kind | parse at `Batch::new` and the extension parse; the typed constructor cannot write it |
| `Matcher::Uia(..)` on an MSAA node | none invalid: it does not match, as NVDA's class tests do not run on another class | |
| `PausedWalk<K>` | a resume twice; a resume of a walk that never paused; a resume of a find-all's state as a subtree's | compile-fail: not `Clone`, made only by the parse, typed by `K` |
| `TextPos` | an anchor of one text with another text | compile-fail: an anchor names its text itself |
| Two `TextPos` of a range | ends in two texts | run time, left to the text design: two run-time references cannot be compared by type; the reader's per-text table answers `NotThere` |
| `Budget`, `Steps`, `Depth`, `Count` | 0; over the bound | compile-fail for constants; parse otherwise; private fields |
| `SimpleView` | matchers not from `presentationType` | compile-fail: private fields, one constructor, Core's port |
| `WinEventTell` | a desktop switch without its input desktop; a process or window facts on the tell | compile-fail: the payload is in the variant; the tell has no such field |
| `WinEventTell.ids.window` | a window gone by the drain | run time: the drain's read answers it gone, as NVDA's pump sees |
| `UiaEvent::PropertyChanged` | a value of another kind than the property's | parse: `Changed` has private fields; its typed constructor and the parse make it |
| `ListenerTell`, `FollowTell` | an outpost's MSAA tell; a listener's followed node; `checked` on a non-focus tell | compile-fail: each source and kind has its own type |
| `WindowHandle`, `ThreadId`, `Pid` | 0 | compile-fail for constants; `new` answers `None` |
| `GuiThreadOf` | thread 0 meant as a thread | compile-fail: the foreground is its own variant |
| `NavDir`, `Ancestor` | an integer Windows does not define | compile-fail |
| `UiaPropertyId`, `UiaAttributeId` | an id UI Automation does not know | run time: ids are registered at run time, so a number cannot be refused by type; UI Automation's own `E_INVALIDARG`, carried by the call's `Result` |
| `ia2_of` | a simple child | compile-fail: a simple child holds no `Ob` of its own |
| `Ia2Api` | a plain MSAA object or a UI Automation element | compile-fail: it takes `I2` |
| `Known(NodeRef)` | a node of another reader generation | run time: answered as not met, as today (`links.rs` 787 to 801) |
| `ProcessRun` | a creation time read per event | removed: the run is the pid and the table's generation |
