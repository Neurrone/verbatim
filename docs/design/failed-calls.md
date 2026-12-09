# A failed call into an application says why: design

The skeleton item "A failed call into an application says why" (`docs/roadmap/skeleton.md` 64; Dickson, 2026-12-09 and 2026-12-10). Today a failed call is `CallError::Failed` with no reason (`crates/verbatim-reader-rules-rewrite/src/platform.rs` 17 to 27), the reason is dropped where the Windows platform parses the error (`crates/verbatim-reader-windows/src/platform.rs` 749 to 776), a failed property read reaches Core as no value (`crates/verbatim-reader-rules-rewrite/src/values.rs` 230), and nothing logs it. This design carries the reason from the one decode to every place that takes it and into Core, logs it there, and sweeps the protocol for every other message that encodes a miss or a failure in its own way.

## Assessment

- The build needs no new kind of request or reply: every change is a field's or a variant's type inside an existing message (CLAUDE.md, "Who decides", item 4). Nothing waits for Dickson.
- Three kinds cross the pipe: a timeout, an answer the reader cannot use, and any other failure with its code. Rejected, denied, not implemented and invalid argument are told apart only in the logs, by the code's name, until a rule needs one: the web phase's ports of `ia2Web.py` and `gecko_ia2.py` (section 2) add their kind then.
- Verbatim's own refusal of a call, made when its worker was abandoned, never reaches the wire: it ends the job inside the reader, whose answer the crew already drops.
- Speech does not change, with one exception that fixes a defect toward NVDA: an application whose call answers `E_ABORT` on a live worker is read today as Verbatim's own refusal (section 7, the `E_ABORT` row).
- The rewrite's messages get their own property-read and tell-payload types, because the shared ones are used by 104 files (`grep -rln "PropertyAnswer\|PropertyValues\|answers_in_order" crates`), most of them old code that is being deleted.
- Size: about 610 production lines and 400 test lines changed or added, against about 90 lines of NVDA's `COMError` handlers and log levels for the behaviour.

## 1. Rulings and old code

- The roadmap item (Dickson, 2026-12-09 and 2026-12-10).
- CLAUDE.md, "Coding Standards": no fallback that could only be a logic bug; a miss from outside parsed at the boundary into a type whose variants name it. "Design principles": parse rather than validate; one owner and one representation per fact.
- `docs/design/protocol.md` line 22 and change 7 (281): a refused "still there" check is no fact about the application (Claude, 2026-12-07); line 279: `Failed` is a call's failure, `NotThere` an object gone; change on text reads (378): `Chunks.chunks` is `NonEmpty`, a read with no unit fails. This design keeps the first ruling's point, that a refusal is no fact about the application, and stops sending the refusal at all (section 3, "Verbatim's own refusal").
- `docs/porting/dont-translate.md`: a reshape the model forces is described in the doc comment that cites NVDA's lines.
- The AsOf item (`docs/roadmap/skeleton.md` 76): kept facts are judged only through their owner. Section 10 checks this build against it.
- The coordinator's rulings on this design's review (Claude, 2026-12-10), recorded in section 13.

What the old readers did with a failed call (`crates/verbatim-outpost`, `crates/verbatim-listener`), found by `grep -rn "ReadError::Failed\|CallFailure::\|tracing::debug!.*fail" crates/verbatim-outpost/src crates/verbatim-listener/src`:

| Old behaviour | Where | Kept as |
|---|---|---|
| A failed read carried its reason as text, `ReadError::Failed(String)`, the error's display with its HRESULT | `verbatim-outpost/src/outpost/read.rs` 67 to 72, made at 125, 127, 1358, 1524 and `batch.rs` 947, 961 | the decoded `AppFailure`, its code kept and named in the log (section 3) |
| The step's outcome logged that reason at debug | `batch.rs` 1361, 1377; `msaa_object.rs` 100, 223; `uia_object.rs` 86 | the step outcome's taker logs it at debug (section 5, the `From<CallError> for Unanswered` row) |
| A timed-out text-pattern fetch was told from a gone one: gone ended the read, a timeout answered "unanswered" and kept nothing, so the next read fetched again | `text_reads.rs` 273 to 284 | `AppFailure::TimedOut`; the rewrite keeps no pattern between calls (`verbatim-reader-windows/src/platform.rs` 260 to 268 fetches it per call), so nothing is kept to refetch |
| A kept element's failed read was logged and the walk went on | `verbatim-listener/src/listener/asked.rs` 803 to 806 | `WalkEnd::ParentFailed` carries the reason; logged at its taker |
| Gone was not logged | all of the above | unchanged: a gone object is a normal race, answered `NotThere` |

Nothing the old code reported is lost: each reason it logged is logged at the same level, with its code named.

## 2. How NVDA treats a failed call

A failed property read is read as empty by the getter itself, in the same process:

- UI Automation: `_getUIACacheablePropertyValue_handlesCOMErrors` returns `onError` on a `COMError` (`nvda/source/NVDAObjects/UIA/__init__.py` 1155 to 1170), and `_get_states` reads every flag through it with `onError` false (1984 on); `_get_name` returns `""` (1883 to 1887); `_get_UIAAutomationId` `""` (1866 to 1871); `_get_UIAFullDescription` and `_get_UIAHelpText` `""` (1919 to 1929); `_get_role` takes a failed toggle-state read as "not supported" (1904 to 1907); `_get_location` `None` (2348 to 2352); `_get_hasFocus` false (2404 to 2408); `_get_shouldAllowUIAFocusEvent` allows the focus when its read fails (1632 to 1636).
- MSAA: `_get_name` (`nvda/source/NVDAObjects/IAccessible/__init__.py` 973 to 976), `_get_value` (979 to 984), `_get_description` (1174 to 1178) and `_get_keyboardShortcut` (1180 to 1185) give `None`; `_get_IAccessibleRole` gives 0 (1044 to 1058), `_get_IAccessibleStates` 0 (1081 to 1087); the identity read gives none (798 to 801); `_isEqual` compares those emptied values (906 to 959).
- Two UI Automation getters let a `COMError` escape: `_get_UIAValue` (2358 to 2362) and `_get_keyboardShortcut` (1934 to 1946). The escape ends the event's handling with a log line (`nvda/source/eventHandler.py` 327 and 357 to 358). Verbatim reads both from the element's cache, filled by the one call that read the node; a failure of that call fails the node's whole read, and a read from a filled cache is local (section 5, the cached read). Nothing here changes what Verbatim says.
- The log tells failures apart by HRESULT: `Logger.exception` writes `E_ACCESSDENIED`, `CO_E_OBJNOTCONNECTED`, `EVENT_E_ALL_SUBSCRIBERS_FAILED`, `RPC_E_CALL_REJECTED`, `RPC_E_CALL_CANCELED`, `RPC_E_DISCONNECTED` and `RPC_S_SERVER_UNAVAILABLE` at debug-warning, as expected failures, and every other at error (`nvda/source/logHandler.py` 333 to 380). Two rules tell a code apart: `E_NOTIMPL` (`NVDAObjects/IAccessible/ia2Web.py` 411 to 414: no MathML attribute) and `E_INVALIDARG` (`virtualBuffers/gecko_ia2.py` 304 to 307: not a child of this document). Neither is in the skeleton; each adds its kind when it is ported.

## 3. The failure type and the one decode

### The types

```rust
// verbatim-model, peer/failure.rs: on the wire.

/// How an application's call failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppFailure {
    /// UI Automation's transaction timeout: a busy provider said nothing.
    TimedOut,
    /// The call answered with what the reader cannot use, or reported a failure with no
    /// failure code.
    Unreadable,
    /// It failed with this code.
    Code(FailureCode),
}

/// A failure's HRESULT: negative, by its parse, so that no success code stands for a failure.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "i32", into = "i32")]
pub struct FailureCode(NonZeroI32);

/// Why a call has no answer, as a message carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoAnswer {
    /// What it was made on is no longer there.
    Gone,
    /// It failed, so.
    Failed(AppFailure),
    /// The reader broke its own rule, logged on its defect target where it was found.
    Defect,
}

/// Why a step failed: what `StepOutcome::Failed` and `StepFailed::Failed` carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failure {
    /// A call failed, so.
    Call(AppFailure),
    /// An act was not made: its request's deadline had passed (`execute.rs` 369).
    PastDue,
    /// A text read the application answered with no unit (`protocol.md`, the `NonEmpty` rule).
    NoUnit,
    /// Verbatim broke its own rule, logged on its defect target where it was found.
    Defect,
}
```

```rust
// verbatim-reader-rules-rewrite, platform.rs: inside the reader, never serialized.

/// Why a call has no answer.
pub enum CallError {
    Gone,
    Failed(AppFailure),
    /// It was not made: its worker was abandoned. No fact about the application.
    Refused,
    Defect,
}

/// A call refused because its worker was abandoned: what `CallError::sendable` gives
/// instead of a message's error.
pub struct Abandoned;

impl CallError {
    /// The error as a message carries it, or `Abandoned`.
    pub fn sendable(self) -> Result<NoAnswer, Abandoned>;
}
```

- `AppFailure` is not named `CallFailure`, which `verbatim_uia::CallFailure` (`verbatim-uia/src/com.rs` 66) already is.
- `Gone` keeps no code: every rule treats every gone code alike, as an object no longer there, and the old code did not log it. The recording keeps the raw code (section 6).
- `FailureCode` can hold `UIA_E_TIMEOUT`, which `TimedOut` names: only `AppFailure::of_code` makes an `AppFailure`, and the readers' decode calls only it (section 9, "States").
- `Failure` is the step's own type because a step fails for reasons that are not a call: an act past its due, a read with no unit, a defect. One small type per question, as `peer/failure.rs` 1 to 3 already says of its types.
- `Defect` replaces each `CallError::Failed` made for Verbatim's own logic bug (section 5, "Defects"): until now such a bug read as an application's failure.
- Comments in `verbatim-model` cite `docs/` or nothing, never NVDA's source (`xtask/src/tiers.rs` 61 classes the model as platform-neutral).

### The codes

One table in `peer/failure.rs` is the only list of codes in the readers and the model:

```rust
/// The codes a log names, each with its name in Microsoft's headers.
const NAMED: &[(i32, &str)] = &[ /* UIA_E_TIMEOUT, UIA_E_ELEMENTNOTAVAILABLE, E_ABORT,
    E_ACCESSDENIED, E_FAIL, E_INVALIDARG, E_NOINTERFACE, E_NOTIMPL, CO_E_OBJNOTCONNECTED,
    EVENT_E_ALL_SUBSCRIBERS_FAILED, RPC_E_CALL_CANCELED, RPC_E_CALL_REJECTED,
    RPC_E_DISCONNECTED, RPC_E_SERVER_DIED, RPC_E_SERVER_DIED_DNE, RPC_S_CALL_FAILED,
    RPC_S_CALL_FAILED_DNE, RPC_S_SERVER_UNAVAILABLE, and HRESULT_FROM_WIN32 of
    ERROR_ACCESS_DENIED and ERROR_TIMEOUT */ ];
```

- `FailureCode`'s `Debug` writes the name and the hexadecimal code, `E_ACCESSDENIED (0x80070005)`, or the code alone for one not named. Every log line shows a code through it.
- `AppFailure::of_code(code: i32) -> AppFailure`: `TimedOut` for `UIA_E_TIMEOUT`, `Code` for any other negative code, and `Unreadable` for zero or a positive code.
- A success or zero code inside an error is `Unreadable`, not `Code`: the call reported a failure and named none, so there is no code to log, and `Code(0)` would be a valid-looking value standing for a miss (CLAUDE.md, "Coding Standards"). The `windows` crate makes such errors for a null out-parameter; `verbatim-uia` reads each one it knows as "none" before it reaches the readers (`client.rs` 119 no parent, 364 no children; `element.rs` 203 and 278 none found; `shape/by_id.rs` 156 a step reaching nothing), and `Error::from_win32()` with no last error set gives one (`probe.rs` 96 names that case). Any other reaching the decode is `Unreadable`.
- The gone codes stay where they are, per API, in the libraries' own predicates (`verbatim_uia::element_is_gone`, `verbatim-uia/src/com.rs` 41 to 53; `verbatim_ia2::is_gone`, `verbatim-ia2/src/acquire.rs` 67 to 75). Reason: unifying them would turn an MSAA `RPC_S_SERVER_UNAVAILABLE` from failed into gone, a change Core sees.

### The one decode

`failure(gone: fn(&windows::core::Error) -> bool, error: &windows::core::Error) -> CallError` in `verbatim-reader-windows/src/platform.rs`, replacing `uia`, `failed` and `msaa` (749 to 776):

1. `Refused` when the code is `E_ABORT` and `verbatim_win32::calls::abandoned()` says this thread's gate is dead. `failure` reads the gate once, itself, after the library has returned; once the recording's writers land, that read is made through the recorder as a `gate` call, so the reading decided on is the one recorded, with the signature unchanged (`docs/design/recording.md`, section 3.1).
2. `Gone` when `gone(error)`: `element_is_gone` for a UI Automation call, `verbatim_ia2::is_gone` for an MSAA one.
3. Else `Failed(AppFailure::of_code(error.code().0))`.

- The gate's query: the gate fails a refused call with `E_ABORT` (`verbatim-win32/src/calls.rs` 65 to 79), which an application may also return, so the decode asks the gate. `calls::check()` cannot be the query: it asks `Charge::is_dead`, and the refusing gate of the root and hook threads logs a defect in `is_dead` (`verbatim-reader-windows/src/events.rs` 115 to 129), so a second ask logs the refusal twice. `Charge` splits in two: `is_dead`, which logs nothing, and `refused`, which `check` calls when it refuses and where the refusing gate's defect line moves. `calls::abandoned() -> bool` asks only `is_dead`. A gate never comes back once dead (`calls.rs` 1 to 7); a lease is dropped only by `Effect::Abandon` (`verbatim-reader-windows/src/shell.rs` 649 to 650).
- The library's `verbatim_uia::CallFailure` (`TimedOut`, `Gone`, `Other`, each with its error) is decoded by the same function on its inner error (`platform.rs` 760 to 765 today).
- The window message: `verbatim_ia2::Unanswered::Failed` (`verbatim-ia2/src/window.rs` 59) becomes `Failed(HRESULT)`, the thread's last error read as an `HRESULT` right after `SendMessageTimeoutW` fails and before `IsWindow` (122 to 126), which may set the last error. `Unanswered` stays `Copy`. The platform's arm (632) gives `Failed(AppFailure::of_code(code))`; `Gone` and `Abandoned` stay as they are (gone by `IsWindow`, a read of Windows).
- The provider probe: `RawProbe::AccessDenied` merges into `RawProbe::Failed(u32)`, which keeps the Win32 error (`verbatim-uia/src/probe.rs` 93 to 96, 143 to 147). The probe's verdict keeps only what NVDA's check judges, a timeout and a gone window; every other error reaches the platform's `provider` (`verbatim-reader-windows/src/platform.rs` 603 to 610) raw, which logs `AppFailure::of_code` of it as an `HRESULT` and answers `ProviderAnswer::Failed`, as today (`probe.rs` 124).
- The MSAA identity: `identity_string` (`verbatim-ia2/src/accessible.rs` 346 to 358) answers `windows::core::Result<Option<Vec<u8>>>`: no `IAccIdentity` interface or no data is `Ok(None)`; a failed gate count or `GetIdentityString` call is the error. The platform's identity read (660 to 680) decodes it with `failure`, logs it, and takes it as no identity, as NVDA's identity read does (798 to 801). Its two old callers in `verbatim-ia2/src/acquire.rs` (1126, 1763) keep their behaviour with `.ok().flatten()`.
- The world platform decodes a recorded failure, `Recorded::Failed(code)`, with `AppFailure::of_code` in both places it meets one: `value` (`verbatim-reader-rules-rewrite/src/world.rs` 166 to 167) and the read of named elements (381 to 383). A replay records gone as its own `Gone` line (`verbatim-world/src/format.rs` 94), so the world never decodes gone from a code.
- Failures the boundary makes without a code are `Unreadable`: a value of a type the readers do not read (`value_of`, 795 to 799), a non-element where elements are named (`elements`, 367 and 377; the world's `Element` and `Elements` in `value`, and its non-element values at 383), and an MSAA object with no window (`object_window`, 648).
- The walker's `ok_or(CallError::Failed)` after it was just set (227, 234) goes by construction: the walker is made, stored and returned in one path.

### Verbatim's own refusal

A refusal is a fact about Verbatim's worker, not the application, and only an abandoned worker meets one. It never crosses the pipe:

- On a worker: a step whose call is refused answers `Unanswered::Abandoned`, a reader-internal variant with no `StepOutcome`; the run stops there, and the worker completes with a new `worker::Outcome::Abandoned` (`verbatim-reader-rules-rewrite/src/worker.rs` 82). The crew drops an abandoned worker's completion, whatever it is (`crew.rs` 266 to 278), and a live worker's gate is never dead, so a live worker completing `Abandoned` is a defect the crew logs and answers as the step failed with `Failure::Defect`.
- On a callback thread, which builds a tell's checks and reads (`event.rs`): such a thread has no gate (`calls::install` is called only by the worker, `verbatim-reader-windows/src/worker.rs` 108, and by the refusing gate, `events.rs` 137, which callback threads never install), so a refusal there is a defect. `sendable` gives `Err(Abandoned)`, which the taker logs on the defect target and sends as `NoAnswer::Defect`. `NotHeard::Refused` (`event.rs` 241, logged at `events.rs` 278 to 281) stays the defect-only path it is today.
- The ruling of `protocol.md` line 22 answered a refused "still there" check `Failed`; that answer was never sent, since the refused worker's answer is dropped, so no behaviour Core sees depends on it.

### What crosses the pipe

Every kind crosses, in five places, each a field's type in an existing message: `StepOutcome::Failed(Failure)`; a property's read, `Result<Option<PropertyValue>, AppFailure>`; a tell's window, `Result<Option<Box<WindowFacts>>, NoAnswer>`; a tell's check reads, `Result<bool, NoAnswer>`; and the failed walk's end, `WalkEnd::ParentFailed { why: NoAnswer, from: Option<WindowHandle> }`. Reason: Core logs the kind with the job that gave up (`Decision::GaveUp`, `crates/verbatim-core-rewrite/src/machinery/reducer/runner.rs` 190, whose `GaveUp` carries `StepFailed` by `Debug`). A kind adds a few bytes to a failed answer only; a successful one is unchanged but for the property read's `Ok` wrapper.

## 4. The sweep of the protocol's types

The rewrite's protocol is `verbatim_model::peer` with the model types its messages carry. Found by:

```
grep -n "pub enum\|pub struct\|Option<\|Failed\|NotRead\|Unreadable\|NotThere\|Missing\|Gone\|Result<\|: bool" crates/verbatim-model/src/peer/*.rs
grep -n "pub enum\|pub struct\|Option<\|Failed" crates/verbatim-model/src/tell.rs crates/verbatim-model/src/property.rs crates/verbatim-model/src/request.rs
grep -rn "crate::tell::\|crate::property::\|crate::request::" crates/verbatim-model/src/peer
```

and the shell's inputs to Core's reducer (`crates/verbatim-core-rewrite/src/machinery/reducer.rs` 60 to 140). The old protocol (`verbatim_model::protocol`, `tell::Event`, `tell::AcceptanceFacts`, `tell::TellWindow`, `tell::Checked`) is not the rewrite's (`grep -rln "verbatim_model::protocol" crates/verbatim-*-rewrite crates/verbatim-reader-windows` finds none) and goes with the old crates.

### Converted

| Type | Where | What it encodes today | Becomes |
|---|---|---|---|
| A property's answer, `PropertyAnswer.value: Option<PropertyValue>` in `PropertyValues`, carried by `NodeRead.values` and `Tell.cached` | `property.rs` 1221 to 1233; `peer/batch.rs` 662; `peer/tell.rs` 30 | `None` for no value and for a failed read (`values.rs` 230) | the rewrite's own `peer::PropertyRead { id, value: Result<Option<PropertyValue>, AppFailure> }` and `PropertyReads` (section 11, "The rewrite's own types") |
| A property set's field and accessor, and their check | `peer/set.rs` 68 to 100, `take` 128 to 141; `property::answers_in_order` and `SetMismatch` (`property.rs` 1245, 1319), re-exported at `set.rs` 6 | `Option<V>`, failure folded | `Result<Option<V>, AppFailure>`, accessor `Result<Option<&V>, AppFailure>`; `answers_in_order` and `SetMismatch` written in `peer/set.rs` over `PropertyReads` |
| A property change's value, `Payload::PropertyChanged.value` | `tell.rs` 214 to 220, carried by `peer/tell.rs` 32 | `None` for no value and for a failed or gone states read (`event.rs` 284) | the rewrite's own `peer::Payload`, `value: Result<Option<PropertyValue>, AppFailure>` |
| A tell's window, `TellWindow { Found, NoWindow, Failed }` | `peer/window.rs` 60 to 74 | a variant standing for any failed walk, gone and refused included (`event.rs` 451 to 458), with no reason | `Result<Option<Box<WindowFacts>>, NoAnswer>` |
| A check's read, `Read<bool> { Answered, Failed }`, in `Checked.keyboard_focus` and `Kept` | `tell.rs` 180 to 187; `peer/tell.rs` 159 to 172 | a failure with no reason; an answer of another type also read as failed (`event.rs` 549 to 553) | `Result<bool, NoAnswer>`; an answer of another type is `Failed(Unreadable)` |
| A step's failure, `StepOutcome::Failed` | `peer/batch.rs` 1440 | any failure, call or not, no reason | `Failed(Failure)` |
| Core's step failure, `StepFailed::Failed` | `peer/failure.rs` 31 | the same | `Failed(Failure)` |
| A failed walk's end, `WalkEnd::ContinueFrom(WindowHandle)` and `WalkEnd::DepthLimit` | `peer/batch.rs` 203 to 207 | two variants each standing for a failed parent read, made only at `node.rs` 306 (`grep -rn "DepthLimit" crates --include=*.rs`) | one variant, `ParentFailed { why: NoAnswer, from: Option<WindowHandle> }`; Core's one arm takes both today (`focus.rs` 2088 to 2090) |

### Kept, with the reason

| Type | Where | Why it stays |
|---|---|---|
| `Outcome<R>` | `peer/message.rs` 52 | whole-request endings, each its own variant (ADR 0003); no fold |
| `Unanswered` | `peer/failure.rs` 9 | Core's request endings, each its own variant |
| `NotRead` | `peer/failure.rs` 39 | a union of the two above, no fold |
| `StepRefusal` | `batch.rs` 1555 | refusals, not failures |
| `Missing` | `peer/batch.rs` 1421 | what was not there |
| `IsOneOf => Option<u32>` | `peer/batch.rs` 419 | `None` is "none of them"; a failed call fails the step |
| `Activate => Option<ActionName>` | `peer/batch.rs` 424 | not built (`execute.rs` 574); its build decides |
| `CaretAt.selection`, `.offsets`, `.char_offset`; `Chunks.padded`, `.char_offset`; `Moved.char_offset` | `peer/batch.rs` 718 to 729, 805 to 814, 855 to 864 | misses ("when asked", "where the text counts by them"); a failed read fails the step (`execute/text.rs` 166 to 167, 201 to 202, 331 to 332) |
| `Chunks.chunks: NonEmpty<Chunk>` | `peer/batch.rs` 809 | ruled (`protocol.md`, the text read's units); the empty read is `Failure::NoUnit` |
| `Descended.complete` | `peer/batch.rs` 702 | false only at a limit (`execute.rs` 840 to 843) |
| `NodeWindow.process: ServedBy`, `.program: ProgramOf`; `Program.name: AppName`; `ProcessKey::Unopenable` | `peer/program.rs` 23, 87, 115, 136, 153 | reads of Windows, not calls into an application, each miss its own variant (`protocol.md`, change 19) |
| `WindowFacts`' options | `peer/window.rs` 16 to 58 | reads of Windows; `parent_class` folds "no parent" with "parent gone", a race of Windows' own reads |
| `WindowFacet.process: Option<Pid>` | `tell.rs` 72 | a read of Windows; ruled (Claude, 2026-11-27, in its doc comment) |
| `Checked.probe: Option<Probe>` | `peer/tell.rs` 161 | `None` when none was needed or the window went (`event.rs` 546; `provider()` answers only gone or refused, `platform.rs` 603 to 610); Core takes no probe as "no provider", as NVDA's check does when its call fails (`focus.rs` 1199 to 1203) |
| `ProviderAnswer { Provider, NoProvider, TimedOut, Failed }` | `request.rs` 130 to 140 | the probe's answer, a window message's, each judged by NVDA's check (`docs/parity/backends.md`, "The UIA provider probe"); the failure's code is logged at the boundary (section 3) |
| `HeldIds.event: Option<MsaaIds>` | `request.rs` 442 | `None` for an object with no identity string; a failed identity read gives none, as NVDA's (`IAccessible/__init__.py` 798 to 801), logged at the boundary (section 3) |
| The shell's inputs `LaunchFailed`, `Unopened`, `Integrity::Unreadable` | `reducer.rs` 94, 100; `links.rs` 374 | Core's launches and reads of Windows, not calls into an application |

## 5. Every place that takes a failure, and its log

### Logging as it exists

- `verbatim-reader-windows` logs with `tracing` (41 lines, `grep -rn "tracing::\|DEFECT_TARGET" crates/verbatim-reader-windows/src`), defects on `verbatim_model::DEFECT_TARGET`.
- `verbatim-reader-rules-rewrite`, `verbatim-outpost-logic-rewrite` and `verbatim-listener-logic-rewrite` log nothing directly (0 lines by the same grep). The roots log through `Effect::Log(&'static str)` and `Effect::Defect(&'static str)` (`reader.rs` 43 to 46), which the shell writes at debug and on the defect target (`shell.rs` 655 to 658); these carry no value.
- Core logs through `Decision` (`reducer.rs` 221 to 280); `GaveUp` carries the job's failure by `Debug`.
- Workers already log (`worker.rs` 115); logging and latency (`docs/design/logging-latency.md` 3.2) puts every failed call a taker handles and Core's decisions at `debug`, keeping `warn` for Verbatim's own non-routine failures, and routes every thread's lines through one writer (3.4) without changing call sites.

### The rule

- The taker logs: the place that turns a failure into something else (an outcome, a message's field, a choice) logs it once, at `debug`, with one `tracing::debug!(?why, "...")` naming what it did with it. Failures are routine in real applications (a busy provider, a closing window), so `warn` would put a line per event in every log at `info`; `debug` is the old code's level (section 1).
- A defect is logged where it is found, on `DEFECT_TARGET`, and its taker logs nothing more.
- A taker in a root logs nothing new: the root's effects carry no value, and its decision is visible from its effects. Its failure is logged by the thread that decoded it, as it posts it (the two registration rows below).
- "Once" is held by tests, not by review alone: the scripted-platform tests of section 8 count the lines each failure writes, with a counting subscriber as `verbatim-core-shell/src/tests.rs` 42 to 45 does, and assert exactly one per failure on each taker's path.
- `verbatim-reader-rules-rewrite` gains `tracing`, already a workspace dependency and on the reducer path's allowed list (`xtask/src/tiers.rs` 221); `cargo hakari generate` runs with it. Its code runs on workers and callback threads, never on a root (`event.rs` callbacks, `execute.rs` and `node.rs` on workers).

### The 33 sites

`grep -rn "CallError::Failed" crates --include=*.rs | grep -v "tests\.rs\|/tests/"` gives 33 lines. Each:

| Site | What it does today | After, and its log |
|---|---|---|
| `verbatim-listener-logic-rewrite/src/lib.rs` 298 | a failed start registration ends the listener, `StartFailed` | unchanged; the registration thread logs the `CallError` as it answers (`verbatim-reader-windows/src/events.rs` 405) |
| `verbatim-outpost-logic-rewrite/src/lib.rs` 441 | a failed follow registration ends the follow | unchanged; logged by the registration thread (`events.rs` 440) |
| `verbatim-reader-rules-rewrite/src/event.rs` 451 | a notification's failed walk reads as no window | unchanged (NVDA's notification handler); logs the error |
| `event.rs` 454 | any failed walk is `TellWindow::Failed` | `window: Err(error.sendable())`, a refusal sent as `Defect` (section 3); logs it |
| `event.rs` 508 | a failed sibling read is `Read::Failed` | `Err(..)`, the placeholder test unchanged (`!= Ok(true)` returns); logs it |
| `execute.rs` 98 | a failed or refused "still there" check fails the step | `Failed(Failure::Call(kind))`, or `Unanswered::Abandoned` for a refusal; logged at the next row |
| `execute.rs` 288 | `From<CallError> for Unanswered`: failed and refused are `Failed` | `Gone` to `NotThere(Object)`, `Failed(kind)` to `Failed(Call(kind))`, `Refused` to `Abandoned`, `Defect` to `Failed(Defect)`; the step's outcome logs the `Failure` once, where `calls` writes it (`execute.rs` 374 to 380) |
| `node.rs` 471 | an element with no nearest window fails | `Failed(Unreadable)`, logged here: a node needs a window to be routed |
| `node.rs` 672 | an object not among its parent's children fails | `Failed(Unreadable)`, logged here |
| `platform.rs` 46 | the doc comment of `TextLength::most` | follows the next row |
| `platform.rs` 49 | a count past `i32` fails | `Defect` (below) |
| `text.rs` 345 | a count past `i32` fails | `Defect` (below) |
| `text.rs` 352 | no count of the passed text matched what the provider gives | `Failed(Unreadable)`, logged here |
| `values.rs` 230 | a failed property read is no value | `Err(kind)` in that property's read; logs it with the property's id |
| `world.rs` 140 | a deed the recording lacks fails | `Defect` (below) |
| `world.rs` 147 | a read the recording lacks fails | `Defect` (below) |
| `world.rs` 167 | a recorded element or failure where a value is read fails | `Recorded::Failed(code)` is `Failed(AppFailure::of_code(code))`; `Element` and `Elements` are `Failed(Unreadable)`, as the Windows platform's `value_of` |
| `world.rs` 383 | a recorded value of the wrong kind for elements fails | `Failed(Unreadable)`; a recorded failure through `value`, as above |
| `verbatim-reader-windows/src/platform.rs` 227 | the raw walker, just stored, read back | removed by construction |
| `platform.rs` 234 | the control walker, the same | removed by construction |
| `platform.rs` 264 | an element with no text pattern is a failed read | a miss: `document`, `selection` and `visible` answer `Call<Option<_>>`; the text step's taker answers `Refused(StepRefusal::NoText)`, as an MSAA object's already is (`execute/text.rs` 30); the adopt test (`execute/text.rs` 144) adopts unless the document was read, as today |
| `platform.rs` 367 | a value that is neither element nor array fails | `Failed(Unreadable)` |
| `platform.rs` 377 | a value of another type for elements fails | `Failed(Unreadable)` |
| `platform.rs` 624 | a message not of integers fails | `Defect` (below) |
| `platform.rs` 627 | `w` or `l` past `usize` or `isize` fails | `Defect` (below) |
| `platform.rs` 630 | an answer past `i64` fails | `Defect` (below) |
| `platform.rs` 632 | a failed send is `Failed` | `Failed(AppFailure::of_code(code))` of the send's `HRESULT` (section 3) |
| `platform.rs` 648 | an MSAA object with no window fails | `Failed(Unreadable)` |
| `platform.rs` 755 | `uia`: any other failure | replaced by `failure(element_is_gone, error)` |
| `platform.rs` 774 | `msaa`: any other failure | replaced by `failure(verbatim_ia2::is_gone, error)` |
| `platform.rs` 795 | a value holding an object fails | `Failed(Unreadable)` |
| `platform.rs` 798 | a value of another type fails | `Failed(Unreadable)`; its debug line stays |
| `platform.rs` 813 | a condition on a value UI Automation's conditions do not take | `Defect` (below) |

The sites in `verbatim-reader-windows/src/platform.rs` and `world.rs` are makers, not takers: none logs but for defects; their failures are logged where taken.

### Step failures that are not calls

`grep -rn "Unanswered::Failed\|StepOutcome::Failed" crates/verbatim-reader-rules-rewrite/src --include=*.rs | grep -v _tests` gives the step's own failures, each of which becomes a `Failure`:

| Site | What fails today | Becomes |
|---|---|---|
| `execute.rs` 871 | a node count past `u32` | `Defect` (below) |
| `execute.rs` 921 | a matcher's property missing from the read made for it | `Defect` (below) |
| `execute/look.rs` 23 | the next step is not a `WaitForCaret` | `Defect` (below) |
| `execute/text.rs` 164, 254 | a text read with no unit | `NoUnit` |
| `execute/text.rs` 317 | a raw read of another step's kind | `Defect` (below) |
| `execute/text.rs` 447 | a point of an earlier step that it did not keep | `Defect` if the batch's parse keeps a request from naming such a point, which the build shows with a test first; otherwise the request's fault, answered as malformed |
| `run.rs` 216, `fail_rest` | an act past its request's due, and every step after it | `PastDue` |
| `execute/look.rs` 47 to 48 | a failed look looks again unless it is the last | matches `Failed(_)`, unchanged |

### Folds the grep does not show

A failure taken by `.ok()`, `is_err()`, `unwrap_or` or a catch-all arm, found by `grep -rn "\.ok()\|is_err()\|unwrap_or\|_ => None\|_ => Read" crates/verbatim-reader-rules-rewrite/src crates/verbatim-reader-windows/src --include=*.rs | grep -v _tests`:

| Site | Fold | After, and its log |
|---|---|---|
| `event.rs` 233 to 236 | a failed process read is no process | the same: the event is not heard, logged as `NoProcess` (`events.rs` 273); the read's failure is logged here |
| `event.rs` 284 | a failed or gone states read is no value | `Err(kind)` for a failure; gone stays none, as the sender was read from its own cache; a refusal is a defect (section 3); logged |
| `event.rs` 473 | a window not placed | unchanged: `place` answers only `Gone` (`node.rs` 359 to 366), a read of Windows |
| `event.rs` 523 | a parent's automation id that cannot be read is none | `Err(kind)`, carried; Core takes it as none, as NVDA (comment at 521); logged |
| `event.rs` 546 | a probe gone or refused is none | unchanged (section 4, `Checked.probe`) |
| `event.rs` 549 to 553 | any read but a Boolean is `Read::Failed` | `Err(..)`; a non-Boolean is `Failed(Unreadable)`; logged |
| `execute/text.rs` 144 | a failed document read adopts | unchanged, written as a match on `Ok(Some(_))`; logged |
| `node.rs` 532 | a failed role read is no role | unchanged: NVDA's `_get_IAccessibleRole` gives 0 (1044 to 1058); logged |
| `node.rs` 538, 543 | a failed focus or window read redirects nothing | unchanged (the doc comment at 527 to 529); logged |
| `node.rs` 596 | a failed runtime id is none | unchanged: a node with no runtime id has no identity; logged |
| `node.rs` 749 | a failed role read is not a window | unchanged, as 532; logged |
| `node.rs` 798 | a failed probe is no probe | unchanged; logged |
| `node.rs` 970 | fields that cannot be read compare as equal-if-both-failed | unchanged: NVDA's `_isEqual` compares emptied values (906 to 959); logged |
| `values.rs` 293 to 297 | a failed cached read is `Absent` | `Defect` (below): a read from a cache its request filled is local, `GetCachedPropertyValueEx` with no call into the application, and `ById::cached` fails without a read only for an id its request did not hold (`verbatim-uia/src/shape/by_id.rs` 185 to 197), which is the reader asking what it did not request. The API-matrix test of section 8 shows the cached read of a requested property succeeds on an element whose window has gone. The platform's `cached` answers only from the cache, on both platforms: the runtime id, which UI Automation answers live (`GetRuntimeId`), is its own call, `Platform::runtime_id`, decoded at the boundary like any call |
| `values.rs` the runtime id conversion | the runtime id read through `cached`, which both platforms answered with a live `GetRuntimeId`, a failure `Absent` | `Platform::runtime_id`: a failure or a gone element is no identity, logged at debug where the read takes it; a refusal stops the run |
| `values.rs` 599 to 605 | a failed window read is no window | unchanged, as above; logged |
| `verbatim-reader-windows/src/platform.rs` 570 to 574 | a process read that failed is `Unopenable` | unchanged (Claude, 2026-12-07); already logged at warn |
| `verbatim-reader-windows/src/platform.rs` 660 to 680 | identity, address and sameness of MSAA objects give `Option` and `bool` | the identity read's failure is decoded and logged at the boundary (section 3), then taken as none, as NVDA's identity read (798 to 801); `canonical`'s folds unchanged |

### Core's step-failure folds

`StepFailed::NotThere` stands for more than a gone object (`peer/failure.rs` 26 to 29). Its makers, found by `grep -rn "StepFailed::NotThere" crates/verbatim-model/src crates/verbatim-core-rewrite/src`:

| Site | Fold | After |
|---|---|---|
| `peer/plan.rs` 391 | a step's `NotThere(missing)` is `NotThere`, the `Missing` dropped | kept: no Core rule tells a missing id from a missing object (`grep -rn "Missing::" crates/verbatim-core-rewrite/src` finds none outside tests) |
| `peer/plan.rs` 236 to 245 | an answer read through another plan's handle, or read twice, is `NotThere`, after `misread` logs it | `Failed(Failure::Defect)`: Core's own bug, already logged by `misread` |
| `peer/plan.rs` 395 | a step with no condition answered `Skipped` is `NotThere` | `Err(Malformed::Kind)`, the reply parsed as malformed and logged as a defect (`peer/failure.rs` 18 to 20): a reader answers `Skipped` only for a step with a condition (`run.rs` 152 to 160), whose `skipped()` gives its answer (`peer/step.rs` 100) |

### Defects

Every failure made for Verbatim's own logic bug, in one list. Each is logged on the defect target where it is found and answered `Defect` (`CallError::Defect`, `NoAnswer::Defect` or `Failure::Defect`):

- the text counts past `i32`: `platform.rs` 49 (every caller passes a count bounded by `MAX_CHUNK_BYTES` or `MAX_RANGE_BYTES`, `text.rs` 248, 255, 314, 347) and `text.rs` 345 (`passed` is a prefix of a held chunk, `execute/text.rs` 459);
- the world's deed and read the recording lacks, `world.rs` 140 and 147 (the world server already logged the miss, which fails the replay);
- the window message's `platform.rs` 624 (a message not of integers, already logged), 627 and 630 (conversions that cannot fail on a 64-bit target), and the condition at 813 (already logged);
- the cached read, `values.rs` 293 to 297, through a new `Unread::Defect`, which the step answers `Failed(Defect)`;
- the step's own: `execute.rs` 871 (bounded by `MAX_NODES`), `execute.rs` 921 (the read asks every property the matcher names, 846 to 848), `execute/look.rs` 23, `execute/text.rs` 317, and `execute/text.rs` 447 if the build's test shows the parse forbids it;
- a refusal on a callback thread (section 3), and a live worker completing `Abandoned`;
- Core's misread plan answer, `peer/plan.rs` 236 to 245.

## 6. The property read sent to Core, and Core's readers of it

- The reader: `values::answers` (`values.rs` 220 to 238) writes `Err(kind)` for `CallError::Failed(kind)`; `Gone` still fails the whole read (`Unread::Gone`), a refusal ends the job (section 3), and a defect fails it as `Unread::Defect`. The fold at 230 goes.
- The model: `peer::PropertyRead { id: PropertyId, value: Result<Option<PropertyValue>, AppFailure> }`; `PropertyReads(Vec<PropertyRead>)`; the set's `take` (`peer/set.rs` 128) keeps an `Err` as it is; `NodeRead::probe` (`peer/batch.rs` 1507 to 1520) writes no verdict from an `Err`, explicitly.
- Core's one way of taking it: `or_empty(self) -> Option<T>` on `Result<Option<T>, AppFailure>`, an extension trait in `crates/verbatim-core-rewrite/src/machinery/failure.rs`. Its doc comment cites section 2's NVDA lines and says the reshape: NVDA empties a failed read inside each getter, in the process that called; Verbatim carries the failure across the pipe, and Core's rule empties it where it uses the value. Every use calls it by name, so `grep -rn "or_empty" crates/verbatim-core-rewrite` lists every place a failure is read as empty.
- Core keeps the read as it came: the focus line's `FocusRead` holds `Result` fields, so a later rule could tell a failure from none. A carried value in `what.rs` `Carries::update` replaces the read's whatever it held.
- The recording: a run's recording keeps the raw call below the parse, so a failure's code is kept as `Raw::Hresult` in its call's `answer` line (`crates/verbatim-recording/src/raw.rs` 36), and `failure`'s gate reading as its own `gate` call, once the recording's writers land (`docs/design/recording.md`, section 3.1); this build adds no test of it. The messages Core receives carry the decoded kind.

Core's readers of a property value, found by `grep -rnE "\.(name|role|value|states|description|window_class|text_pattern|child_count|keyboard_shortcut|position_in_set|set_size|level|class_name|cell|table_counts|rect|provider)\(\)" crates/verbatim-core-rewrite/src` filtered to the property sets (`FocusRead`, `ControlRead`, `ChildCount`, `DumpRead`, `DumpReadAt`, `ProviderRead`, `StatesRead`), and `grep -rn "\.answer(\|answer\.value\|PropertyAnswer" crates/verbatim-core-rewrite/src crates/verbatim-model/src/peer`:

| Site | Reads | Treats a failure as |
|---|---|---|
| `features/announcement.rs` 57 to 61 | the focus's name, role, value, states, description | `or_empty`: no name, no role, no value, no states, no description |
| `features.rs` 61 to 65 | `ControlRead::split` into `FocusRead` | the `Result` copied as it is |
| `features.rs` 68 to 70 | role, window class, text pattern for the behaviours | `or_empty` |
| `features/tree_view.rs` 51 | the child count | `or_empty`: no count said. NVDA's tree view count does not catch a failed send (`NVDAObjects/IAccessible/sysTreeView32.py` 171 to 186), so its handler ends after the default speech (`eventHandler.py` 357 to 358) and says no count either |
| `machinery/dump.rs` 163 to 176, 192 | every dumped property | `or_empty`: the dump shows none, as today |
| `machinery/focus.rs` 318 to 321 | the shown focus's role, name, value, states | `or_empty` |
| `machinery/focus.rs` 451 to 452 | role of the menu item and menu | `or_empty` |
| `machinery/focus.rs` 1966 | the provider probe | an `Err` is malformed, as `None` is: the reader answers the probe for every window or fails the read as gone (`values.rs` 666), so an `Err` is the reader's defect |
| `machinery/focus.rs` 1993, 2048 | states for `shouldAllowIAccessibleFocusEvent` | `or_empty`: not focused, as NVDA's states read 0 (1081 to 1087) |
| `machinery/what.rs` 1019 to 1023 | the carried value or the read's | the `Result` kept (above) |
| `machinery/what.rs` 1048 to 1057, `value` | a tell's cached value | `Err` is `Change::To(None)`, as `None` today |
| `machinery/what.rs` 834 to 839, `cached` | the same, for the behaviours | through `value` |
| `machinery/what.rs` 763 to 769 | a property change's payload put among the told values | the `Result` copied |
| `machinery/focus.rs` 1476 | a fixture's empty read | `Ok(None)` |
| `verbatim-model/src/peer/identity.rs` 67 to 88 | runtime id and MSAA address | `Err` is no identity, as `None` today: a node whose runtime id failed is told from no other. Its comment cites no NVDA source (the model's tier); the reason is `or_empty`'s |
| `verbatim-reader-rules-rewrite/src/execute.rs` 919 to 923 | a matcher's value, in the reader | `Err` is `None` for the matcher, explicitly |
| `verbatim-reader-rules-rewrite/src/event.rs` 494 to 499, `focus_reads` | the tell's cached role, class and name | `Err` is none |
| `verbatim-core-rewrite/src/lib.rs` 359, 366, 396 | the guide's examples | read through `or_empty` |

A tell's other failures in Core: the window at `machinery/event.rs` 159 to 162, `focus.rs` 1208, 1243 to 1244, `thing.rs` 132 to 143 and `what.rs` 816 to 818 (an `Err` takes the arm `Failed` takes today); the check reads at `focus.rs` 1255 and 1267 (`Some(Ok(false))` and `Some(Ok(true))`, so an `Err` is neither, as `Failed` is today); `WalkEnd::ParentFailed` at `focus.rs` 2088 to 2090.

## 7. Speech, by sequence

| Sequence | Today | After |
|---|---|---|
| A UI Automation focus whose element's cached read fails | name absent (`values.rs` 296) | cannot happen for a requested property (section 5, the cached read); a defect fails the read, and the job gives up as for any failed read |
| A UI Automation focus whose element closes as its runtime id is read | no identity, spoken | unchanged: no identity, spoken; the failure is logged once at debug |
| An MSAA focus whose `accName` call fails, as Notepad's menu item whose server is busy | read as no name, the rest said | `Err(Code(RPC_E_CALL_REJECTED))` or another code; `or_empty`, the same speech; one debug line in the outpost's log naming the code |
| A UI Automation state change whose states read from the cache fails | payload none, states said as none | `Err(kind)`, `To(None)`: the same |
| A tell whose walk to its window fails | `TellWindow::Failed`: no behaviours chosen, not native | `Err(..)`, the same arms |
| A focus whose keyboard-focus check fails | not dropped | `Err(..)`, not dropped |
| A text step on a UI Automation element with no text pattern | `Failed`, the job gives up silently | `Refused(NoText)`, the job gives up silently (`tests/gives_up.rs` 144 already pins a `NoText` refusal giving up) |
| An MSAA property call on a live worker that answers `E_ABORT` | read as Verbatim's refusal: the whole read fails, so the step fails and the job gives up, saying nothing | the property is empty, the rest said, as NVDA says any object whose getter's call failed (section 2). A difference from today toward NVDA; matching NVDA needs no decision |
| A call on an abandoned worker | the step fails; the answer is dropped by the crew | the run stops; the answer is dropped by the crew: nothing said, as today |
| A failed parent read in an ancestor walk | `ContinueFrom` or `DepthLimit`, met nothing | `ParentFailed`, met nothing |
| Any step failure | `GaveUp(.., Step(Failed))` logged | the same line, naming the kind and code |

## 8. Tests

Chosen per `docs/design/rewrite/design.md`, "Three kinds of test", and `books/dev/src/reference/testing.md`. Each is seen failing once against a case broken on purpose.

Unit tests, no recording needed:

- `AppFailure::of_code`: one table test over every code of `NAMED`, a negative code not named, zero and a positive code. Broken on purpose: map `UIA_E_TIMEOUT` to `Code`.
- `FailureCode`'s parse refuses zero and a positive code; its `Debug` names a named code and writes the hexadecimal code of another.
- `verbatim-reader-windows/src/platform/tests.rs`: each number in `NAMED` equals the `windows` crate's constant of that name, so a typed number cannot drift; `failure` reads `E_ABORT` as `Refused` only with the gate dead, driving the gate as `calls.rs` 208 to 216 does, and as `Failed(Code(E_ABORT))` with it live.
- `verbatim-win32/src/calls.rs`: `abandoned()` on a refusing gate writes no line, with the counting subscriber; `check()` on it writes one.
- `verbatim-uia/src/probe.rs`: `raw_probe_verdict` keeps `ERROR_ACCESS_DENIED` as `Failed(5)` (the existing test at 250 changes its expectation).
- `values.rs`, through the scripted platform (`scripted.rs`): an MSAA field call that fails answers that property `Err(kind)` and the others as read; a gone call still fails the whole read; a refused call ends the run as `Abandoned`. Each asserts one debug line per failure with the counting subscriber.
- `event.rs`: a walk that fails gives `window: Err(..)`; a keyboard-focus read answering a non-Boolean gives `Err(Failed(Unreadable))`; a refusal there gives `Err(Defect)` and one defect line.
- `crew.rs`: an abandoned worker completing `Abandoned` is dropped with its one log line; a live worker completing `Abandoned` is a defect, its step failed with `Defect`.
- `peer/plan.rs`: a misread handle gives `Failed(Defect)`; a `Skipped` answer to a step with no condition gives `Malformed::Kind`.

Readers' message tests (`crates/verbatim-outpost-logic-rewrite/tests/protocol.rs`, `crates/verbatim-listener-logic-rewrite/tests/protocol.rs`): a step whose call fails answers `Failed(Call(kind))` on the pipe; a tell carries its window's `Err`. Each fault comes from the scripted platform's answer, the boundary input of those crates.

Core rig tests (`crates/verbatim-core-rewrite/src/tests/`):

- A focus whose read answers `Err(kind)` for its name speaks exactly what the same focus with `Ok(None)` speaks (`tests/focus.rs`, beside `a_focus_whose_read_fails_leaves_the_record_as_it_was`).
- A state change whose payload is `Err(kind)` speaks as one with `Ok(None)`.
- A UI Automation focus told with `keyboard_focus: Some(Err(..))` is queued and spoken, not dropped.
- A step answering `Failed(Call(TimedOut))` logs `GaveUp` with that kind (`tests/gives_up.rs`).
- A probe read answering `Err` is malformed.

The API matrix (`crates/verbatim-api-matrix`): a real UI Automation read of an element whose window has been destroyed decodes to `Gone`; an MSAA call on a disconnected server decodes to `Gone`; and a cached read of a requested property on an element whose window has been destroyed succeeds, which the cached read's `Defect` rests on.

The rewrite's own types: after the build,

```
rg -lUP "PropertyAnswer|(?<!Subscription::)\bPropertyValues\b|(crate|verbatim_model)::tell::\{[^}]*\b(Payload|Read)\b|(crate|verbatim_model)::tell::(Payload|Read)\b|property::\{[^}]*\b(SetMismatch|answers_in_order)\b|property::(SetMismatch|answers_in_order)\b" crates/verbatim-core-rewrite crates/verbatim-reader-rules-rewrite crates/verbatim-outpost-logic-rewrite crates/verbatim-listener-logic-rewrite crates/verbatim-reader-windows crates/verbatim-model/src/peer
```

finds no file. Today it finds 29, which shows it fails; `Subscription::PropertyValues` (`verbatim-reader-windows/src/events.rs` 368) is a variant of `verbatim-uia`'s and is excluded.

Replays: the replays the reader rules run are run once to show no speech changes.

## 9. The REVIEW.md tables

### Facts added or changed

| Fact | Owner (one writer) | Readers |
|---|---|---|
| Why a call failed: its kind and code | the reader's thread that made the call, through `failure` or the world's decode, once | the reader's taker; Core through the message; the logs |
| A property read's failure | the reader's `values::answers` | Core's rules, through `or_empty`; the reader's matcher |
| A tell's window's failure, a check read's failure, a walk's failure | the reader thread that made the check or walk | Core's tell judgement, as `Failed` is read today |
| A call was refused | the worker's gate, read by `calls::abandoned()` on the worker's thread | that worker's run only; it never leaves the reader |

No fact is held twice: each failure is a value in one message, made once by its reader and read by Core from that message. `grep -rn "AppFailure" crates` after the build lists the type in the model, the decode, the takers and Core's readers only.

### Decisions made outside Core's running job

| Decision | Where | Facts it depends on | Seen, in order |
|---|---|---|---|
| Which kind a failure is | the reader thread that made the call | the call's code; the thread's gate | both on that thread, at the call |
| What a reader taker does with a failure (section 5) | the reader's worker or callback thread | the failure, from the call just made | yes; each decision is unchanged by this build |
| A refused run stops | the worker | its gate | on that thread; the crew drops the answer anyway |

### Mechanisms added for speed

None.

### States

| Type | Invalid value it can hold | Why the type cannot remove it |
|---|---|---|
| `FailureCode` | none: zero and positive codes fail its parse | — |
| `AppFailure::Code(UIA_E_TIMEOUT)` | possible in the type | only `of_code` makes an `AppFailure` from a code, and it names `TimedOut`; a further parse was ruled out (section 13) |
| `NoAnswer` on the wire | none: it has no refusal | — |
| `Failure` on the wire | none: it has no refusal | — |
| `Failure::Call(Unreadable)` made for a reader's own bug | possible: a maker can choose the wrong kind | a kind is a judgement of what the answer was; section 5's defect list names each bug path |
| `PropertyRead.value: Err(..)` for a property the read's interface does not read | possible on the wire | the set's parse checks ids and kinds, not why a read failed; a reader sending it is a defect no rule acts on |
| `CallError::Refused` on a callback thread | possible in the type | the thread has no gate; `sendable` turns it into a logged `Defect` |
| `worker::Outcome::Abandoned` from a live worker | possible in the type | the gate is dead only after `Effect::Abandon`; the crew logs it as a defect |

### Order

| Rule | Kept by |
|---|---|
| A code is decoded before any taker sees it | `CallError::Failed` takes an `AppFailure`, and the readers' `Platform` returns only `CallError` |
| A failure is logged exactly once in the reader | each taker logs; makers log only defects; a failure passed on by `?` is logged by its last taker only. Tested with the counting subscriber (section 8) |
| `Refused` is read only after the gate has refused | `calls::abandoned()` read on the same thread right after the call; the gate never comes back once dead. An application's `E_ABORT` on a worker abandoned during the call reads as refused, and the answer is dropped either way |

### Threads

| Resource | Threads that use it | Block on it | Drop it |
|---|---|---|---|
| The call's error, `windows::core::Error` | the thread that made the call | — | the same thread, at `failure` |
| The log line | workers, callback and registration threads (never a root) | today each writes its own line (`logging-latency.md` 3.4), at debug only | — |

No COM object, handle or lock is added.

### Lifetimes

No resource is added. A failure is a `Copy` value that lives in its message.

### Failures

| Failure from Windows or an application | Becomes |
|---|---|
| A UI Automation call's error | `failure(element_is_gone, error)` |
| An MSAA call's error | `failure(verbatim_ia2::is_gone, error)` |
| A window message's send failure | `Gone` when the window is gone (`IsWindow`), else `Failed(of_code(code))` from the last error |
| The provider probe's failure | logged with its code; `ProviderAnswer::Failed` |
| The MSAA identity read's failure | logged with its code; no identity |
| The gate's `E_ABORT` on an abandoned worker | `Refused`: the run stops, the answer is dropped |
| `E_ABORT` from an application on a live worker | `Failed(Code(E_ABORT))` |
| An error with a success or zero code | `Failed(Unreadable)` |
| A text pattern absent | `Ok(None)`, a miss; the step's `Refused(NoText)` |
| A value of a type the readers do not read, a non-element for elements, an MSAA object with no window | `Failed(Unreadable)` |

### Test tools

| Tool | Can produce what reality cannot | Cannot produce what reality can |
|---|---|---|
| The world platform | `Defect` for a read the recording lacks, which the replay already fails on | a refusal (no gate in a replay): a recorded `E_ABORT` decodes to `Code`, as a live worker's would |
| The scripted platform | any `CallError` for any call, a failure on a requested cached read included, which the API-matrix test shows cannot happen | — |
| The world platform | every recorded call | "no text pattern": a recording has no fact for a missing pattern, so the world answers every text pattern read `Some`; the scripted platform's tests cover the miss |
| The API matrix's direct calls (`verbatim-api-matrix/src/common.rs`, `on_platform`) | nothing: each is a real call on mockapp's real window | an application's own way of going: mockapp disconnects a node or destroys its child window, and real applications' are the end-to-end scenarios' |
| Core's rig | a property `Err` for a property the reader never fails (the probe), which Core answers as malformed | — |

## 10. Checks against the rules

- **The AsOf item.** This build keeps no new fact: every failure lives in its message and is read within the job that receives it. The focus line's kept `FocusRead` changes only its fields' type, so AsOf's wrapping of the committed line (`skeleton.md` 76) applies to it unchanged.
- **A forced reshape is described in its doc comment.** `or_empty`'s doc comment, in `verbatim-core-rewrite`, cites the NVDA getters of section 2 and says the reshape: NVDA empties a failed read where it calls; Verbatim carries it to Core, which empties it where it is used. The model's comments cite no NVDA source.
- **No fallback that could only be a logic bug.** Each failure made for Verbatim's own bug is `Defect`, logged on the defect target (section 5, "Defects"); the walkers' read-back goes by construction; the cached read's fold to `Absent` goes. `or_empty` is no silent default: it is named, cited and used where NVDA's own rule is to empty, and every failure it empties was logged by its taker.
- **Parse rather than validate.** The code is decoded once into `CallError`; `FailureCode` holds only a failure code, by its parse on the wire; a refusal cannot be written into a message; a miss (no text pattern) is an `Option`, not a failure.

## 11. Replaced code, and what relies on it

### The rewrite's own types

The rewrite's messages get their own `PropertyRead`, `PropertyReads`, `Payload`, `answers_in_order` and `SetMismatch` in `verbatim_model::peer`, and the check's result `Result<bool, NoAnswer>` in place of `tell::Read`. The shared types stay for the old code until it is deleted: `verbatim-core`, `verbatim-outpost`, `verbatim-listener`, `verbatim-outpost-logic`, `verbatim-listener-logic`, `verbatim-app`, `verbatim-event-record`, `mockapp`, and the old-only modules `verbatim-uia-rops/src/batch/*`, `verbatim-ia2/src/batch.rs` and `verbatim-ia2/src/acquire.rs` 1812 to 1830. Of the 104 files that name the shared types, 29 are the rewrite's (the check in section 8).

### What relies on the replaced code

| Replaced | Relied on by | Mapped to |
|---|---|---|
| `CallError::Failed` with no reason | every match on it (section 5) | `Failed(AppFailure)`, each site in section 5 |
| `CallError` as a message's error | `TellWindow`, `Read<bool>` and the walk's end through their makers | `NoAnswer`, through `sendable` |
| `uia`, `msaa`, `failed` (`platform.rs` 749 to 776) | every call of the Windows platform; `events.rs` 405 and 440 | `failure(gone, error)` |
| `calls::check()` as the only way to ask the gate | the gate's count, `calls.rs` 151 | unchanged; `abandoned()` added beside it, `Charge::refused` added |
| `verbatim_ia2::Unanswered::Failed` | `platform.rs` 632; `verbatim-ia2` tests (`edit.rs` 782) | `Failed(HRESULT)`; the tests match the new field |
| `RawProbe::AccessDenied` | `probe.rs` 124 and its test at 250 | `Failed(code)` |
| `identity_string -> Option<Vec<u8>>` | `platform.rs` 660 to 680; `acquire.rs` 1126, 1763 | a `Result`; the old callers `.ok().flatten()` |
| `PropertyAnswer`, `PropertyValues` in the rewrite's messages | `peer` (set, step, plan, identity, fixtures, tests), the reader rules, Core | `PropertyRead`, `PropertyReads` |
| `tell::Payload`, `tell::Read` in the rewrite's tell | `peer/tell.rs`, `event.rs`, Core's `what.rs`, `focus.rs`, `peer/fixtures.rs` | `peer::Payload`, `Result<bool, NoAnswer>` |
| `TellWindow` | Core's readers (section 6); `peer/fixtures.rs`; the outpost and listener tests | `Result<Option<Box<WindowFacts>>, NoAnswer>` |
| `StepOutcome::Failed`, `StepFailed::Failed` | `plan.rs` 392; `run.rs` 216, 266, 296; `look.rs` 23, 47 to 48, 136 to 137; `bench.rs` 566; `tests/gives_up.rs` | `Failed(Failure)`; `look`'s "a failed look looks again" matches `Failed(_)` |
| `StepFailed::NotThere` for a misread or a skipped step with no condition | `plan.rs` 236 to 245, 395 | `Failed(Defect)`, `Malformed::Kind` |
| `WalkEnd::ContinueFrom`, `DepthLimit` | `node.rs` 306, 1287 to 1292; Core `focus.rs` 2088 to 2090; `verbatim-api-matrix/src/uia/step_ancestors.rs` 53 | `ParentFailed` |
| `text_pattern`'s `Ok(None) => Err(Failed)` | `document`, `selection`, `visible` and their takers in `text.rs` and `execute/text.rs` | `Call<Option<_>>`, `Refused(NoText)` |
| The cached read's `unwrap_or(Value::Absent)` | `values.rs` `Uia::text` and the reads through it | `Defect`, after the API-matrix test; the runtime id leaves `cached` for `Platform::runtime_id`, a failure no identity |

Each relied-on behaviour has a test today that passes on the old code (the listed tests), or is added in section 8 before the change.

## 12. Size

| Part | Lines, about |
|---|---|
| `verbatim-model`: `AppFailure`, `FailureCode` and `NAMED`, `NoAnswer`, `Failure`, `PropertyRead`, the rewrite's `Payload`, `answers_in_order` and `SetMismatch`, the set macro, the plan's two folds | 260 |
| `verbatim-reader-rules-rewrite`: `CallError` and `sendable`, the 33 sites and the folds with their logs, `Abandoned` through the run and the crew, the text-pattern miss, the cached read, the world | 210 |
| `verbatim-reader-windows`, `verbatim-ia2`, `verbatim-uia`, `verbatim-win32`: `failure`, the gate's quiet query, the message's code, the probe, the identity read | 70 |
| `verbatim-core-rewrite`: `or_empty` and section 6's readers | 70 |
| Tests | 400 |

About 610 production lines and 400 test lines, against about 90 lines of NVDA for the behaviour (the `COMError` handlers of section 2 and `logHandler.py` 333 to 380).

## 13. Decisions

| Decision | By | Reason |
|---|---|---|
| Three kinds cross: timed out, unreadable, and a code; rejected, denied, not implemented and invalid argument are told apart only in the logs, by the code's name, until a rule needs one | Claude, 2026-12-10 (the coordinator's ruling on review) | no rule in the skeleton tells them apart; the web phase's `ia2Web.py` and `gecko_ia2.py` ports add their kinds |
| The kind type is `AppFailure`, not `CallFailure` | Claude, 2026-12-10 (ruling) | `verbatim_uia::CallFailure` already has the name |
| One table of named codes, for the logs, is the only list of codes; gone is decided per API at the one boundary decode, by the libraries' existing predicates | Claude, 2026-12-10 (ruling) | one place per fact; unifying the gone lists would change what Core sees |
| A success or zero code inside an error is `Unreadable` | Claude, 2026-12-10 | there is no code to log, and `Code(0)` would be a value standing for a miss |
| Verbatim's refusal stays off the wire: a refused run stops inside the reader, and a refusal on a callback thread is a defect | Claude, 2026-12-10 (ruling) | a refusal is no fact about the application, and its answer is already dropped |
| `Recorded::Failed(code)` decodes wherever the world meets it; recorded elements where a value is read are `Unreadable` | Claude, 2026-12-10 (ruling) | the world answers as the Windows platform does |
| The probe's and the identity read's codes reach the one boundary, which logs them | Claude, 2026-12-10 (ruling) | no second decode, and no failure unlogged |
| `or_empty` lives in `verbatim-core-rewrite`; the model's comments cite no NVDA source | Claude, 2026-12-10 (ruling) | the model's tier is platform-neutral |
| The rewrite's messages get their own `PropertyRead`, `PropertyReads`, `Payload`, `answers_in_order` and `SetMismatch`; the old code keeps the shared types until it is deleted, held by the check in section 8 | Claude, 2026-12-10 (ruling) | changing the shared types edits code being deleted; the two protocols already coexist, so no fact gains a second representation within either |
| The gate is asked by a query that logs nothing | Claude, 2026-12-10 (ruling) | the refusing gate logs in `is_dead` |
| "Logged once" is tested with a counting subscriber | Claude, 2026-12-10 (ruling) | review alone cannot hold it |
| A failed cached read is a defect, shown by an API-matrix test | Claude, 2026-12-10 (ruling) | a read from a filled cache makes no call |
| The platform's `cached` answers only from the cache: the runtime id, answered live, is its own call, whose failure is no identity | Claude, 2026-12-10 (amendment, after the build's review) | both platforms answered the runtime id through `cached` with a live `GetRuntimeId`, so the ruling above made a focus whose element closed mid-read a defect, given up unspoken, where it had been spoken |
| `StepFailed::NotThere`'s misread fold is a defect, its unconditioned-skip fold malformed, its `Missing` fold kept | Claude, 2026-12-10 | each stood for a bug or a fact no rule tells apart |
| The window message's failure carries its `HRESULT`, read before `IsWindow` | Claude, 2026-12-10 (ruling) | `IsWindow` may overwrite the last error |
| Failures are logged at debug by their taker, defects on the defect target where found | Claude, 2026-12-10 | the item's "every place that takes a failure logs it"; debug is the old code's level and keeps an event to no line at info |
| `E_ABORT` is a refusal only with the gate dead | Claude, 2026-12-10 | an application's `E_ABORT` was misread as Verbatim's own refusal |
| A text subject with no pattern is refused `NoText`, not failed. Extra scope beyond the item, about 30 lines | Claude, 2026-12-10 | no kind is true of it: no call failed, the element has no pattern; an MSAA object without text already answers `NoText`, and both give up silently |
| `verbatim-reader-rules-rewrite` depends on `tracing` | Claude, 2026-12-10 | its takers run on workers and callbacks, where the readers already log; allowed on the reducer path (`xtask/src/tiers.rs` 221) |

## Open for Dickson

None. No conversion needs a new kind of request or reply; each is a field's or a variant's type inside an existing message.

## Limits

- A failure's kind says what the application's call answered, not why the application failed.
- A replay cannot tell a recorded refusal from an application's `E_ABORT`: the gate is not recorded, and a refused worker's answer is dropped, so a recorded `E_ABORT` decodes to `Code`.
- `Gone` keeps no code; the recording keeps it raw.
