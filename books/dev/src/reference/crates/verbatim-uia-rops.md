# verbatim-uia-rops

UIA remote operations: small programs that run inside a UIA provider's
process, so work that would take one cross-process round trip per step
takes one in all. Why Verbatim uses them is in `books/dev/src/explanation/architecture.md`,
section 4, "UIA"; how their caches are filled is in
`books/dev/src/explanation/design/uia-shapes.md`, section 7. The crate calls Windows' own API,
the WinRT class
`Windows.UI.UIAutomation.Core.CoreAutomationRemoteOperation`, as NVDA
does, not Microsoft's `microsoft-ui-uiautomation` library. It is
Windows-specific and GPL, so it ports NVDA's framework
(`source/UIAHandler/_remoteOps/`) freely, with attribution in each
ported file; where it follows Microsoft's MIT-licensed
`RemoteOperationInstructions.h`, that file carries Microsoft's notice.

The crate has two layers: the instruction set and a typed builder
(`opcode`, `instruction` and `builder`), and execution (`operation` and
`error`). What runs on them, the programs and which steps run as one, is
the rewrite's Windows `Platform`'s ([verbatim-live](verbatim-live.md),
its `program` module) and the readers' logic's.

## Layer 1: instructions and the builder

- `Opcode` is the table NVDA uses and six more, 110 opcodes
  (`Opcode::ALL`): every general instruction from `0x00` to `0x54`,
  cache requests included, and the 19 text range methods, whose opcode is
  `(patternId << 16) | (relatedObject << 8) | vtableIndex`
  (`pattern_related_object_method`); and, from Microsoft's
  `RemoteOperationInstructions.h`, which NVDA does not use, the text
  pattern getters (`GetTextPattern` and `GetTextPattern2`, whose opcode is
  the pattern's id) and four of their methods (`TextPatternGetSelection`,
  `TextPatternGetVisibleRanges`, `TextPatternGetDocumentRange`, and `TextPattern2GetCaretRange`, whose
  opcode is `(patternId << 10) | vtableIndex`, `pattern_method`). The
  builder keeps `GetTextPattern2` and `TextPattern2GetCaretRange`, but no
  program emits them: the caret is the selection's start, as NVDA's is.
  Builder methods that no program emits yet stay, since browser and Word
  support will need them.
  `Comparison`, `NavigationDirection`, `PointProperty`, and `RectProperty`
  are the enumerations instructions carry; `Status` is a run's outcome.
- `Instruction` is one instruction with its parameters, and
  `Instruction::encode` writes its bytes. `OperandId` is a register's id,
  by which an instruction names it and a result is read back; `TypeTest`
  is the instruction that tests whether a register holds a value of one
  type. Every instruction has a unit test of its exact bytes, and a
  second test checks that those tests cover every opcode.
- `Builder` writes a program. Each register is a `Reg<K>`, where `K` is a
  marker from `kind`: `Element`, `TextRange`, `Int`, `Uint`, `Bool`,
  `Double`, `Char`, `Str`, `Point`, `Rect`, `Array`, `StringMap`,
  `CacheRequest`, `Guid`, `TextPattern`, or `Any` for a value whose type
  is known only at run time, which `Reg::assume` names. Arithmetic takes
  only `Numeric` kinds, ordering comparisons only `Ordered` ones, and
  indexes only `Index` ones, so a program that compares an element with
  an integer does not compile.
- Constants (`Builder::int`, `uint`, `bool`, `string`) are gathered in a
  section ahead of the program and shared by every use of the same value,
  as NVDA's const section is; `new_int` and its siblings make variables.
- Control flow takes closures, which run once at build time to emit their
  bodies, and computes its own jump offsets: `if_`, `if_else`, `while_`
  (with `break_loop` and `continue_loop`), `try_catch`, and `halt`. The
  layouts are NVDA's: a loop's continue target is the condition just
  after its block, whose `ForkIfFalse` jumps to the `EndLoopBlock`, and a
  `ContinueLoop` ends the body; a try block's catch target reads the
  operation status and resets it to zero before the catch body runs.
- `Builder::import_element` and `import_text_range` bring in the objects
  a program starts from; `add_to_results` asks for a register's value
  after the run; `finish` ends the program with a `Halt` and returns the
  `Operation`.
- Every emitting method is `#[track_caller]`, so a failing instruction's
  index maps back to the Rust line that emitted it
  (`Operation::location`), as NVDA maps it to the Python line. NVDA's
  local emulator is not ported.

### The encoding

The layout is not documented officially; this one is checked against
Windows 11. A program is the `u32` version 0 followed by its
instructions, with no padding. An instruction is its `i32` opcode and
then its parameters in order, little-endian: an operand is a `u32`
register id, an offset or enumeration an `i32`, a boolean one byte, a
character two bytes, a double eight bytes, and a string a `u32` length
that counts a terminating null, followed by that many UTF-16 code units.
Jump offsets count instructions from the jumping one, and a failure's
location is an instruction index. Two of NVDA's instruction definitions
are wrong and Microsoft's right: `RemoteArrayRemoveAt` and
`RemoteStringMapRemove` write a result (the removed value) before their
target, which NVDA's omit.

## Layer 2: execution

`Operation::execute` creates a `CoreAutomationRemoteOperation`, imports
the program's elements and text ranges (an `IUIAutomationElement` casts
to the WinRT `AutomationElement` by `QueryInterface`), checks with
`IsOpcodeSupported` that the provider supports every opcode the program
uses (known only once something is imported, since it depends on the
provider's process), registers the requested results, and runs
`Execute`, the one cross-process round trip, counted as one UIA call on
the thread's `verbatim_win32::calls` count. The steps before it are
answered in Verbatim's process in under a microsecond each and are not
counted. `Operation::bytecode`, `results`, `len`, `is_empty`, and `instruction`
expose the program for tests.

A program is built per call, with that call's values as constants, or
kept in a `ProgramCache` (at most 16 of each kind, all forgotten when
full) by a key naming everything the program was built from but its
imports, as `verbatim-live`'s programs are, keyed by their steps'
shapes, and a query with the same key runs the kept
program bound to its own imports (`ProgramCache::operation`, with
`Program::bind` checking they are as many and of the same kinds, each an
`Import`). A cache is a public value that the thread running its programs
owns and passes to each run, never shared between threads, because a
remote operation and its imports are per client and thread. A
program whose run on the thread found every opcode supported skips the
support check on later runs; any failed run has the next check again.
`work::programs_built` and `work::support_checks` count both per thread
for tests.

A failed run is an `Error`:

- `Unavailable`: Windows lacks the API.
- `Import`: an import failed. An element served by a client-side proxy
  (UIA's MSAA proxy inside Verbatim's own process) fails with
  `E_UNEXPECTED`, since there is no provider process to run in. A
  window's title bar is such an element inside a window whose provider is
  the application's.
- `Unsupported(opcode)`: the provider lacks an instruction.
- `Execute`: the call itself failed.
- `Failed(Failure)`: the program stopped with a failure status
  (`MalformedBytecode`, `InstructionLimitExceeded`, `UnhandledException`,
  or `ExecutionFailure`), with the extended HRESULT, the failing
  instruction's index, its opcode, the Rust line that emitted it, and the
  results computed before it stopped (`Failure::partial`).
- `MissingResult` and `ResultType`: a requested result is absent, or not
  of its register's type.
- `Uia`: a UIA call failed, in a classic implementation.

`Error::hresult` gives the HRESULT behind any of them: a provider whose
process has gone gives `UIA_E_ELEMENTNOTAVAILABLE`, and one that did not
answer in time `UIA_E_TIMEOUT`.

`Outcome::get` converts a requested register to Rust through the `Read`
trait each kind implements: `Int` to `i32`, `Uint` to `u32`, `Bool` to
`bool`, `Double` to `f64`, `Char` to `u16`, `Str` to `String`, `Element`
to `Option<IUIAutomationElement>` (with the cache the program filled),
`TextRange` to `Option<IUIAutomationTextRange>`, `Array` to `Vec<Value>`,
and `Any` to a `Value`. `Outcome::has` says whether a register was
returned, and `Outcome::get_utf16` gives a `Str` register as a
`StrRead`: `Text` with the provider's UTF-16, never decoded, for text the
caller trims before it decodes it, or `Null`, which a provider may give
for an empty string, so the caller says what a null means; a value of
another type is a `ResultType` error.

`Operation::raw_answer` reads a run's answer raw for a recording: its
status, its extended error, and each operand asked back that it produced,
read a second time from the same result by the getter of its own
`PropertyType` alone, a vector item by item, and an element or a range
handed to the caller (`Received`) to be named by its recording id; the
typed reads above are unchanged.

## The instruction limit and counting

UIA lets one run execute 10,000 instructions and stops it past that with
`Status::InstructionLimitExceeded`. `counting` measures programs against
it: `counting::start()` turns it on for the thread, and
`counting::stop()` returns how many of each program's own instructions
its run executed. The counting form puts an `Add` of one to a register of
its own before each instruction and doubles each jump's offset less one
so the jump lands on the `Add` before its target; it executes twice as
many instructions and two more, so it counts only programs under half the
limit. It is never on in Verbatim itself.

Programs are not resumable: their work is bounded by their queries, and
each program's worst case stays under half the limit
(`books/dev/src/reference/performance.md`, "The instruction limit").

## A stalled or exited provider

`Execute` blocks while the provider is stalled, as a classic call does.
UIA's connection timeout does not bound it; its transaction timeout
(`IUIAutomation2`'s `TransactionTimeout`, process-wide, ten seconds in
every Verbatim process, `verbatim_uia::UIA_TRANSACTION_TIMEOUT`) does, with
`ExecutionFailure` and extended error `UIA_E_TIMEOUT`, as a classic call
fails in the same time. A program is one wait where a classic walk
against a provider that stalls partway is one wait per remaining hop. When the provider's process has exited, `Execute` returns
at once with `UIA_E_ELEMENTNOTAVAILABLE`.

## Tests

Unit tests cover each instruction's bytes, that those tests cover every
opcode, the opcodes' formulas, the builder's offsets, constants, and
source locations, a string register's reads, and the counting form's
added instructions and jumps.
