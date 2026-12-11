# The typed protocol: walk kinds, typed nodes and tells, the listener's fixes, one type per concept

This design replaces the walking steps of Core's protocol (`Related`, `Ancestors`, `Descendants`) with small walk kinds; makes the protocol's invalid values unwritable, nodes, answers and tells typed by their API and source; ports the listener's handling of a `WinEvent` from NVDA; and leaves one type per concept across every crate of the rewrite, the API crates included. Dickson approved its parts on 2026-12-11; everything else here is for review before it is built (Claude, 2026-12-11).

Site numbers are those of the audit of NVDA's 39 object-tree traversals (sections A1 to A7 for the relations, 1 to 39 for the walks), which the roadmap's items cite. Section 6 lists every site with its kinds and round trips.

## Assessment

- **Duplicate types.** A script lists every struct, enum, trait and type alias in the rewrite's crates (2,299 definitions, `replay` branch at 161fcaa91 for the reader crates, `verbatim-raw`, `verbatim-recording` and `verbatim-live`) and groups them by concept (section 2). Sixteen concepts have more than one representation. The worst are: a node's API, written six times; a UI Automation tree step, five times; Windows' window reads written as two traits over the same calls (`RawWindows` beside `WindowsApi`); a process's raw answer twice (`ProcessRaw` beside `ProcessApi`); `accNavigate`'s direction as an `i32` in the raw trait and an enum in the reader. Section 2 names the one type that stays for each, its crate, and what each copy becomes.
- **Crates.** No crate is added. `verbatim-raw`'s API traits, call enums and their `Recorded` and `Replayed` forms go into the planned `verbatim-protocol` (`docs/roadmap/skeleton.md`, the protocol split), and part 1 of this design is built as part of that split; its recording format (raw values, lines, object ids) goes into `verbatim-recording`. `WindowHandle`, `ThreadId` and `Pid` stay in `verbatim-model`, because the model's property values name them and the protocol depends on the model (section 2.1).
- **Concrete types.** Core's references are one enum, `NodeRef`, whose leaves are newtypes made only by parsing a reader's answer, with IAccessible2 a kind of MSAA node; the reader's live objects are a separate enum generic only over the platform. Walk kinds are enums with a variant per tree, each variant typed by its answer; no type has more than one type parameter, and that parameter is always a reference type.
- **Walk kinds.** Sixteen request kinds, each one round trip and each an extension read op (section 4). Relations are split by where NVDA defines them. A test inside the reader looks at one node; every test comparing nodes is Core's, except comparison with nodes Core names. 31 of the 39 sites take one round trip; eight take a fixed two to five (section 6).
- **The listener.** A `WinEvent` tell carries the event's own arguments and nothing read for it but what NVDA's callback reads; Core's drain reads the window's run and hung state. Calls in the hook fall from 68 measured per built event to NVDA's 2 (3 for an end on the desktop, 5 for a desktop switch); a destroy reads nothing. Every kind NVDA's pump takes is told, six more than today; `SetFilters` is replaced by the existing `Barrier`. Tells go at once, as today, and Core's pump groups them; the extra Core wake-ups are a figure the build measures.
- **Exits.** Core's shell watches each program's run for its exit, beside the children it already waits on; the listener's watch goes. Runs stay as today. This reverses "the listener stays the one watcher" (section 7.3).
- **Decisions.** One remains for Dickson, the extension read op's WIT (section 15), with two points where his rulings met the code: the shared ids stay in `verbatim-model`, and the listener keeps a run's record after the run exits.

## 1. Rulings and inputs

- Dickson, 2026-12-11: the walk kinds as listed in section 4, each one round trip and each an extension read op; a path of at most 10 relations, unbuildable over 10; the rule that a test in the reader looks at one node; the first build carries only what today's callers and site 4 need, with every deferred kind complete enough here to build from.
- Dickson, 2026-12-11: typed values from the audit of invalid values; the node reference by API; the IA2 test once per object, carried in every answer; one tell type per source and kind; the stale `Backend` doc corrected.
- Dickson, 2026-12-11: an IAccessible2 object is an MSAA object, so every operation that takes an MSAA node takes an IAccessible2 node, and an IAccessible2-only operation takes only an IAccessible2 node; the same at the API crates.
- Dickson, 2026-12-11: a `WinEvent` tell carries no window facts, changing ADR 0003's ruling of 2026-11-12 that a tell carries the window facts the acceptance test reads; Core reads them at the drain. `Container` in the focus line once the `WindowRoot` item ports A7; site 34's previous descends to the deepest last child.
- Dickson's scope condition, 2026-12-11: the duplicate-type check covers every crate of the rewrite, the listener and the API crates included, not the old crates (`verbatim-core`, `verbatim-outpost`, `verbatim-listener`), which are being deleted. One trait per boundary.
- Coordinator's rulings on the first review, 2026-12-11: no call NVDA never makes; a `WinEvent` tell carries the event's own arguments and only what NVDA's callback reads, plus what NVDA's pump reads for that kind where that is cheapest without repeating Core's drain; no process field on the tell; a destroy reads nothing; `RawWindows`, `ProcessRaw` and `ProcessState` merge into the API traits; a paused walk's reference is moved into `Resume`; `Barrier` is used if it covers the startup's need.
- Dickson, 2026-12-11, on the second revision:
  - No send timer in the listener: tells go at once as today, and Core's pump groups them. The extra Core wake-ups are a figure the build measures, revisited only if they become a real issue.
  - Program exits are watched by Core's shell, which opens each run's process and waits on it beside its children. `ProcessRun { pid, created }` and the readers' runs stay as today, with no new waiting state and no change to the control protocol.
  - No new crate: `verbatim-raw` merges into the planned `verbatim-protocol`, and part 1 of this design is built as part of that split.
  - Concrete types with fewer generics, Core's references kept apart from the reader's live objects (sections 3.1, 4.2).
  - The event thread 0 is a named case.
- The replay build (`docs/design/recording.md` on branch `replay`, "The replay build's amendment"): the readers' decisions run in neutral code over raw API traits declared once by `api!` in `verbatim-raw`; it is landing now and touches the same reader files (section 12).
- `CLAUDE.md`, "Design principles" and "The principles in code"; `REVIEW.md`, "Reviewing a design" (section 16 holds its tables).

## 2. One type per concept

### 2.1 Method and crates

`tp/types.py` in the session's scratchpad lists every `struct`, `enum`, `trait` and `type` in `verbatim-model`, `verbatim-core-rewrite`, `verbatim-core-shell`, `verbatim-core-shell-logic`, `verbatim-listener-logic-rewrite`, `verbatim-outpost-logic`, `verbatim-outpost-logic-rewrite`, `verbatim-uia`, `verbatim-uia-rops`, `verbatim-ia2`, `verbatim-win32` and `verbatim-process` on main, and `verbatim-reader-rules-rewrite`, `verbatim-reader-windows`, `verbatim-raw`, `verbatim-recording` and `verbatim-live` on `replay` at 161fcaa91, then groups them by eleven concept patterns (API, relation, property, role, state, event kind, object reference, window, process and thread, view and condition, miss and failure) and by names shared across crates; each group was read, and each trait's methods were compared with every other trait's. The rewrite's listener is `verbatim-listener-logic-rewrite` with its Windows half in `verbatim-reader-windows`; `verbatim-outpost-logic` still uses the old `verbatim_model::tell` and is on the old path only.

Where each type lives, with no new crate:

- **`verbatim-protocol`**, the planned split of `peer/` and `cause.rs` out of `verbatim-model` (`docs/roadmap/skeleton.md`, the protocol split, Dickson, 2026-12-10), platform-neutral and depending on `verbatim-model` and `verbatim-recording`. It takes `verbatim-raw`'s API traits, call enums and argument types (`NavDir`, `Ancestor`, `GuiThreadOf`, `TreeStep`, `Endpoint`, `TextUnit`, `TextField`, `Reached`, `SentMiss`, `UiaPropertyId`, `UiaAttributeId`) with `Recorded` and `Replayed`, and every message type of this design.
- **`verbatim-recording`** takes `verbatim-raw`'s recording format: raw values (`raw.rs`), lines (`line.rs`), recording ids and `ObjectId` (`ids.rs`, `object.rs`) and `utf16.rs`. `verbatim-speech` and `verbatim-audio` depend on `verbatim-recording` today; with the format alone there and the traits in the protocol, a message change still does not rebuild them, which is the split's purpose.
- **`verbatim-model`** keeps `WindowHandle`, `ThreadId` and `Pid`. Dickson's ruling named them for `verbatim-protocol`, but the model's own `PropertyValue` holds a window and a process (`property.rs` 20, 214 to 216), as do its tree and speech types (`tree.rs` 581, 659; `speech.rs` 612), and `verbatim-protocol` depends on `verbatim-model`; moving them would make a cycle, or make the model depend on the protocol and so rebuild speech at every message change. Both crates are neutral, so every edge here is allowed by `xtask/src/tiers.rs` (17).

### 2.2 The duplicates and what stays

| Concept | Copies today | Stays, and where | What each other copy becomes |
| --- | --- | --- | --- |
| An object in its API | `Backend` (`verbatim-model/src/tree.rs` 12); `answers::Api` (`verbatim-reader-rules-rewrite/src/answers.rs` 55); `node::Api` and `ApiChoice` (`node.rs` 112, 122); `values::Object<P>` (`values.rs` 59); `event::Object<E>` (`event.rs` 117); the tell's `Told` (`peer/tell.rs` 44); `Identity`'s `Which` (`peer/identity.rs` 36); `IdRef<Node>` | Core's `NodeRef` in `verbatim-protocol`; the reader's `Object<P>` in `verbatim-reader-rules-rewrite` (section 3.1); `Backend` as the value of Core's verdict on a window (Uia or Msaa, never IA2, which is per object) | `answers::Api` becomes `Backend`. `node::Api` and `ApiChoice` stay as the reader's decision states, now `Option<Backend>` and its probe, named `WindowApi`. `event::Object<E>` and the arena's `HeldObject` are the reader's `Object<P>`. `Which` is derived from `NodeRef`, never stored. `IdRef`'s kind parameter goes, each newtype alone saying what its id names |
| Windows' reads of windows | `WindowsApi` (`verbatim-raw/src/api.rs` 860 to 895); `RawWindows` (`verbatim-reader-rules-rewrite/src/answers/windows.rs` 52, the same calls and `process`), with impls in `composed.rs` 1051 (an adapter over `WindowsApi`), `verbatim-scenario-replay/src/untyped.rs` 203 and `verbatim-win32/src/system_windows.rs` 61 | `WindowsApi`, its arguments typed by section 2.3 | `RawWindows` and its three impls deleted. Core's shell's `Composing<R>` takes `R: WindowsApi + ProcessApi` as the readers' platform does; the live impl is `verbatim-live`'s, the replay's `Replayed`'s; the untyped replay goes with the untyped recording |
| A process's raw answer | `ProcessApi` (`verbatim-raw/src/api/others.rs` 13 to 19: open, exit code, created, image); `ProcessRaw` (`answers/windows.rs` 100 to 115) | `ProcessApi`; the parse `ProcessState` stays as the one neutral function over its answers, feeding `program()` as today | `ProcessRaw` deleted |
| A UI Automation tree step | `api::uia::TreeStep` (`verbatim-raw`); `platform::Walk` (reader); `verbatim_uia::Step` (`shape/by_id.rs` 39); `shape::Direction` (`verbatim-uia/src/shape/mod.rs` 578); `NavigationDirection` (`verbatim-uia-rops/src/opcode.rs` 351) | `TreeStep`; the protocol's `Step` (section 4.2) is its five moves, `Normalize` being its own kind | `Walk` and `verbatim_uia::Step` deleted, their users taking `TreeStep`. `shape::Direction` is used only by `verbatim-uia-rops` and `verbatim-ia2`'s old batch: deleted with them or replaced by `TreeStep`. `NavigationDirection` stays as the remote operations' opcode operand, made from `TreeStep` by one `TryFrom` |
| An `accNavigate` direction | `navdir: P<i32>` in `MsaaApi::navigate`; `platform::Direction` (reader `platform.rs` 345); `NavigateDirection` (`verbatim-ia2/src/acquire.rs` 1323, old path) | `NavDir` | `platform::Direction` deleted; `acquire.rs`'s goes with the old outpost |
| A `GetAncestor` flag | `which: P<u32>` in `WindowsApi::ancestor`; the reader's `Ancestor` (`platform.rs` 313) | `Ancestor` | the reader takes it from the protocol |
| A walk relation of the protocol | old `batch::Relation`, re-exported by `peer/batch.rs` 22 | `Step`, `Relation` and `MsaaRelation` (section 4.2) | old one stays only on the old path. Same-name, different fact: `peer::objects::Relation` (a window's relation to another) becomes `WindowRelation`; Core's `work::Relation` (which window a focus starts from) becomes `StartWindow` |
| The window a focus read starts from | `WindowOf::Focused`, `WindowOf::Foreground` (`peer/batch.rs` 92, no writer); Core's `work::Relation` (`machinery/work.rs` 207) | Core's, renamed `StartWindow`, read by Core's shell | `WindowOf` deleted; a window subject is the handle itself (section 3.3) |
| A text endpoint; a text unit of the raw API | `api::uia::Endpoint` and `TextUnit`; reader `End` and `RangeUnit` (`platform.rs`); `verbatim_uia::text::Endpoint` | the raw pair | reader `End`, `RangeUnit` and `verbatim_uia::text::Endpoint` deleted. The model's `text::TextUnit` stays: Core's unit, with NVDA's sentence, a different set |
| An MSAA text field | `api::msaa::TextField`; `verbatim_ia2::TextField` (`accessible.rs` 394) | the raw one | `verbatim-ia2` takes it; `verbatim-live`'s mapping (`lib.rs` 564) goes |
| What `accNavigate` and its kin reached | `api::msaa::Reached<O>`; `verbatim_ia2::Reached` (`accessible.rs` 408) | `Reached<O>` | `verbatim-ia2` answers `Reached<Accessible>`; the mapping at `verbatim-live/src/lib.rs` 555 goes |
| A message sent to a window and its misses | `api::msaa::Sent` (Answer, Failed, Gone, Abandoned); `verbatim_ia2::Unanswered` (`window.rs` 61: Gone, Failed, Abandoned) | `Sent`'s three misses, as `SentMiss` | `verbatim-ia2` returns `Result<isize, SentMiss>`; the mapping at `verbatim-live/src/lib.rs` 706 goes |
| A UI Automation condition | `platform::Condition` (reader `platform.rs` 175: Raw, Control, Property(i32, Value), Not); old `batch::View` (Raw, Control) | `UiaCondition` in `verbatim-protocol`, its leaves typed properties, with no view variant (section 4.2) | the reader's `Condition` is that type; the views are `UiaWalker`'s; `View` goes with `Descendants` |
| A window handle | `WindowHandle(pub u64)` (`verbatim-model/src/event.rs` 52), 0 writable; `isize` in every raw trait, `RawWinEvent.hwnd`, `WinEvent.hwnd`, `FilterReads`; win32's `GuiThread` against the reader's `ThreadWindows` | `WindowHandle(NonZeroU64)` in `verbatim-model`, private, `WindowHandle::new(isize) -> Option<Self>` the one parse; raw traits take it and answer `Option<WindowHandle>` where Windows answers 0 | the `TODO(old crates)` at `event.rs` 45 is done for the rewrite's crates; `GuiThread` replaced by `ThreadWindows` |
| A thread, a process, a run | `ThreadId(NonZeroU32)`, `Pid`, `ProcessKey`, `ProcessRun` (model); `u32` threads and pids in `WindowsApi::owner`, `gui_thread`, `console_host`, `ProcessApi::open`, `WinEvent.thread`; `ServingProcess` and `ServedBy`; win32's `Serving`, `Served` | the model's four, unchanged; the raw traits take `ThreadId` and `Pid` and answer `Option` of them for Windows' 0; an event's thread is `EventThread` (section 7.1) | win32's `Serving` and `Served` stay its raw reads only |
| An event's kind | `EventKind` (`verbatim-model/src/event_kind.rs` 13); the hook's `WinEventKind` (`verbatim-reader-rules-rewrite/src/win_event.rs` 157); the tell's `Payload` beside it | the per-source event enums of section 7.1, each variant carrying its payload, declared once by one macro that also generates the fieldless `EventKind` and its table row | `EventKind` becomes generated, never written by hand and never on the wire; `WinEventKind` becomes the generated `WinEvent`'s kind, its hook-only `DesktopName` a variant of the hook's install, not of an event; `Payload` deleted |
| An element's identity | `ElementKey` (`peer/tell.rs` 91) and `Identity::element`'s own non-empty check; `RuntimeId` | `ElementKey` | `Identity` holds the `NodeRef`'s key and no rule of its own |
| A node's nearest window | the reference's shared record (`Object.window`, `verbatim-model/src/peer/ids.rs` 101, filled from `IdRef::sent(id, window)` as an answer is parsed, 247); `NodeRead.window` (`peer/batch.rs` 690) and `Found.window` (`peer/step.rs` 243) beside it in the same answer | the reference's record: every copy of a reference reaches it, and Core's readers already ask the reference (`machinery/reducer.rs` 1975, `reducer/check.rs` 117) | `NodeAnswer` has no window field; the reader sends the window once, inside the reference |
| A miss of a read | `Reading = Result<Option<Value>, NoAnswer>` answering `Ok(None)` for "not of this API" (`peer/read.rs` 14) | `Reading` for "has none"; "not of this API" unwritable (section 3.2) | the 13 UI Automation-only and 6 MSAA-only `Ok(None)` answers go |

Types sharing a name with no shared fact (`Heard` 9 times, `Object` 12, `Element` 12, `Kind`, `Key`, `Read`, `Value`, `Condition` as type aliases inside `api!`, and the rest) are left, as the earlier audit judged its 36 same-name groups; those the protocol split carries are renamed by it to say what they are. Pairs reviewed and kept as a boundary's raw form and its one parse: the reader's `Value` of the raw `Raw`; a walk's wire answer and Core's parsed answer (section 4.2); `UiaPropertyId` and the table's `UiaProperty` (section 3.2). `StateSet` and `Role` have one representation each.

### 2.3 Invalid values in the API traits

| Type or call | Invalid value it takes | Type that removes it |
| --- | --- | --- |
| `Objects::Object`, `MsaaApi` | an IAccessible2 call has no object type, so a port of IA2 would take any MSAA object | `Objects` gains `type Ia2: Clone + Debug`. `MsaaApi` gains `ia2_of(object: Ob) -> Result<Option<I2>, P<i32>>`, NVDA's `QueryService` (`nvda/source/IAccessibleHandler/__init__.py` 326 to 348). A new `Ia2Api` takes `I2` only; an `MsaaApi` call on an IAccessible2 object takes the `IAccessible` the reader holds beside it (section 3.1) |
| `MsaaApi::ia2_of` on a simple child | NVDA never queries IA2 for a child id other than 0 (#2558, 335 to 337) | an `Ob` is an `IAccessible`, which `ia2_of` asks of itself; a simple child is the reader's `MsaaObject::Plain { child: ChildId::Child(_), .. }`, and the reader's one constructor of an `MsaaObject` asks `ia2_of` only for `ChildId::Own` (section 17 says why this stays a rule of one function) |
| any `UiaApi` call | an MSAA object | already unwritable: `El` and `Ob` are separate shapes |
| `MsaaApi::navigate(navdir: P<i32>)` | any integer | `P<NavDir>` |
| `WindowsApi::ancestor(which: P<u32>)` | any integer | `P<Ancestor>` |
| `WindowsApi::gui_thread(thread: P<u32>)`, 0 meaning the foreground thread | a thread 0 that means something else | `P<GuiThreadOf>`, `Foreground` or `Of(ThreadId)` |
| `window: P<isize>` (`WindowsApi`, `UiaApi::element_from_handle`, `provider_probe`, `MsaaApi::object_from_event`, `send_message`) | 0 | `P<WindowHandle>`; answers stay raw where Windows can answer 0 (`foreground`, `ancestor`, `ghost_of`), parsed to `Option<WindowHandle>` by neutral code |
| `UiaApi::cached`, `current`, `property_condition`, `cache_request(properties: P<Vec<i32>>)`, `current_elements(property: P<i32>)` | an integer that is no property id | `P<UiaPropertyId>`, the raw id beside the table: a newtype of UI Automation's `PROPERTYID`, made from the table's `UiaProperty` by `From`, or from a number for an id the table lacks (`NativeWindowHandle` in the base cache request). A number cannot be refused by type, since UI Automation registers property ids at run time (`IUIAutomationRegistrar::RegisterProperty`); an id it does not know is its own `E_INVALIDARG`, which the call's `Result` carries |
| `UiaApi::attribute_value(attribute: P<i32>)` | as above, for text attributes | `P<UiaAttributeId>`, the same shape |
| `WindowsApi::owner -> (u32, u32)`, `console_host(client: P<u32>)`, `ProcessApi::open(pid: P<u32>)` | 0 for none, as an argument | arguments `ThreadId` and `Pid`; answers `Option` of them |
| `verbatim_ia2::Accessible::of_event(hwnd: isize, ..)` | window 0 | `WindowHandle` |

The recording's lines change with these types (`WindowHandle` serializes as its number; `NavDir` and `Ancestor` as names). No old recording is kept compatible (memory "No old-dump compatibility"); the five recordings are made again (section 14).

## 3. Typed values in the protocol

### 3.1 Core's references and the reader's objects

Core's references, in `verbatim-protocol`:

```rust
/// A node Core holds a reference to, by its API. IAccessible2 is a kind of
/// MSAA node, as NVDA's IAccessible2 objects are its `IAccessible` class with
/// an `IAccessible2` (`NVDAObjects/IAccessible/__init__.py` 1210, 1990, 2000).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeRef {
    Uia(UiaNodeRef),
    Msaa(MsaaNodeRef),
    /// NVDA's plain `Window`: a window read by calls to Windows alone.
    Window(WindowNodeRef),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MsaaNodeRef {
    Plain(PlainMsaaNodeRef),
    Ia2(Ia2NodeRef),
}

/// Each leaf is made only by Core's parse of a reader's answer: its field is
/// private, and its `Deserialize` is the parse's, not public. The newtype
/// alone says what the id names; the reference inside carries no kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UiaNodeRef(IdRef);
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlainMsaaNodeRef(IdRef);
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ia2NodeRef(IdRef);
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WindowNodeRef(IdRef);

/// The untyped reference every newtype wraps, private to the protocol crate:
/// as it travels, the id with the object's nearest window; as Core holds it,
/// the one record its copies share, whose last drop releases the object
/// (`peer/ids.rs`, today's `IdRef<K>` without its kind parameter).
struct IdRef(Form);

impl From<Ia2NodeRef> for MsaaNodeRef {
    fn from(node: Ia2NodeRef) -> Self {
        Self::Ia2(node)
    }
}
impl From<MsaaNodeRef> for NodeRef {
    fn from(node: MsaaNodeRef) -> Self {
        Self::Msaa(node)
    }
}
impl From<UiaNodeRef> for NodeRef {
    fn from(node: UiaNodeRef) -> Self {
        Self::Uia(node)
    }
}
impl From<WindowNodeRef> for NodeRef {
    fn from(node: WindowNodeRef) -> Self {
        Self::Window(node)
    }
}
```

The reader's live objects, in `verbatim-reader-rules-rewrite`, generic only over the platform, since live and replayed calls are the two platforms:

```rust
pub enum Object<P: Apis> {
    Uia(P::Element),
    Msaa(MsaaObject<P>),
    Window(WindowHandle),
}

/// IAccessible2 only at the object itself, as NVDA asks only at child 0 (#2558).
pub enum MsaaObject<P: Apis> {
    Plain { object: P::Accessible, child: ChildId },
    Ia2 { object: P::Accessible, ia2: P::Ia2 },
}

pub enum ChildId {
    /// `CHILDID_SELF`.
    Own,
    Child(NonZeroI32),
}
```

- The reader holds each `Object<P>` in its arena under the id Core's reference carries; the reference's variant is the object's, so Core reads the API off the reference and never asks. The reader tests IAccessible2 once, in its one constructor of an `MsaaObject`, which calls `ia2_of` only for `ChildId::Own`; the answer is the variant.
- A step taking an MSAA node takes `Subject<MsaaNodeRef>`, which an `Ia2NodeRef` gives by `From`; a step taking IAccessible2 only takes `Subject<Ia2NodeRef>`; a step valid for every API takes `Subject<NodeRef>`.
- On the wire a leaf is its number (`serde(transparent)`) and the variant tag carries the API. The arena answers a reference of the wrong kind `NotHeld::WrongKind`, a defect, as today (`arena.rs` 200 to 204): only a defect reaches it.

### 3.2 Properties, reads and matchers per API

- `PropertyId` stays the one table (`verbatim-model/src/property.rs`). Each entry already says which APIs read it; `ia2` reads are added by the IAccessible2 item. Three parsed newtypes are made only from ids whose entry has that API's read: `UiaProperty`, `MsaaProperty` (which IAccessible2 objects read too) and `Ia2Property`. `UiaProperty` converts into the raw `UiaPropertyId` by `From`; no table is written twice.
- A read set is `ReadSet<R>`, typed by the reference type it is read from: `ReadSet<UiaNodeRef>` holds common ids and `UiaProperty`s, `ReadSet<MsaaNodeRef>` common ids and `MsaaProperty`s, `ReadSet<Ia2NodeRef>` those and `Ia2Property`s, and `ReadSet<NodeRef>` common ids with one list per API, each read only from a node of its variant. "Not of this API" is never asked, so `Ok(None)` again means "has none".
- `Matcher` tests only common ids, plus `Matcher::Uia(Box<UiaMatcher>)`, `Matcher::Msaa(..)`, `Matcher::Ia2(..)` whose branch holds for a node of that API alone and tests that API's ids; a node of another API does not match it, as NVDA's class-specific tests do not run on another class.
- `Matcher::Is` is typed by value: Core writes `Matcher::is::<props::Role>(Role::Dialog)`; the wire form `Is(PropertyId, PropertyValue)` is parsed at `Batch::new` with `value.kind() == id.entry().kind`, and an extension's TOML matcher by the same parse, into a private-field `Is` that only the typed constructor and the parse make.

### 3.3 Subjects, counts, budgets and text positions

```rust
/// What a step is about: a node, an earlier step's answer, or a sealed form
/// that only Core's own constructors for that reference type write.
pub struct Subject<R>(SubjectOf<R>);
enum SubjectOf<R> {
    Node(R),
    Earlier(Earlier<R>),
    Sealed(Sealed),
}
/// Private: written only through the constructors below.
enum Sealed {
    Token(TokenRef, Seal),
    MsaaEvent { ids: MsaaIds, redirect: Redirect },
    UiaWindow(WindowHandle),
    MsaaWindow(WindowHandle),
    Plain(WindowHandle),
    Focus(Seal),
}
impl Subject<UiaNodeRef> {
    pub fn token(token: TokenRef, seal: Seal) -> Self { .. }
    pub fn window(window: WindowHandle) -> Self { .. }   // the window's element
}
impl Subject<MsaaNodeRef> {
    pub fn event(ids: MsaaIds, redirect: Redirect) -> Self { .. }
    pub fn window(window: WindowHandle) -> Self { .. }   // its client object
}
impl Subject<WindowNodeRef> {
    pub fn plain(window: WindowHandle) -> Self { .. }
}
impl Subject<NodeRef> {
    pub fn focus(seal: Seal) -> Self { .. }               // its answer may be of any API
}
// From<Subject<UiaNodeRef>>, From<Subject<MsaaNodeRef>> and From<Subject<WindowNodeRef>> for Subject<NodeRef>;
// From<Subject<Ia2NodeRef>> for Subject<MsaaNodeRef>. No constructor writes a sealed Subject<Ia2NodeRef>.

pub struct Earlier<R> { place: StepPlace<R>, item: Option<u32> }   // made by Plan::add's handle

pub struct Budget(NonZeroU16);   // at most MAX_NODES (4,096): nodes reached before a pause
pub struct Steps(NonZeroU8);     // at most 100, NVDA's focus-line count; Steps::of::<99>() checks at compile time
pub struct Depth(NonZeroU8);     // levels below a subtree's start; Depth::of::<2>()
pub enum Count { Units(Bounded<1, 32>), Whole(Bounded<1, MAX_WHOLE_UNITS>) }

pub enum TextPos { Caret(TextNodeRef), Start(TextNodeRef), End(TextNodeRef), Anchor(AnchorRef) }
```

- Today's `Subject` maps: `NodeRef` to a node; `Token` to `Subject::<UiaNodeRef>::token`; `Msaa { ids, redirect }` to `Subject::<MsaaNodeRef>::event`; `Window { which: Handle(h), backend, visible }` to `Subject::<UiaNodeRef>::window(h)` or `Subject::<MsaaNodeRef>::window(h)` by the backend each writer writes, so the backend is the subject's type and is not held beside `Batch.verdicts`; `visible` goes (every writer writes `false`: `dump.rs` 268, `focus.rs` 1093, 1238, 1447, `plan.rs` 419); `Plain` to `Subject::<WindowNodeRef>::plain`, which no text step, `Activate` or `TakeFocus` takes; `Focus` to `Subject::<NodeRef>::focus` (`execute.rs` 807); `Result` and `Item` to `Earlier`.
- The reader parses a request's subject once against the slot's reference type, so a sealed form arriving for a type with no such constructor is a malformed request, refused before any call.
- `StepPlace<R>` is made only by `Plan::add`, from a step whose answer holds `R`; that settles `Subject::Result`: references stay, typed by the plan. An `Earlier` item's index past its list is a run-time fact, answered `NotThere`.
- A text position names its text by its own variant: a caret, start or end by its text node, an anchor by itself, since the reader keeps each anchor in its text's own table. `TextNodeRef` is `UiaNodeRef` today, an enum with `Ia2NodeRef` when the IAccessible2 text item lands.
- `Caret.adopt` is deleted: Core always writes `None` (`machinery/caret.rs` 325, `features/editable_text.rs` 210). `Known` becomes `Known(NodeRef)`: `Known::Runtime` has no production writer and `Known::Window` none; both go. `Payload::Progress.place`, "(0, 0) when it reports none", becomes `Option<(i32, i32)>`.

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
| IAccessible2's `controllerFor`, `errorMessage`, `detailsRelations` | `Ia2ControllerFor`, `Ia2ErrorMessage`, `Ia2Details` |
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

Each kind is an enum with one variant per tree it can walk: `Raw`, NVDA's relations with each object in its window's API (`correctAPIForRelation`); `Simple`, NVDA's simple view (section 4.6); `Uia`, a UI Automation walker from a UI Automation node. Core adds each variant through its own constructor, whose handle is typed by that variant's answer, and parses the answer against the request it sent.

```rust
pub enum Step { Parent, Next, Previous, FirstChild, LastChild }       // the five with simple forms
pub enum Relation { Step(Step), Container, Child(u16), LabelledBy, ActiveChild }  // NVDA's base NVDAObject's
pub enum MsaaRelation { NextSkipWindows }                             // defined on an MSAA class only
/// At most 10 each: `path![..]` checks the count at compile time; `TryFrom`
/// at run time, in deserialization and in an extension's parse.
pub struct RawPath(ArrayVec<Relation, 10>);
pub struct SimplePath(ArrayVec<Step, 10>);

pub struct SimpleView { unavailable: Matcher, content: Matcher }      // private: Core's one port writes it
pub enum UiaWalker { Raw, Control, Where(UiaCondition) }
pub enum UiaCondition { Property(UiaIs), And(NonEmpty<UiaCondition>), Or(NonEmpty<UiaCondition>), Not(Box<UiaCondition>) }

pub struct NodeReads<R> { pub always: ReadSet<R>, pub when: Vec<(Matcher, ReadSet<R>)> }
pub struct WalkStop { pub before: Vec<Known>, pub at: Option<Matcher>, pub most: Option<Steps> }
pub enum Direction { Forward, Back }
/// NVDA's `goneNextOnce` and `gonePreviousOnce` (`UIAHandler/browseMode.py` 352, 456).
pub enum OrderDirection { Forward { start_past: bool }, Back { start_before: bool } }

pub enum PathFrom {
    Raw { from: Subject<NodeRef>, path: RawPath, reads: NodeReads<NodeRef> },                        // => PathAnswer<NodeRef>
    Simple { from: Subject<NodeRef>, view: SimpleView, path: SimplePath, reads: NodeReads<NodeRef> }, // => PathAnswer<NodeRef>
}
pub struct MsaaRelated { pub from: Subject<MsaaNodeRef>, pub relation: MsaaRelation, pub reads: NodeReads<NodeRef> } // => Option<NodeAnswer<NodeRef>>
pub struct UiaControllerFor { pub from: Subject<UiaNodeRef>, pub reads: NodeReads<UiaNodeRef> }           // => Vec<NodeAnswer<UiaNodeRef>>
pub struct Ia2ControllerFor { pub from: Subject<Ia2NodeRef>, pub reads: NodeReads<MsaaNodeRef> }          // => Option<NodeAnswer<MsaaNodeRef>>
pub struct Ia2ErrorMessage { pub from: Subject<Ia2NodeRef>, pub reads: NodeReads<MsaaNodeRef> }           // => Option<NodeAnswer<MsaaNodeRef>>
pub struct Ia2Details { pub from: Subject<Ia2NodeRef>, pub reads: NodeReads<MsaaNodeRef> }                // => Vec<NodeAnswer<MsaaNodeRef>>

pub enum Ancestors {
    Raw { from: Subject<NodeRef>, up: UpBy, include_start: bool, stop: WalkStop, reads: NodeReads<NodeRef> },  // => CrossingWalkAnswer
    Simple { from: Subject<NodeRef>, view: SimpleView, include_start: bool, stop: WalkStop, reads: NodeReads<NodeRef> }, // => CrossingWalkAnswer
    Uia { from: Subject<UiaNodeRef>, walker: UiaWalker, include_start: bool, stop: WalkStop, reads: NodeReads<UiaNodeRef> }, // => WalkAnswer<UiaNodeRef>
}
pub enum UpBy { Parent, Container }
pub enum Siblings {                                   // Raw and Simple => CrossingWalkAnswer; Uia => WalkAnswer<UiaNodeRef>
    Raw { from: Subject<NodeRef>, direction: Direction, stop: WalkStop, reads: NodeReads<NodeRef> },
    Simple { from: Subject<NodeRef>, view: SimpleView, direction: Direction, stop: WalkStop, reads: NodeReads<NodeRef> },
    Uia { from: Subject<UiaNodeRef>, walker: UiaWalker, direction: Direction, stop: WalkStop, reads: NodeReads<UiaNodeRef> },
}
pub enum FirstChildren { /* Raw, Simple, Uia as Siblings, without a direction */ }
pub enum DocumentOrder { /* Raw, Simple, Uia as Siblings, with `way: OrderDirection` and `within: Option<Known>` for `direction` */ }
pub struct Flow { pub from: Subject<Ia2NodeRef>, pub direction: Direction, pub stop: WalkStop, pub reads: NodeReads<MsaaNodeRef> } // => WalkAnswer<MsaaNodeRef>

pub enum Subtree {
    Raw { from: Subject<NodeRef>, enter: Matcher, levels: DepthAndPause, order: Order, reads: NodeReads<NodeRef>, budget: Budget },  // => TreeAnswer
    Simple { from: Subject<NodeRef>, view: SimpleView, enter: Matcher, levels: DepthAndPause, order: Order, reads: NodeReads<NodeRef>, budget: Budget }, // => TreeAnswer
    Uia { from: Subject<UiaNodeRef>, walker: UiaWalker, enter: Matcher, levels: DepthAndPause, order: Order, reads: NodeReads<UiaNodeRef>, budget: Budget }, // => UiaTreeAnswer
}
pub struct DepthAndPause { depth: Option<Depth>, pause: Option<Pause> }    // private; DepthAndPause::new refuses from_depth > depth
pub struct Pause { pub at: Matcher, pub from_depth: Depth }
pub enum Order { Depth, Breadth }

pub enum UiaFind {
    First { from: Subject<UiaNodeRef>, condition: UiaCondition, reads: NodeReads<UiaNodeRef> },                   // => Option<NodeAnswer<UiaNodeRef>>
    All { from: Subject<UiaNodeRef>, condition: UiaCondition, reads: NodeReads<UiaNodeRef>, budget: Budget },     // => FindAllAnswer
}
pub struct UiaNormalize { pub from: Subject<UiaNodeRef>, pub walker: UiaWalker, pub reads: NodeReads<UiaNodeRef> } // => Option<NodeAnswer<UiaNodeRef>>
pub struct ChildAt { pub at: TextPos, pub edge: TextEdge, pub root: Known, pub reads: NodeReads<UiaNodeRef> }  // => Option<ChildAtAnswer>
pub enum TextEdge { Start, End }
pub struct ChildAtAnswer { pub child: NodeAnswer<UiaNodeRef>, pub past: bool }

pub enum Resume {
    Tree { paused: PausedTreeRef, budget: Budget },   // => TreeAnswer
    UiaTree { paused: PausedUiaTreeRef, budget: Budget },     // => UiaTreeAnswer
    FindAll { paused: PausedFindAllRef, budget: Budget },       // => FindAllAnswer
}

// Parsed answers.
/// The node's nearest window is its reference's (`node.window()`), held once in the record its copies share.
pub struct NodeAnswer<R> { pub node: R, pub values: PropertyReads }
pub enum PathAnswer<R> { Node(NodeAnswer<R>), Missed { at: PathPlace } }
/// What a walk along a UI Automation walker or a flow answers: it cannot cross windows.
pub struct WalkAnswer<R> { pub nodes: Vec<NodeAnswer<R>>, pub end: WalkEnd }
pub enum WalkEnd { Before(Known), Matched, Most, Exhausted, Failed { why: NoAnswer } }
/// What a walk along NVDA's relations answers, which can cross windows and APIs.
pub struct CrossingWalkAnswer { pub nodes: Vec<NodeAnswer<NodeRef>>, pub end: CrossingWalkEnd, pub probes: Vec<Probe> }
pub enum CrossingWalkEnd { Before(Known), Matched, Most, Exhausted, ProcessBoundary,
                       ParentFailed { why: NoAnswer, from: Option<WindowHandle> },
                       PlainFrom(WindowHandle), Msaa(WindowHandle) }
pub struct TreeAnswer { pub nodes: AnswerTree<NodeRef>, pub probes: Vec<Probe>, pub end: TreeEnd }
pub enum TreeEnd { Done, Paused { why: PauseWhy, walk: PausedTreeRef } }
pub struct UiaTreeAnswer { pub nodes: AnswerTree<UiaNodeRef>, pub end: UiaTreeEnd }
pub enum UiaTreeEnd { Done, Paused { why: PauseWhy, walk: PausedUiaTreeRef } }
pub struct FindAllAnswer { pub nodes: Vec<NodeAnswer<UiaNodeRef>>, pub paused: Option<PausedFindAllRef> }
pub enum PauseWhy { Matched, Budget }
/// Not Clone: moved into Resume. Each drop releases the reader's state.
pub struct PausedTreeRef(IdRef);
pub struct PausedUiaTreeRef(IdRef);
pub struct PausedFindAllRef(IdRef);
```

- **One type parameter, and only a reference type.** `NodeAnswer<R>`, `PathAnswer<R>`, `WalkAnswer<R>`, `AnswerTree<R>`, `NodeReads<R>`, `ReadSet<R>`, `Subject<R>` and `Earlier<R>` are each the same shape for every reference type, so one generic type stands for what would otherwise be four copies of a struct. Where the shape differs by tree, the type is concrete: a line along NVDA's relations can end at a process boundary, a plain window or an MSAA window and carries the probes of the windows it crossed, so it is `CrossingWalkAnswer`, and a UI Automation walker's line, which can do neither, is `WalkAnswer<UiaNodeRef>`, with no arm Core must call unreachable. No trait ties a request to its answer; each variant's constructor does.
- **Wire answers and parsed answers.** The reader's answer carries indexes: `Before(u32)` into the request's `WalkStop.before`, `Missed { at: u8 }` into the path, `parent: Option<u32>` per subtree node. Core parses each answer once against the request it sent: an index past its list, a parent not earlier than its child, or an end the variant cannot have (a crossing in a UI Automation line) is a malformed answer, a defect. The parsed types hold no index: `Before` holds the `Known` itself, `PathPlace` is private and made only by the parse, and `AnswerTree` is a tree whose nodes hold their children.
- `DepthAndPause`, `RawPath` and `SimplePath` are made only by constructors that check their bounds, which deserialization and an extension's parse call; `Budget`, `Steps` and `Depth` are bounded in their types.
- Core's standing verdicts travel once in the request (`Batch.verdicts`), filled as it is sent (today's `with_verdicts`, `peer/plan.rs` 231), and each `Resume`'s request carries them as they stand then; `Ancestors.verdicts` and `Windows::Cross` go.
- The reader compares a node with another only against nodes Core names (`WalkStop.before`, `within`, `ChildAt.root`), by NVDA's equality (today's `until` and `IsOneOf`, `node.rs` 1185 to 1270).

### 4.3 NodeReads, and where a pause falls

- A node is reached, then `reads.always` is read (in UI Automation, through the hop's cache request, NVDA's base cache request, `UIAHandler/__init__.py` 547 to 553), then `stop`, `enter` and `pause` are tested, each property read lazily into the node's record, then each `when` whose matcher holds is read. A node is never read twice in one request (today's `descend` reads every answered node twice, `execute.rs` 1002 and 1024).
- On NVDA's raw relations a path's hops read nothing. In the simple view every node a hop or move passes is tested with the view's matchers, as NVDA reads `presentationType` (`NVDAObjects/__init__.py` 909 to 980).
- A pause falls only just before a relation step, when the nodes reached have reached `budget`, or at a node matching `pause.at` at `pause.from_depth` or deeper, after its reads. A visit is never split, so a walk run in one part and in several reaches the same nodes in the same order (the earlier `Traverse` design's section 4.4, kept).
- **A paused walk's reference.** Each paused kind's reference wraps an `IdRef`, is not `Clone`, is made only by Core's parse of a paused end, and is moved into its `Resume` variant. A resume that pauses again answers a new reference for the reader's same state under a new id; one that ends answers `Done` and the reader drops the state. So a walk cannot be resumed twice, before it paused, or as another kind. Dropping the reference drops the `IdRef`, whose release reaches the keeper worker as any reference's does (`peer/ids.rs` 19 to 60, 232 to 241). A late answer of an abandoned request is still parsed, which makes the reference and drops it at once, so the reader's state is released then.
- Held state exists only where a kind can exceed its cap: a `Subtree` (a stack of levels and fetched `children` lists) and a find-all (the array of one `FindAll` call). A line resumes from its last node with a new request, holding nothing.

### 4.4 Extensions

Each kind is one op of the extension `read` interface (`docs/design/rewrite/extensions-design.md`, "Typed reads in one request"; `docs/design/rewrite/extension-api-additions.md`), in place of `related`, `ancestors` and `descendants`: `path-from`, `msaa-related`, `uia-controller-for`, `ia2-controller-for`, `ia2-error-message`, `ia2-details`, `ancestors`, `siblings`, `first-children`, `document-order`, `flow`, `subtree`, `uia-find`, `uia-normalize`, `child-at`, `resume`. A path is a `list<relation>` refused over 10 at the boundary; the tree is a variant whose UI Automation case takes a UI Automation node handle; matchers stay TOML text parsed by Core; a paused walk is a resource handle the instance owns and passes to `resume` by value. One `read` stays one `Wants` and one `Resume` of the extension's lane. The two documents are changed by the build that lands the kinds (item 1 of "Who decides", section 15).

### 4.5 The relations

Each is defined in the reader as NVDA defines it.

- **`Step`s on NVDA's raw relations: `Parent`, `Next`, `Previous`, `FirstChild`, `LastChild`**: MSAA `IAccessible/__init__.py` 1229 to 1370 (a simple child's parent is child 0; `accParent` with the window hack; `accNavigate` with the first and last child's `AccessibleChildren` fallback; `correctAPIForRelation`), with the Mozilla document's parent fallback to `NAVRELATION_NODE_CHILD_OF` (`NVDAObjects/IAccessible/mozilla.py` 172 to 187) added by the Mozilla item; UI Automation `UIA/__init__.py` 2136 to 2209 by `RawViewWalker` with the base cache request; a plain window `window/__init__.py` 255 to 292. Today's `related`, `msaa_related` and `Finder::parent` (`node.rs` 714 to 866), generalised.
- **`Step`s in the simple view**: `simpleParent`, `simpleNext`, `simplePrevious`, `simpleFirstChild`, `simpleLastChild` (`NVDAObjects/__init__.py` 982 to 1046), each passing nodes the view leaves out.
- **Steps along a UI Automation walker**: the walker's call with its condition, `GetParentElement` and the rest; `NormalizeElement` for `UiaNormalize`; `FindFirst` and `FindAll` with `TreeScope_Descendants` one call each.
- **`children`, which `Subtree` walks**: MSAA `AccessibleChildren` (`IAccessible/__init__.py` 1372); UI Automation the cached children of NVDA's base cache request with `TreeScope_Children` (`UIA/__init__.py` 2211 to 2229), a request that sets no tree filter (no `TreeFilter` in NVDA's source) and so has UI Automation's default, the control view; each child in its window's API. So `Subtree::Raw` walks UI Automation children in the control view, as today's dialog walk does. In the simple view, simple first child then simple next; along a walker, its first child then next.
- **`Container`**: `parent` (`NVDAObjects/__init__.py` 684), except an MSAA window root, whose container is `findGroupboxObject` (`IAccessibleHandler/__init__.py` 1137 to 1164; `IAccessible/__init__.py` 2336 to 2341): earlier sibling windows by `GW_HWNDPREV` until none or a self-loop, each window's class, `BS_GROUPBOX` style and visibility read by plain calls; for a candidate only, its client object's role and location; the first whose rectangle contains the subject's wins, else the parent. Lands with the `WindowRoot` item. Only on NVDA's raw relations.
- **`Child(i)`**: `accChild(i + 1)`, falling back to `children[i]` (`IAccessible/__init__.py` 1423 to 1431); UI Automation's `children[i]`; a plain window none.
- **`LabelledBy`**: an IAccessible2 object's `LABELLED_BY` relation, else `accNavigate(NAVRELATION_LABELLED_BY)` (`IAccessible/__init__.py` 1209 to 1227); UI Automation's `LabeledBy` (`UIA/__init__.py` 2492 to 2503); the base's none (`NVDAObjects/__init__.py` 1088).
- **`ActiveChild`**: MSAA `accFocus` (`IAccessible/__init__.py` 1744); the base's none (`NVDAObjects/__init__.py` 1054).
- **`MsaaRelation::NextSkipWindows`**: site 9's `_getNextSkipWindows` (`IAccessible/__init__.py` 2377 to 2387), defined on NVDA's `Groupbox` class: `next`, else the parent if its role is a window and that parent's `next` if its role is a window, then that one's first child. Core writes it only for a node it has classed as a group box.
- **IAccessible2 relations**: the relation's targets, normalized (`IAccessible/__init__.py` 1984 to 2017): `controllerFor` and `errorMessage` the first target, `detailsRelations` all, `flowsTo` and `flowsFrom` the first target.
- **`DocumentOrder`**: `OrderDirection::Forward { start_past }`: when `start_past`, the start is answered if the tree takes it (along a walker, if the walker's condition holds of it, NVDA's `isUIAElementInWalker`) and its first child is walked; otherwise its subtree is passed. Then the first child, else the next sibling, else the parent repeatedly until one has a next sibling (`UIAHandler/browseMode.py` 456 to 485). `OrderDirection::Back { start_before }`: when `start_before`, the deepest last child of the start, else the start if the tree takes it; then the previous sibling and its deepest last child; with none, the parent, answered (`browseMode.py` 352 to 391). `within` ends it `Exhausted` at the node it names without answering it. Site 16's `nextInFlow` and `previousInFlow` use it with `start_past` and `start_before` true.
- **`ChildAt`**: NVDA's narrowing loop for site 34 (`browseMode.py` 287 to 351 backward, 394 to 455 forward): the range from the position to the document's end (or start), the range's first (or last) child, its `rangeFromChild`, and while that child's range reaches past the position (`CompareEndpoints`), the range moved to the child's start (or end) and its children fetched again; then the child compared with `root`, giving none when equal; then whether the child's range lies past (or before) the position.

### 4.6 The simple view

`presentationType` (`NVDAObjects/__init__.py` 909 to 980) reads states, role, landmark, role text, a static text's whole text, name and description, with the configuration. Core writes `SimpleView`'s two matchers from its one port of it, overrides included (`WindowRoot` 2317 to 2323, UI Automation 2121 to 2127, and MSHTML, Mozilla, Office and NVDA's own windows by their items); its fields are private and its one constructor is that port. It needs, added with the `toggleSimpleReviewMode` item: properties `Landmark`, `RoleText` (IAccessible2's `roledescription` attribute, `ia2Web.py` 194; MSHTML's, `MSHTML.py` 1128; UI Automation's aria `roledescription`, `UIA/web.py` 410), `StoryBlank` (the whole text empty or white space, by NVDA's `TextInfo` choice: IA2 text, a UI Automation text pattern's document range, an edit window's text, else `basicText`) and `WindowRoot` (MSAA, `OBJID_WINDOW` and child 0 with the window role), and `Matcher::Blank(PropertyId)` (absent, empty or white space, `not x or x.isspace()`). NVDA's display model, which a UI Automation window element with the window role reads, is not ported; the reader reads `basicText` there, a gap of sites 6, 12 and 14 to 17 until the display model is.

## 5. What requests and answers look like

Each example is code that passes the workspace's lints: no `unwrap`, and `?` only in a function returning a `Result`.

**Site 1, the focus line** (`api.py` 80 to 160), sent with the focus's read in one batch:

```rust
fn focus_line(plan: &mut Plan, token: TokenRef, seal: Seal, old: &FocusLine) -> Prepared<CrossingWalkAnswer> {
    let focus = plan.add_read(Read::<FocusRead>::of(Subject::<UiaNodeRef>::token(token, seal).into()));
    plan.add_ancestors(Ancestors::Raw {
        from: Subject::earlier(focus.node()),
        up: UpBy::Parent, // UpBy::Container once the WindowRoot item ports A7
        include_start: false,
        stop: WalkStop { before: old.known(), at: None, most: Some(Steps::of::<99>()) },
        reads: NodeReads::always::<EnteredRead>(),
    })
}
// Parsed answer: CrossingWalkAnswer { nodes: [NodeAnswer { node: NodeRef::Uia(..), .. },
//                                   NodeAnswer { node: NodeRef::Msaa(MsaaNodeRef::Plain(..)), .. }],
//                           end: CrossingWalkEnd::Before(known_desktop), probes: [] }
```

**Site 4, the dialog text** (`behaviors.py` 92 to 187), four requests:

```rust
/// The walk. A focused, visible, available non-container below the top level
/// pauses it, for Core to judge NVDA's `allowFocusedDescendants` by its own
/// Dialog class choice.
fn dialog_walk(plan: &mut Plan, dialog: NodeRef) -> Result<Prepared<TreeAnswer>, LevelsError> {
    let shown = Matcher::all(nonempty![not(has(State::Invisible)), not(has(State::Unavailable))]);
    let pause = Pause {
        at: Matcher::all(nonempty![shown.clone(), has(State::Focused), not(is_any_of::<props::Role>(CONTAINERS))]),
        from_depth: Depth::of::<2>(),
    };
    Ok(plan.add_subtree(Subtree::Raw {
        from: Subject::node(dialog),
        enter: Matcher::all(nonempty![shown, is_any_of::<props::Role>(CONTAINERS)]),
        levels: DepthAndPause::new(None, Some(pause))?,
        order: Order::Depth,
        reads: NodeReads::always::<StatesRole>(),
        budget: Budget::MAX,
    }))
}
// Parsed answer: TreeAnswer { nodes, probes, end: TreeEnd::Done }, or
// TreeEnd::Paused { why: PauseWhy::Matched, walk }: Core drops `walk` when the paused
// node's container is a Dialog, else moves it into Resume::Tree { paused: walk, budget }.
// 2: Read::<Name> of the nodes past the role and previous-sibling rules (Core's).
// 3: Read::<Name> of the next siblings NVDA compares.
// 4: the whole texts of the kept nodes, with NVDA's basicText fallback.
```

**A navigator move** (site 15, `globalCommands.py` 1769), next in simple review:

```rust
fn next_in_simple_review(plan: &mut Plan, navigator: NodeRef, view: SimpleView) -> Prepared<PathAnswer<NodeRef>> {
    plan.add_path(PathFrom::Simple {
        from: Subject::node(navigator),
        view,
        path: path![Step::Next],
        reads: NodeReads::always::<ObjectSpeech>(),
    })
}
// Parsed answer: PathAnswer::Node(NodeAnswer { node: NodeRef::Msaa(MsaaNodeRef::Ia2(..)), values })
//             or PathAnswer::Missed { at } with `at` the path's first place
```

**UI Automation quick navigation** (site 34, `UIAHandler/browseMode.py` 232 to 485), next heading from the caret, one batch:

```rust
fn next_heading(plan: &mut Plan, text: UiaNodeRef, root: UiaNodeRef, heading: UiaCondition) -> Prepared<WalkAnswer<UiaNodeRef>> {
    let at = plan.add_child_at(ChildAt {
        at: TextPos::Caret(text),
        edge: TextEdge::End,
        root: Known(root.clone().into()),
        reads: NodeReads::none(),
    });
    let walker = UiaWalker::Where(UiaCondition::Or(nonempty![heading, UiaCondition::runtime_id_of(&root)]));
    // NVDA's goneNextOnce is ChildAt's `past`: one guarded step for each value.
    let walk = |start_past| DocumentOrder::Uia {
        from: Subject::earlier(at.child()),
        walker: walker.clone(),
        way: OrderDirection::Forward { start_past },
        within: Some(Known(root.clone().into())),
        stop: WalkStop { before: Vec::new(), at: None, most: Some(Steps::of::<8>()) },
        reads: NodeReads::always::<QuickNavItem>(),
    };
    let past = plan.add_document_order_if(at.past(), walk(true));
    let within = plan.add_document_order_if(at.not_past(), walk(false));
    past.or(within)
}
// Parsed answer: WalkAnswer<UiaNodeRef> { nodes: up to 8 candidates, end: WalkEnd::Most },
// from whichever guarded step ran. Core reads each candidate's range (rangeFromChild)
// in one request and judges it; it goes on from the last with a new line.
```

**A `WinEvent` tell**, a focus in Notepad's Save dialog, as the hook builds it:

```rust
fn focus_tell(hwnd: isize, thread: u32, at: Time) -> Option<ListenerTell> {
    let window = WindowHandle::new(hwnd)?;
    Some(ListenerTell::WinEvent(WinEventTell {
        event: WinEvent::Focus,
        ids: MsaaIds { window, object: ObjectId::CLIENT, child: ChildId::Own },
        thread: EventThread::from_raw(thread), // 0 is EventThread::NotReported
        at,
    }))
}
// A desktop switch: WinEvent::DesktopSwitch { input_desktop_open: true }, its window the desktop.
// A destroy: WinEvent::Destroy, object and child the window's own, nothing read.
```

## 6. The 39 sites

"Batch" means steps of one request joined by step references or conditions. "First" marks what the first build carries.

| Site | Kinds | Round trips |
| --- | --- | --- |
| A1 to A5, the relations | section 4.5 | n/a |
| A6, `presentationType` | `SimpleView` (4.6) | n/a |
| A7, `findGroupboxObject` | `Relation::Container`, `UpBy::Container` | n/a |
| G0, single property reads of a related object | `PathFrom::Raw` of one relation (first: the five `Step`s) | 1 |
| 1, focus ancestry (first) | `Ancestors::Raw(UpBy::Parent, then UpBy::Container)` with the focus's `Read` | 1 |
| 2, focus-entered speech | site 1's walk, per-class reads as `NodeReads.when` (IA role client, ids, `WS_SYSMENU`, a status bar's value) | 1 with site 1 |
| 3, IAccessible focus acceptance (first, `focused_above`) | `Ancestors::Raw(UpBy::Parent, include_start: true, stop.at: focused)`, NVDA testing the object itself first (`IAccessible/__init__.py` 882 to 885) | 1 |
| 4, dialog text (first) | section 5 | 4, plus 1 per focused node below the top level |
| 5, IAccessible alert | batch: `Read(ChildCount)`, `Subtree::Raw(enter all, reads States, Role)` guarded on a non-empty alert; the chosen nodes' object speech | 2 |
| 6, notification bar | batch: `PathFrom::Simple(FirstChild)`, `Siblings::Simple(Forward)` from it; the spoken ones' object speech | 2 (1 for `event_show`) |
| 7, status bar | batch: `Ancestors::Raw(include_start, stop.at: role StatusBar)` from the hit test, `Subtree::Raw(depth 1, reads Name, Value)` from its last node | 1 |
| 8, mouse and screen explorer | `Ancestors::Raw(include_start, stop.at: not transparent)` | 1 |
| 9, groupbox description | `MsaaRelated(NextSkipWindows)` reading Name, Role; again past a graphic of the groupbox's name; again reading Name from a static text | 2, or 3 with the graphic |
| 10, review activate | an action per node, Core's loop | 1 per attempt |
| 11, parent tree interceptor | `Ancestors::Raw(stop.before: Core's tree interceptor roots)` | 1 |
| 12, flat review position | as 11 with `Ancestors::Simple`; `getScreenPosition`: `Ancestors::Raw(include_start, stop.at: window object)` | 1 |
| 13, menu ancestry | `Ancestors::Raw(include_start, stop.before: last focus)`, reading nothing | 1 |
| 14, simple relations | `PathFrom::Simple(one step)` | 1 |
| 15, navigator moves | `PathFrom::Raw` or `PathFrom::Simple`, one relation | 1 |
| 16, next and previous in flow | `DocumentOrder::Simple(most 1)` | 1 |
| 17, say all by objects | `Subtree::Simple(enter all, budget as speech wants)`, `Resume::Tree` | 1 per part |
| 18, fake table navigation | `Siblings::Raw(stop.at: width not 0)`; first and last row `PathFrom::Raw(Parent, FirstChild or LastChild)`; a column by number `Read(ChildCount)` then `PathFrom::Raw(Child(i))` | 1; 2 for a column |
| 19, candidate lists | batch of `Siblings::Simple(Back)` and `Siblings::Simple(Forward)`, `stop.at: not a visible candidate` | 1 |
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
| 33, input composition | `PathFrom::Raw(Parent)` or `path![Parent, Parent]` reading the class | 1 |
| 34, UI Automation quick navigation | no position: `UiaFind::All`, `Resume::FindAll`; up: batch `UiaNormalize`, `Ancestors::Uia`; next and previous: `ChildAt` then `DocumentOrder::Uia`, section 5 | 1 per batch of items, plus 1 for their ranges |
| 35, web and Word documents | site 34's; a list's count: `FirstChildren::Uia(walker Control, most 1)` reading `SetSize` | 1 |
| 36, status bar searches | LibreOffice `Subtree::Raw(depth 5, enter five roles, pause.at: status bar)`; VS Code `Subtree::Raw(Breadth, pause.at: status bar or its id)`; Explorer, Notepad, Calculator `FirstChildren::Uia(walker Where(..), most 1)`; Mail `UiaFind::First`; texts `Subtree::Raw(depth 1 or 2)` | 1 |
| 37, ancestor searches | each an `Ancestors::Raw` with its stop; Total Commander's second walk from the first's last node in one batch; neighbour rules as at 31 | 1, plus 1 per false candidate |
| 38, fixed relation paths | `PathFrom::Raw` | 1 |
| 39, children until a condition | `Subtree::Raw(depth 1, pause.at: keyboard focus)`; Excel's drop-down `Siblings::Raw(Back)` over plain windows, from a `WindowNodeRef` subject | 1 |

Sites above one round trip, and why: 4 (names after the sibling rules, next names after the names, texts after both), 5 and 6 (object speech of the chosen nodes), 9 (comparisons with the groupbox's own name), 10 (an action is not a read), 18 and 24 (a count sets an index or a bound), 31 and 37 (a neighbour rule failed), 34 (the range decides acceptance).

The first build carries: the types of section 3; `PathFrom::Raw` with the five `Step`s; `Ancestors::Raw` with `UpBy::Parent`; `Subtree::Raw` and `Subtree::Uia` with walker `Raw`, with `Resume::Tree` and `Resume::UiaTree`; `UiaControllerFor`. Each deferred part, its sites, its roadmap items and its section here:

| Deferred | Sites | Roadmap items | Section |
| --- | --- | --- | --- |
| The `Simple` variants, `SimpleView`, its properties and `Matcher::Blank` | 6, 12, 14 to 17, 19 | `docs/roadmap/product.md`: `toggleSimpleReviewMode`, `reviewMode_next`, the four `navigatorObject_` moves, the in-flow moves; `docs/roadmap/extensions.md`: read the active window; `docs/roadmap/configurability.md`: `event_show` on `MSCandUI21` | 4.2, 4.5, 4.6 |
| `Siblings`, `FirstChildren` | 6, 18, 19, 24, 25, 32, 35, 36, 39 | the items naming those sites | 4.2 |
| `DocumentOrder`, `ChildAt` | 16, 34 | the in-flow moves; `UIAWebTreeInterceptor` (`docs/roadmap/browse.md`) | 4.5 |
| `UiaNormalize`, `UiaFind`, `UiaWalker::Where`, `UiaCondition` on the wire, `Ancestors::Uia` | 28, 29, 34, 36 | `UIAWebTreeInterceptor`, `UIAWebTextInfo`; the selection in a list the focus controls (`docs/roadmap/product.md`) | 4.2, 4.5 |
| `Container` | 1, 31 | `WindowRoot` (`docs/roadmap/product.md`); `event_gainFocus` on browse mode | 4.5 |
| `MsaaRelated` | 9 | `Groupbox` (`docs/roadmap/product.md`) | 4.5 |
| `Order::Breadth` | 36 | VS Code's module (`docs/roadmap/browse.md`) | 4.2 |
| `Child(i)`, `LabelledBy`, `ActiveChild`, `Flow`, the three IAccessible2 kinds, the Mozilla parent fallback | 18, 32, A2, A5 | LibreOffice's document (`docs/roadmap/office.md`), `RowWithFakeNavigation`, Mozilla, the IAccessible2 items | 4.5 |
| `UiaControllerFor`'s first selected item | Excel (`NVDAObjects/UIA/excel.py` 430) | the Excel item (`docs/roadmap/office.md`) | today's `Related(FirstSelectedItem)` has no caller; it returns as a UI Automation element-valued property |

## 7. Tells and the listener

### 7.1 One tell type per source

```rust
pub enum ListenerTell { WinEvent(WinEventTell), UiaFocus(UiaFocusTell), Uia(UiaTell), Hung(HungTell) }
/// The WinEvent's own arguments, nothing read for it.
pub struct WinEventTell { pub event: WinEvent, pub ids: MsaaIds, pub thread: EventThread, pub at: Time }
/// `idEventThread`, which Windows may give as 0.
pub enum EventThread { Known(ThreadId), NotReported }
pub enum WinEvent {
    Focus, Foreground, MenuStart, MenuEnd, PopupStart, PopupEnd, SwitchEnd, ScrollingStart,
    DesktopSwitch { input_desktop_open: bool }, Alert, NameChange, ValueChange, StateChange,
    DescriptionChange, Selection, SelectionAdd, SelectionRemove, SelectionWithin, Show, Hide,
    Destroy, SystemCaret, LiveRegionChange,
    Ia2CaretMoved, Ia2DocumentLoadComplete, Ia2AttributeChanged, Ia2PageChanged,
}
pub struct UiaFocusTell { pub element: Told, pub cached: PropertyReads, pub window: Box<WindowFacts>,
                          pub checked: Checked, pub process: ProcessKey, pub at: Time }
pub struct UiaTell { pub event: UiaEvent, pub element: Told, pub cached: PropertyReads,
                     pub window: TellWindow, pub process: ProcessKey, pub at: Time }
pub enum UiaEvent { MenuOpened, ElementSelected, WindowOpened,
                    Notification { text: String, kind: NotificationKind, processing: NotificationProcessing, activity: String },
                    Progress { percent: Percent, place: Option<(i32, i32)> },
                    PropertyChanged(PropertyChange), TextChanged, TextSelectionChanged }
/// A property and its value, its kind the property's: private, made by the
/// typed constructor and by the one parse that checks the kind.
pub struct PropertyChange { property: UiaProperty, value: Reading }
pub enum FollowTell { Changed { node: UiaNodeRef, event: FollowEvent } }
pub enum Told { Element { token: TokenRef, runtime_id: ElementKey }, Followed { runtime_id: ElementKey } }
```

- `EventThread::NotReported`: NVDA keys its limiter by the thread id as given, 0 included (`orderedWinEventLimiter.py` 43 to 79), so all of a burst's events with thread 0 share one key. Core's limiter does the same: `NotReported` is one key of its own, never a thread's; nothing else in Core reads an event's thread (the window's thread comes from the drain's read).
- `Event::agrees`, `names_its_api` and `well_formed`'s window checks (`machinery/event.rs` 145 to 191) go: a kind and its payload, a kind and its object's API, `checked` on a tell that cannot have it, and an outpost's `Told::Element` are unwritable.
- The macro that declares `WinEvent`, `UiaEvent` and the terminal and console events also generates `EventKind`, its table row (teller, source, merge, cached properties) and `kind()`, so the table and the tells cannot disagree, and `EventKind` is not sent.
- `HungTell` stays for UI Automation events alone; a `WinEvent`'s hung window is read by Core's drain. The UI Automation tells keep their runs as today.
- Each tell is sent at once, one `FromListener::Event` message as today.

### 7.2 The listener's fixes

| Fix | NVDA | Verbatim after |
| --- | --- | --- |
| A `WinEvent` tell carries the event's own arguments | the callback reads `IsWindow`, `GetDesktopWindow` and `GetClassName` (`IAccessibleHandler/internalWinEventHandler.py` 113, 127, 138); the pump reads the rest per event: `IsWindow`, `GhostWindowFromHungWindow`, `IsHungAppWindow` (`IAccessibleHandler/__init__.py` 550, 557, 570), then `shouldAcceptEvent`'s class and process (`eventHandler.py` 491, 494) | `heard_win` builds `WinEventTell` from the hook's arguments; `named_window`'s `acceptance`, `stamped`'s process, program and hung reads, `Front::read` and the root's `Front::judge` (`event.rs` 374 to 447, 697 to 740 on `replay`; `listener-logic-rewrite/src/lib.rs` 556 to 559, 600 to 610) go. Core's drain reads the window's facts (`drain.rs` 303 to 333, already made for every MSAA event, its process in `Facet`, `peer/window.rs` 41 to 47) and adds, in the same shell work, the window's run as Core's shell reads it today for the focus window (`compose::program`, `core-shell-logic/src/lib.rs` 151) and NVDA's two hung reads; a hung window's event is dropped there and starts Core's stall judgement as the `Hung` tell does today |
| A run read at the drain informs Core's program records | `appModuleHandler.update` at a focus, foreground or show (`IAccessibleHandler/__init__.py` 633, 722, 869) | a run the drain reads that Core holds no record of is recorded as a listener's `Process` is, by the same rules (`docs/design/protocol.md`, change 4), so Core's records stay one owner with two informants of the same value |
| Each event's window object is its client, but for a destroy; window 0 is the desktop; a gone window of an end is the desktop | 101 to 136 | kept in the hook's `filter` (`win_event.rs`) |
| Every kind NVDA's pump takes is told | NVDA hooks every kind of its map (`internalWinEventHandler.py` 34 to 63, 217) and its pump ends a focus run at any accepted generic event (`IAccessibleHandler/__init__.py` 1061 to 1092) | `LISTENER_KINDS` gains `ScrollingStart`, `LiveRegionChange` and the four IAccessible2 kinds; the root's `passes` kind test and the probe feature's filters go; `SetFilters` goes (section 8). Core's limiter (`pump.rs`) caps generic events at ten per thread as NVDA's does |
| Class drops in the hook alone, with the class it already read | 138 to 183: `EXCEL7` objects above 0, the IME candidate window's menu events, `Progman` and `Shell_TrayWnd` foregrounds, `MSNHiddenWindowClass` | `win_event.rs`'s `filter` keeps its drops, adds `MSNHiddenWindowClass` and drops the shell's foreground outright; `takes_of_class` (`lib.rs` 214 to 235) goes. The menu-bar focus stays in Core's limiter alone (`pump.rs` 289 to 294), as NVDA's is in its limiter (`orderedWinEventLimiter.py` 59 to 62) |
| One foreground read | NVDA reads the foreground for a foreground event at the pump (`IAccessibleHandler/__init__.py` 835) | the hook's `shown_in_front` read goes, since NVDA's callback makes none: a show is told, and Core judges the focus design's "A dialog read once it is shown" from the foreground its drain already reads; the root's second read and judgement go |
| A destroy reads nothing | `processDestroyWinEvent` in the callback makes no call (`IAccessibleHandler/__init__.py` 911 to 940) | the hook tells a destroy of object 0 and child 0, the only destroy NVDA acts on (the IME candidate rule, 924 to 940), with its window and thread; Core's drain reads nothing for it and judges it against its focus's window. No destroy is lost for its window being gone |
| `ShellForeground` removed | dropped at the callback (164 to 182) | the rewrite's keyboard hook takes a `ForegroundView` that nothing sets (`crates/verbatim-core-shell/src/keys.rs` 45) and reads the window in front itself when it is unset (`verbatim-input-windows/src/hook.rs` 246 to 266). The kind, its hook rule and its arms in Core (`acceptance.rs` 122, `focus.rs` 165, `kinds.rs`, `what.rs` 925) go |
| The limiter keyed by the event's thread | `(eventID, window, objectID, childID, threadID)`, `threadID` the event's (`internalWinEventHandler.py` 69 to 76, 192) | `pump.rs`'s `Key.thread` is `WinEventTell.thread`, an `EventThread`; `Owner::Unread` goes |
| The desktop switch's input desktop | `processDesktopSwitchWinEvent` reads `OpenInputDesktop` (786 to 813) | read in the hook as the replay build does (`WindowsApi::input_desktop_opens`), the one pump read made there: Core's drain does not read it, and it keeps `DesktopSwitch` unwritable without its payload |
| Ignored processes | none: NVDA's own windows are its own process | the root's `root_ignored` goes with its read; Core's drain, which reads the window's and its root's process, drops an ignored process's event (Core already holds the list, `core-shell/src/first.rs` 98) |

### 7.3 Program exits, watched by Core's shell

Today Core writes `ToListener::Watch(NonEmpty<ProcessRun>)` (`peer/message.rs` 249) from its program records (`docs/design/protocol.md`, change 4), and the listener opens each run and waits on it (`verbatim-reader-windows/src/shell.rs` 122 to 170), telling `FromListener::ProcessExited(run)` (`listener-logic-rewrite/src/lib.rs` 143, 687 to 700).

After, only that moves: the same watch, written from the same records at the same points, goes to Core's own shell, which already launches the listener and the outposts and waits on their exits (`crates/verbatim-core-shell/src/shell.rs` `close_pipe`'s `ExitWait`, 1063 to 1075; `Item::Exited`, 113 to 122; `exited`, 1208). For each run the shell opens the process by id for `SYNCHRONIZE` and limited query and compares its creation time with the run's, as the listener's `open_to_wait` does today, then:

- **Running**: an `ExitWait` on the handle posts `Item::ProgramExited(run)` to Core's inbox when it ends. The shell steps it as Core's `ProcessExited` input is stepped today (`reducer.rs` 1355 to 1366: the application's `Exited`, the withdrawn answers pruned, its outposts closed `NotThere`, 2475 to 2481), and closes the handle only after that step, so no other process can take the id while Core still holds a record of the run.
- **Already exited, or its id names a later process**: told exited at once, as today (`shell.rs` 125 to 127 on the listener's side).
- **Refused or failed** (unopenable): not watched and not told, logged, as today (129 to 149); such a run's record ends as change 4 says, at a `Process` of an opened run of its id.
- A second watch of a run already watched does nothing, as today.

`ProcessRun { pid, created }`, `ProcessKey`, the readers' runs, Core's program records and the control protocol are unchanged. No waiting state is added: the shell's table of waits is the listener's, moved. Since the shell lives as long as Core, the re-watch at each listener's `Launched` (change 4's "a job queued at a listener's `Launched` writes `Watch` of every `Run` record") goes.

What the listener's watch did, and who relied on it:

| Did | Relied on by | After |
| --- | --- | --- |
| Told `ProcessExited` for each watched run's exit | Core's records, withdrawn answers and outposts (`reducer.rs` 1355 to 1366, 2475 to 2481); tests `front.rs` 855, `peers.rs` 843 | the shell's `Item::ProgramExited`, the same input; the tests write the item |
| Told it at once for a run already gone at the watch | Core's records | the same, from the shell's open |
| Dropped its own record of the exited run (`forget`, `lib.rs` 690 to 697) | the listener's check that a tell's run is current (`lib.rs` 665 to 673) | the listener keeps the record until its id names a later run, which replaces it as change 4 already says; a tell of an exited run cannot come, so the check judges as before. The cost is a record per exited program until its id is reused |
| Was rebuilt from Core's whole list at each listener launch | a listener relaunch | not needed: the shell does not relaunch |

This reverses `docs/roadmap/product.md` 641 ("Core learns an application's exit once, from the listener") and `docs/design/protocol.md` 257 and change 8 ("The listener stays the one watcher of a program's exit"), by Dickson's ruling of 2026-12-11; the build rewrites them. NVDA learns an exit at each focus change by a zero wait on each module's handle (`api.py` 103; `appModuleHandler.py` 272 to 290, 609 to 620); Verbatim's wait tells it at once, which the outposts' ending needs (`docs/roadmap/product.md` 640). The IME candidate items need the destroy of a candidate window's object with its window (`IAccessibleHandler/__init__.py` 924 to 940), which the destroy tell carries, and the shows of the candidate classes, which Core's drain accepts by the class it reads (`eventHandler.py` 506 to 514); neither needs a process on the tell.

## 8. What the replaced code takes in and gives out

Found by grep over the rewrite's crates for each type and field (`Related`, `Ancestors`, `Descendants`, `Walk`, `Windows`, `Known`, `WalkEnd`, `Subject`, `IdRef<Node>`, `SetFilters`, `Filters`, `passes`, `ShellForeground`, `takes_of_class`, `adopt`, `WindowOf::`, `Known::Runtime`, `Payload`, `agrees`, `names_its_api`, `RawWindows`, `ProcessRaw`, `ToListener::Watch`, `ProcessExited`, `stamped`), then each caller and callee followed.

| Old input or output | Who relies on it | Maps to |
| --- | --- | --- |
| `Related { relation, set }` | API matrix (`msaa/step_related.rs`, `common.rs`, `contract/mod.rs`), reader tests, `reader-windows/src/programs/table.rs` 28; no Core caller | `PathFrom::Raw` one relation; `UiaControllerFor`; `FirstSelectedItem` to the Excel item (section 6) |
| `Ancestors.until`, today's `WalkEnd::Met(i)` | Core's focus line (`peer/plan.rs` 375 `of_event`, via `cx.rs` 694), `read_and_commit` (`machinery/focus.rs` 1342), the completion (`plan.rs` 418) | `WalkStop.before`, `CrossingWalkEnd::Before(Known)` |
| `Ancestors.depth`, today's `WalkEnd::PlainFrom` | the focus line (`MAX_DEPTH` 64) | `WalkStop.most` (99, NVDA's), `CrossingWalkEnd::PlainFrom` |
| `Ancestors.include_subject` | `completion` (true) | `include_start` |
| `Ancestors.verdicts`, `Windows::Cross { verdicts }`, `with_verdicts` | Core's verdicts | `Batch.verdicts` |
| `Ancestry.probes`, `Descended.probes` | Core writes them as verdicts | `CrossingWalkAnswer.probes`, `TreeAnswer.probes` |
| today's `WalkEnd::Top`, `ProcessBoundary`, `ParentFailed`, `Msaa` | the focus line, the completion, the listener's stop at an MSAA window | `CrossingWalkEnd::Exhausted` and its other variants, unchanged in meaning |
| `focused_above` (`machinery/focus.rs` 1119), `Ancestors` to the top reading states | NVDA's `shouldAllowIAccessibleFocusEvent` | site 3's `Ancestors::Raw(include_start: true, stop.at: focused)` |
| `Descendants { walk: Walk { depth, view, matcher, prune, descend, include_subject, limit, nodes, windows } }` | the dialog (`features/announcement/dialog.rs` 52, Control view, `descend`, Cross), the dump (`machinery/dump.rs` 267, Raw, `Windows::Raw`) | the dialog: site 4's `Subtree::Raw`, whose UI Automation children are the control view's as today; the dump: `Subtree::Uia` with walker `Raw` from `Subject::<UiaNodeRef>::window`. `matcher`, `prune` (no production user) go; `limit` and `nodes` become `Budget` |
| `Descended.complete` | nobody (the dialog ignores it: a dialog past 4,096 nodes gives a cut text) | `TreeEnd::Paused`, which Core must handle; the dialog resumes |
| `Descendant.parent`, `root` | the dialog's and dump's tree parse | the parsed `AnswerTree`; `root` goes (one start) |
| `found.holds` for a later condition | batch conditions | true when a walk answered a node or met a known one, as today |
| `IdRef<Node>` and the node's API carried beside it | every answer and step | `NodeRef` and its leaves (section 3.1) |
| `Subject::Node`, `Token`, `Msaa`, `Plain`, `Focus`, `Result`, `Item` | every step | section 3.3's constructors and `Earlier` |
| `Subject::Window { which, backend, visible }` | `dump.rs` 268, `focus.rs` 1093, 1238, 1447, `plan.rs` 419, `batch/parse.rs` 271, 305, `batch.rs` 1151 | `Subject::<UiaNodeRef>::window` or `Subject::<MsaaNodeRef>::window` by the backend each writes; `visible` goes, every writer writing `false` |
| `Known::Runtime`, `Known::Window`, `Identity::known` | no production writer | deleted |
| `WindowOf::TopLevelOf`, `Focused`, `Foreground` | no production writer | deleted; Core's `StartWindow` is the one |
| `Caret.adopt` | always `None` | deleted |
| `RawWindows` and its impls (`composed.rs` 1051, `verbatim-scenario-replay/src/untyped.rs` 203, `verbatim-win32/src/system_windows.rs` 61) | Core's shell's `Composing` (`core-shell-logic/src/lib.rs` 25 to 140), the reader's acceptance (`event.rs` 714), the untyped replay | `WindowsApi` and `ProcessApi`; each test of `Composing` over a scripted `RawWindows` runs over the scripted API |
| `ProcessRaw` | `program()` (`answers/windows.rs` 158 to 174) | `ProcessApi`'s answers, parsed by `ProcessState` as today |
| `Tell { kind, payload, object, window, checked, process }` | Core's intake (`reducer.rs` 1509 to 1587, `machinery/event.rs`), queue merge (`MergeKey`), pump, drain, acceptance, `what.rs`, `thing.rs`, the listener's crew | section 7.1's types; `MergeKey` from `kind()` and the object |
| An MSAA tell's window facts, run and hung report | `pump.rs` 228 (thread), `what.rs` 848 (class), `thing.rs` 134 (root, root owner, class), `focus.rs` 152 to 197, Core's program records and stall judgement | the event's thread; the drain's read, with the run and hung reads |
| `ToListener::Watch`, `FromListener::ProcessExited`, the listener's `watched` and waits | section 7.3's table | Core's shell (section 7.3) |
| `ListenerAsk::SetFilters(Filters)`, answered `FiltersSet` once the start's registrations are made; the readiness stage "its listener's first filters are set" (`reducer.rs` 240, 612); `Owner::Filters` and `filters_failed` (1473 to 1485, 1880 to 1885); `features.rs` 414 | Core's startup, which relies on it for "the listener's registrations are made", and the probe feature's tests | `ListenerAsk::Barrier`, which the listener answers `Idle` only once its desktop registration is made and no work is left (`listener-logic-rewrite/src/lib.rs` 80 to 86, 385 to 396); a failed registration ends the listener with `StartFailed` (290 to 299), which answers it as today. Core's readiness waits on it; `filters_failed` becomes the barrier's failure; `SetFilters`, `FiltersSet`, `Filters`, the `Registering` list's filters and `set_filters` go |
| The root's `takes` kind table and destroy shape (`lib.rs` 153 to 211) | every `WinEvent` | the hook's `filter`, whose kinds are the hook's install |
| `ShellForeground` | none in the rewrite (section 7.2) | deleted |
| The listener's per-application probes of the last half second (`lib.rs` 97 to 104) | the UI Automation focus check | unchanged |

What else relied on the old code, each given a test that passes on the old code first: today's `WalkEnd`'s six ends through the focus job; `found.holds` after a walk that met a known node and one that answered none; the listener's stop at an MSAA window (`tests/msaa.rs`); the probe test (`tests/msaa.rs` 642); an application's exit ending its record and closing its outposts (`tests/peers.rs` 843); a run gone before its watch told at once; the readiness waiting for the listener's registration.

`Barrier` covers the startup: it is answered only after the registration, and at Core's start the listener holds no work but what Core asked, so the readiness is not later. No kind of request is added; one is removed.

### The protocol split's roadmap item

`docs/roadmap/skeleton.md`'s protocol split is updated by this design: its "a `Tell` holding its process once" is superseded by the `WinEvent` tell with no process and the UI Automation tells' one `ProcessKey` (section 7.1); its "same-name types renamed" is section 2.2 with the renames the split makes; and it gains part 1 of this design (section 12).

## 9. Further invalid values removed

Beside sections 3, 4 and 7: `Walk.limit <= nodes` (one `Budget`); `Walk.view` with an MSAA start (a walker only in a `Uia` variant); `Follow.node` and `extra` become `UiaNodeRef` (an MSAA node registered nothing, `execute.rs` 48 to 85); `Matcher::IsAnyOf(_, [])`, `All([])`, `Any([])` and `UiaCondition`'s `And` and `Or` take `NonEmpty`; `FindText.limit` and `calls` become `NonZero`. Left to the text design: the text steps' `whole`, `trim`, `char_offset` and `through` combinations, and a range's two ends of two texts (section 17).

## 10. Speech

| Sequence | NVDA | Verbatim today | Verbatim after |
| --- | --- | --- | --- |
| Focus A, a state change (or another accepted event of a kind now told) in the foreground application, focus B, within one pump | "A, B" (the accepted event ends the focus run, `IAccessibleHandler/__init__.py` 1061 to 1092) | "B" (the filters remove the state change) | "A, B" |
| Return from a UAC prompt, the lock screen or Ctrl+Alt+Delete | the focus, 200 ms after the return | nothing on main (every desktop switch dropped as malformed); the focus on `replay`, which reads the input desktop | the focus, as NVDA |
| A dialog of more than 4,096 nodes | the whole text | a cut text | the whole text |
| A focus line deeper than 64 ancestors | 99 ancestors, then the desktop | 64, then plain windows | NVDA's |
| Site 34's previous item (when built) | the deepest last child in the walker (`UIAHandler/browseMode.py` 365 to 372) | not built | as NVDA |
| Every other sequence | | | unchanged |

The parity entry `docs/parity/backends.md` (approved 2026-10-20), which states "A, B" against "B" for the old outpost path, is rewritten by the build as matching NVDA; `docs/design/live-focus.md` section 6.8 is then true.

## 11. Cost

### Calls per `WinEvent`

Measured today (`dialog_in_notepad`): 68 or 69 calls per built event, 224 built of 697 callbacks, about 1 ms each, 193 then dropped; 108 of 122 window destroys lost.

| Kind | NVDA, callback | NVDA, pump | Verbatim after, hook | Verbatim after, Core's drain |
| --- | --- | --- | --- | --- |
| Destroy | 0 (`processDestroyWinEvent`, 911 to 940) | none (not queued) | 0 | 0 |
| Any other, window live | `IsWindow` (114), `GetClassName` (138): 2 | `IsWindow` (550), `GhostWindowFromHungWindow` (557), `IsHungAppWindow` (570), `GetClassName` (`eventHandler.py` 491), `GetWindowThreadProcessId` (494): 5 | `IsWindow`, `GetClassName`: 2 | per distinct window per drain: its acceptance read (today's, which includes the class and process), the ghost and hung reads, and the run's read (open, creation time, image, exit code) per distinct process |
| An end with window 0 or gone | `IsWindow` when non-zero, `GetDesktopWindow` (127), `GetClassName`: 2 or 3 | as any other, of the desktop | the same: 2 or 3 | as any other |
| Foreground | as any other | plus `GetForegroundWindow` (835) | as any other | the foreground is in the acceptance read already |
| Alert | as any other | plus `GetAncestor` and `GetClassName` (`eventHandler.py` 517 to 518) | as any other | the parent's class is in the acceptance read already |
| Desktop switch | as an end on the desktop | `OpenInputDesktop` and `CloseDesktop` (793 to 795) | plus `OpenInputDesktop` and its close: 5 | none |

The hook's calls are NVDA's callback's, plus the desktop switch's two pump calls. Core's drain makes per distinct window per drain what NVDA's pump makes per event. Two differences from NVDA stay, outside this design's rulings: the acceptance read reads more of the window than `shouldAcceptEvent` (root, root owner, styles); and the run's read, which NVDA makes once per process as its module is made (`appModuleHandler.py` 145, 179), is made per distinct process per drain, since runs stay as today with no lookup by id. The build measures every count on the re-made recording.

### Wake-ups per event

NVDA's out-of-context hook runs its callback on its main thread (`internalWinEventHandler.py` 217, flags 0), one wake per event, and pumps once per request window, at once for a focus, else within 10 ms (`core.py` 55, 1180 to 1199).

Verbatim, today and after: per told event, the hook thread's callback (NVDA's one), the listener root's wake, one pipe message waking Core's reader thread, and a reducer step that queues it; Core's pump (`pump.rs` 20 to 22, NVDA's rule) then groups the queued events into one pump per request window. Telling every kind NVDA's pump takes adds, in `dialog_in_notepad`, about 193 tells, so about 193 root wakes, Core reader wakes and reducer steps over the scenario, and no added pumps. The build measures them as a figure; it is revisited only if it becomes a real issue (Dickson, 2026-12-11).

### Other costs

- **Round trips** per site: section 6. A round trip measured 0.89 to 1.17 ms median in debug with recording on. The dialog text takes 4 (about 4 ms) where today takes 1, and its reads per node fall from about ten (225 MSAA property reads, 47 ms of today's 399 ms walk) to NVDA's two.
- **Program exits**: one open and one pool wait per watched run, as the listener makes today, now in Core's process; no call is added.
- No lock, thread or timer is added.

## 12. Order against the replay build and the protocol split

The replay build (branch `replay`) is landing the raw API traits and rewriting `verbatim-reader-rules-rewrite`'s `event.rs`, `node.rs`, `platform.rs` and `answers.rs`, `verbatim-reader-windows` and `verbatim-live`. Everything here touches those files, so the build starts when it lands, in three parts, each landing whole (memory "No gaps between builds"):

1. Within the protocol split (`docs/roadmap/skeleton.md`): `verbatim-protocol` made from `verbatim-model`'s `peer/` and `cause.rs` with `verbatim-raw`'s API traits, call enums, `Recorded` and `Replayed`; `verbatim-raw`'s recording format into `verbatim-recording`; the raw traits' typed arguments (section 2.3), `RawWindows` and `ProcessRaw` merged, and the other duplicates of section 2.2, with the five recordings made again: they change the recording's lines, which part 2's replays need.
2. Core's references and the reader's objects, subjects, properties and matchers (section 3), the typed tells, the listener's fixes and the exit watch in Core's shell (section 7), with Core's drain taking the window facts and runs.
3. The walk kinds' first build (section 6) with site 4.

Nothing starts before the replay build lands; this design's review runs meanwhile.

## 13. Size

| Part | Today (lines) | After (estimated) | NVDA (lines) |
| --- | --- | --- | --- |
| Walk types and executor (`peer/batch.rs`, `peer/step.rs`, `execute.rs`, `node.rs` walks) | about 950 | about 1,000 first build, 1,150 with the simple view | about 590: relations (330), `simple*` (65), `getDialogText` (96), `setFocusObject`'s loop (80), `shouldAllowIAccessibleFocusEvent` (19) |
| A `WinEvent`'s path to Core (`win_event.rs` 675 and `event.rs`'s `WinEvent` part on `replay`, the root's `takes`, `passes` and filters) | about 1,000 | about 650 | about 285: the callback (127), the limiter (128), `processDestroyWinEvent` (30) |
| Exit watching (the listener's watch and waits; Core's shell's after) | about 150 | about 130 | about 40: `cleanup` and `isAlive` |
| Tells (`peer/tell.rs` 267, `peer/window.rs` 219, Core's `event.rs` checks) | about 650 | about 550, the macro included | n/a |

About 1.7 times NVDA's lines for the walks and 2.3 times for the `WinEvent` path, whose remainder is the hook's install, the recording and the typed boundary. Figures to report, not a gate.

## 14. Tests

From the rewrite's "Three kinds of test" (`docs/design/rewrite/design.md`):

- **Unit tests** of each walk kind's executor over the scripted API, one per end, per pause point and per relation, and a walk run in one part and in several giving equal answers; each shown failing first on an executor broken on purpose (one that reads a record twice, or pauses mid-visit). Core's answer parse, one test per index and end kind, each shown failing on a broken answer. The reader's `MsaaObject` constructor: no `ia2_of` for a simple child. Unit tests of the listener's filter for each class drop and destroy shape. Core's limiter with `EventThread::NotReported`. Core's shell's exit watch: a running run told at its exit and its handle closed after the step; a run gone at the watch told at once; an unopenable run not told.
- **Compile-fail tests**, one per row of section 17 marked "compile-fail".
- **Replay**: the five recordings, made again after part 1, replay through the new kinds and tells with unchanged speech but for section 10's first row, for which the build records a scenario ("focus A, a state change, focus B").
- **The API matrix**: one row per relation in each API and per walk kind, replacing the `Related` and `Ancestors` rows; one for `ia2_of`; one for UI Automation's children in the control view.
- **End to end**: the dialog and focus scenarios unchanged; the desktop switch scenario; an application's exit closing its outpost.

## 15. Decisions

For Dickson:

1. **The extension read op's WIT** (item 1, a public contract): the sixteen ops of section 4.4 replace `related`, `ancestors` and `descendants` in `docs/design/rewrite/extensions-design.md` and `extension-api-additions.md`. Recommended as written.

Where his rulings of 2026-12-11 met the code, for him to confirm or reverse:

- `WindowHandle`, `ThreadId` and `Pid` stay in `verbatim-model`, not `verbatim-protocol`, because the model's property values, tree and speech types name them and the protocol depends on the model (section 2.1). `verbatim-raw`'s recording format goes to `verbatim-recording` rather than the protocol, so speech and audio, which depend on `verbatim-recording`, are not rebuilt by a message change.
- With the exit watch in Core's shell, the listener keeps a record per exited program until its id names a later run (section 7.3). This reverses `docs/roadmap/product.md` 641 and `docs/design/protocol.md` 257 and change 8, as he ruled; the build rewrites them.

Claude's (Claude, 2026-12-11), each reversible:

- Core's `NodeRef` and the reader's `Object<P>` as the one representation of an object in its API on each side; `Backend` kept as the window verdict.
- Each duplicate's surviving type and crate in section 2.2; `UiaPropertyId` as the raw id beside the table (a change to the recording's lines).
- The kinds as enums with a variant per tree; `CrossingWalkAnswer` and `WalkAnswer<R>` as two answer shapes; relations split into `Step`, `Relation` and `MsaaRelation`; `ChildAt` as its own kind for site 34's narrowing.
- Wire answers with indexes, parsed once by Core into index-free answers.
- Names that say what each type holds: `NodeAnswer<R>` (one node with its read values, its window held by its reference), `WalkAnswer<R>` and `WalkEnd` (a walk that cannot cross windows), `CrossingWalkAnswer` and `CrossingWalkEnd` (one along NVDA's relations), `PathAnswer<R>` and `PathPlace`, `TreeAnswer`, `UiaTreeAnswer`, `FindAllAnswer` and `AnswerTree<R>` for a subtree's and a find's answers, `PausedTreeRef`, `PausedUiaTreeRef`, `PausedFindAllRef`, `WalkStop`, `UpBy`, `OrderDirection`, `DepthAndPause`, `NodeReads<R>`, `PropertyChange`. References end in `Ref` (`NodeRef`, `UiaNodeRef`, `MsaaNodeRef`, `PlainMsaaNodeRef`, `Ia2NodeRef`, `WindowNodeRef`, `TokenRef`, `AnchorRef`, `TextNodeRef`, `PausedTreeRef`, `PausedUiaTreeRef`, `PausedFindAllRef`), so a reference never reads like the object.
- Subjects' sealed forms written only by constructors per reference type.
- Matchers per API by `Matcher::Uia`, `Msaa` and `Ia2` branches over a common core; `ReadSet` typed by reference.
- Comparison with Core-named nodes as the one node-to-node test inside the reader.
- `Pause.from_depth` for site 4, so a dialog's focused button at the top level does not pause the walk.
- `SetFilters` replaced by the existing `Barrier`.
- `EventKind` generated from the tell enums and taken off the wire.
- The roadmap's 50 citations of the planned traversal design now cite this one; the skeleton's protocol split item names part 1.

Found while settling `ShellForeground`, outside this design: nothing in the rewrite sets the keyboard hook's `ForegroundView`; the hook falls back to the window in front.

## 16. The tables

### Facts added or changed

| Fact | Owner | Writers | Readers |
| --- | --- | --- | --- |
| An object's API and whether it is IAccessible2 | the reader's arena record of the object | the reader, once, in its one `MsaaObject` constructor | Core, from each answer's `NodeRef` variant |
| A paused walk's state | the reader's worker arena, under the paused reference's id | the executor, as it pauses | the executor, as it resumes |
| A node's record within a request | the request's walk state | the executor, once per property | the walk's tests and its answer |
| A `WinEvent`'s window facts, run and hung state | Core's drain read (`Shell::acceptance`) | Core's shell | the drain's acceptance, Core's program records, `Thing::told`, `chosen_told`, the stall judgement |
| A watched run's exit | Core's shell's waits | the shell, from its `ExitWait` | Core's program records |
| A `WinEvent`'s thread | the tell | the hook (`idEventThread`) | Core's limiter |
| The kinds told | the hook's install (`LISTENER_KINDS`) | none at run time | the hook |
| Core's verdicts | Core | Core, as each request is sent | the walk, per request |

No fact is held twice, checked by grep after the moves: the MSAA tell's window facts and run move to the drain's read alone (`tell.window` and `tell.process` keep no MSAA reader after section 8's rows); the watch moves whole from the listener to Core's shell, and no `watched` set stays in the listener; Core's program records stay one owner, told by the listener's `Process` and the drain's read the same value under the same rules; `Filters` has no copy left; a window subject's backend is its type, not a field beside `Batch.verdicts`; the IA2 answer lives in the arena and the reference's variant, which is its reading, not a copy that can change.

### Decisions made outside Core's running job

| Decision | Made by | Facts | Sees them in order? |
| --- | --- | --- | --- |
| A node's `stop.at`, `enter`, `pause` | the reader | that node's properties | yes, it reads them |
| `WalkStop.before`, `within`, `ChildAt.root` | the reader | Core's nodes as sent | as of the request; Core judges the end at its turn and reads again if a commit replaced its line, as today |
| Where a pause falls | the reader | the budget and `pause` | yes |
| A crossed window's API | the reader | hung state, class, Core's verdicts, a probe | as today (`api_of`) |
| A `WinEvent`'s class drop | the hook | the window's class | yes, it reads it |
| Whether a watched run still runs | Core's shell | the process's handle and creation time | yes, it opens it |

### Mechanisms added for speed

None.

### Lifecycle states added and removed

Added: the paused walk (three kinds of reference, held in the worker's arena). Moved, not added: the exit waits, from the listener's shell to Core's. Removed: the listener's filters and `SetFilters`; the re-watch at each listener launch; `Descended.complete`; the MSAA tell's window facts carried from callback to drain.

### States: invalid values each new type can hold

Section 17 lists every type with what was tried.

### Order

| Rule | Kept by |
| --- | --- |
| A walk resumes at most once, only after it paused, as its own kind | the paused references: not `Clone`, made only by the parse, moved into their `Resume` variant |
| A property of a node is read at most once per request | the node's record |
| A pause falls only before a relation step, never inside a visit | one check point in the executor |
| An IAccessible2 query only after the object is proven IAccessible2 | `Ia2Api` takes `I2`, made only by `ia2_of` in the one constructor |
| A `WinEvent`'s facts are read after it is drained, never before | the tell has no field for them |
| A run's handle is closed only after Core has stepped its exit | the shell drops the wait's handle after the step |

### Threads

| Resource | Used on | Blocked on | Dropped on |
| --- | --- | --- | --- |
| The COM objects a paused walk holds | the worker that walked them | that worker | that worker's arena; a release goes to a thread allowed to block, as kept nodes do |
| The live IAccessible2 object (`IAccessible2` and its `IAccessible`) | the worker that made it | that worker | as any held object |
| The hook's class reads | the hook thread | nothing that sends an application a message | |
| A watched run's handle | Core's shell thread; the pool's wait | the open; nothing after | Core's shell thread, after the exit's step |

No thread is added.

### Lifetimes

| Resource | Owner | Until |
| --- | --- | --- |
| A paused walk | the worker's arena | Core drops its reference or resumes it, or the worker or reader ends |
| A node's record | the request's walk state | the request's end, or the paused walk's |
| An anchor | its text's table in the arena | Core drops it or the text's node is released |
| A watched run's wait | Core's shell | the run's exit has been stepped, or Core ends |
| The listener's record of an exited run | the listener | its id names a later run, or the listener ends |

### Failures

| Failure | Becomes |
| --- | --- |
| A relation's call fails or its object is gone | the relation gives none: `PathAnswer::Missed`, a line's next step, a subtree's child left out |
| A parent read fails | `CrossingWalkEnd::ParentFailed` or `WalkEnd::Failed` |
| A property read fails | `Reading`'s `NoAnswer`, absent to a test, as today |
| `ia2_of` fails or answers a null | not IAccessible2, as NVDA treats a failed or null `QueryService` (`IAccessibleHandler/__init__.py` 340 to 346) |
| A `Resume` of a walk the reader no longer holds (its worker ended) | `NotThere` |
| A wire answer's index past its list, or an end its variant cannot have | a malformed answer, a defect, as any |
| The drain's window read fails | the event dropped `Unread`, as today |
| A run cannot be opened to watch | not watched and not told, logged, as today |
| The pool cannot start a wait | logged as a defect; the run is not watched, as the listener's shell did before ending (`reader-windows/src/shell.rs` 163 to 170), but Core is not ended for it |

### Test tools

| Tool | Can produce what reality cannot | Cannot produce what reality can |
| --- | --- | --- |
| The scripted API | a cycle in a tree, a tree changing between pause and resume in ways no application does; an IAccessible2 object at a simple child | timing between a pause and its resume, which the recordings carry |
| Replay over recordings | none: it answers only recorded calls | calls no recording made, which the matrix and end-to-end runs cover |

## 17. Every type tried

Each type this design defines or changes, with the invalid values tried against it. "Compile-fail" marks a compile-fail test the build writes; "parse" a value the one parse refuses at its boundary; "run time" a value no type can refuse, with why.

| Type | Invalid value tried | Result |
| --- | --- | --- |
| `NodeRef`, `MsaaNodeRef`, leaves | a leaf made by Core, not by a reader's answer | compile-fail: private fields; no public `Deserialize` |
| `UiaNodeRef` and the other leaves, `TokenRef`, `AnchorRef`, the paused references | a reference of one kind passed as another | compile-fail: each is its own newtype; the untyped `IdRef` inside is private to the protocol crate, so no code outside it can rewrap one |
| `IdRef` | a kind written twice that disagrees (a UI Automation newtype over a reference marked IA2) | removed: `IdRef` has no kind parameter; the newtype is the only statement of the kind |
| `NodeAnswer<R>` | a window beside the node that differs from the reference's | removed: the window is held once, in the reference's record |
| `NodeRef`, `MsaaNodeRef` | an IAccessible2-only step on a plain MSAA or UI Automation node | compile-fail: the three IAccessible2 kinds and `Flow` take `Subject<Ia2NodeRef>`, which nothing else converts into |
| reference leaves | a number the arena holds as another kind | run time: the wire carries a number; only a defect writes it, answered `NotHeld::WrongKind` |
| `Object<P>`, `MsaaObject<P>` | an IAccessible2 object at a simple child | compile-fail: `MsaaObject::Ia2` has no child field |
| `MsaaObject` constructor | `ia2_of` asked for a simple child | run time, one function: the raw call takes the `IAccessible` alone, which a simple child shares with its parent, so the type cannot tell the two calls apart; the one constructor asks only for `ChildId::Own`, with a unit test |
| `ChildId` | 0 meant as a child | compile-fail: `Own` is its own variant over `NonZeroI32` |
| `Subject<Ia2NodeRef>` | a sealed IAccessible2 object | compile-fail: no constructor; a wire form is a malformed request at the reader's parse |
| `Subject<UiaNodeRef>` | a window read in MSAA | compile-fail: `Subject::<UiaNodeRef>::window` reads the element |
| `Subject<WindowNodeRef>` | a text step, `Activate` or `TakeFocus` on a plain window | compile-fail |
| `Earlier<R>` | an earlier step whose answer holds another reference type | compile-fail: `StepPlace<R>` is made by `Plan::add` from the step's answer type |
| `Earlier` item | an index past its list | run time: the list's length is known only when it runs; `NotThere` |
| `Step`, `Relation`, `MsaaRelation` | `Container`, `LabelledBy` or `Child(i)` in the simple view; `NextSkipWindows` on a UI Automation node or plain window; `Container` along a walker | compile-fail: `SimplePath` holds `Step`s; `MsaaRelated` takes `Subject<MsaaNodeRef>`; `UpBy` is only in `Ancestors::Raw` |
| `MsaaRelation` | `NextSkipWindows` on an MSAA node that is no group box | run time: the class is Core's choice, so Core writes it only for a node it classed as one; on another node it runs NVDA's algorithm, which is defined on any MSAA object |
| `RawPath`, `SimplePath` | 11 relations | compile-fail for `path!`; parse for `TryFrom` and deserialization. An empty path answers the start itself, which is valid |
| `WalkAnswer<UiaNodeRef>` | a window crossing or probes in a walker's line | compile-fail: `WalkEnd` has no crossing and `WalkAnswer` no probes; the parse refuses a wire answer with one |
| `CrossingWalkAnswer`, `TreeAnswer`, `PathAnswer<R>` | `Before(i)`, `Missed { at }` or a node's parent past its list | parse: the parsed types hold the `Known` itself, a private `PathPlace` and a tree |
| `OrderDirection` | backward with a forward-only flag | compile-fail: each direction has its own flag |
| `DepthAndPause` | a pause from a depth past the walk's depth | parse: `DepthAndPause::new` refuses it, and deserialization calls it |
| `UiaFind` | a budget on a find-first | compile-fail: `First` has no budget |
| `UiaWalker`, `UiaCondition` | `Where` of the raw view beside `Raw` | compile-fail: `UiaCondition` has no view variant |
| `UiaCondition` | `And` of nothing; a property with a value of another kind | compile-fail for the empty list (`NonEmpty`); the leaf `UiaIs` is made by the typed constructor per property or by the parse at `Batch::new` |
| `ReadSet<R>` | a UI Automation property read from a walk that answers only MSAA nodes | compile-fail: `ReadSet<MsaaNodeRef>` holds no `UiaProperty` |
| `Matcher::Is` | a property with a value of another kind | parse at `Batch::new` and the extension parse; the typed constructor cannot write it |
| `Matcher::Uia(..)` on an MSAA node | none invalid: it does not match, as NVDA's class tests do not run on another class | |
| `PausedTreeRef`, `PausedUiaTreeRef`, `PausedFindAllRef` | a resume twice; a resume of a walk that never paused; a find's state resumed as a subtree's | compile-fail: not `Clone`, made only by the parse, each its own type and `Resume` variant |
| `TextPos` | an anchor of one text with another text | compile-fail: an anchor names its text itself |
| Two `TextPos` of a range | ends in two texts | run time, left to the text design: two run-time references cannot be compared by type; the reader's per-text table answers `NotThere` |
| `Budget`, `Steps`, `Depth`, `Count` | 0; over the bound | compile-fail for `of::<N>()`; parse otherwise; private fields |
| `SimpleView` | matchers not from `presentationType` | compile-fail: private fields, one constructor, Core's port |
| `WinEventTell` | a desktop switch without its input desktop; a process or window facts on the tell | compile-fail: the payload is in the variant; the tell has no such field |
| `EventThread` | thread 0 taken as a thread | compile-fail: `NotReported` is its own variant; `Known` holds a `ThreadId`, which is non-zero |
| `WinEventTell.ids.window` | a window gone by the drain | run time: the drain's read answers it gone, as NVDA's pump sees |
| `PropertyChange` | a value of another kind than the property's | parse: private fields; its typed constructor and the parse make it |
| `ListenerTell`, `FollowTell` | an outpost's MSAA tell; a listener's followed node; `checked` on a non-focus tell | compile-fail: each source and kind has its own type |
| `WindowHandle`, `ThreadId`, `Pid` | 0 | `new` answers `None`; no public field |
| `GuiThreadOf` | thread 0 meant as a thread | compile-fail: the foreground is its own variant |
| `NavDir`, `Ancestor` | an integer Windows does not define | compile-fail |
| `UiaPropertyId`, `UiaAttributeId` | an id UI Automation does not know | run time: ids are registered at run time, so a number cannot be refused by type; UI Automation's own `E_INVALIDARG`, carried by the call's `Result` |
| `Ia2Api` | a plain MSAA object or a UI Automation element | compile-fail: it takes `I2` |
| `Known(NodeRef)` | a node of another reader generation | run time: answered as not met, as today (`links.rs` 787 to 801) |
| `Item::ProgramExited(run)` | an exit of a run the shell did not watch | run time: the shell posts it only from its own wait, and Core's records ignore an exit of a run they do not hold, as today |
