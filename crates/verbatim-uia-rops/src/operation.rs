//! Running a finished program: imports, execution, status, and results.
//!
//! Follows NVDA's `source/UIAHandler/_remoteOps/operation.py` and
//! `nvdaHelper/UIARemote/lowLevel.cpp` (copyright NV Access Limited and
//! contributors, GPL version 2 or later, used here under GPL-3.0-or-later),
//! calling Windows' `CoreAutomationRemoteOperation` directly.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::hash::Hash;
use std::panic::Location;
use std::rc::Rc;

use windows::Foundation::{IPropertyValue, PropertyType};
use windows::UI::UIAutomation::Core::{
    AutomationRemoteOperationOperandId, AutomationRemoteOperationResult,
    CoreAutomationRemoteOperation,
};
use windows::UI::UIAutomation::{AutomationElement, AutomationTextRange};
use windows::Win32::UI::Accessibility::{IUIAutomationElement, IUIAutomationTextRange};
use windows::core::{IInspectable, Interface};
use windows_collections::IVector;

use verbatim_recording::raw::{F64Bits, Operand, Raw};
use verbatim_recording::utf16::Utf16;

use crate::builder::{Emitted, Reg, kind};
use crate::error::{Error, Failure};
use crate::instruction::{Instruction, OperandId};
use crate::opcode::{Opcode, Status};

/// An element or text range a program starts from.
#[derive(Clone)]
pub enum Import {
    /// An element.
    Element(IUIAutomationElement),
    /// A text range.
    TextRange(IUIAutomationTextRange),
}

impl Import {
    /// Whether this is an element, not a text range.
    fn is_element(&self) -> bool {
        matches!(self, Import::Element(_))
    }
}

/// A finished program without its imports: its instructions, its bytes,
/// the opcodes it uses, its requested results, and the kind of each
/// import it takes, so a thread can run it again with other imports
/// ([`Operation::program`], [`Program::bind`]).
pub(crate) struct Program {
    emitted: Vec<Emitted>,
    bytecode: Vec<u8>,
    /// Each import's register, and whether it is an element.
    import_ids: Vec<(OperandId, bool)>,
    results: Vec<OperandId>,
    opcodes: BTreeSet<Opcode>,
    /// The first operand id the program does not use.
    next_id: u32,
    /// Whether a run on this thread found every opcode supported and ran:
    /// the support check is then not made again, as the provider is this
    /// thread's application, until a run of the program fails.
    verified: Cell<bool>,
}

impl Program {
    /// The program with `imports`, given in the order the program first
    /// imported its own, as runnable; `None` when they are not as many, or
    /// not of the same kinds, as the program takes.
    pub(crate) fn bind(self: &Rc<Self>, imports: Vec<Import>) -> Option<Operation> {
        if imports.len() != self.import_ids.len()
            || imports
                .iter()
                .zip(&self.import_ids)
                .any(|(import, &(_, element))| import.is_element() != element)
        {
            return None;
        }
        Some(Operation {
            program: Rc::clone(self),
            imports: self
                .import_ids
                .iter()
                .map(|&(id, _)| id)
                .zip(imports)
                .collect(),
        })
    }
}

/// How many programs of one kind a thread keeps ([`ProgramCache`]).
const KEPT_PROGRAMS: usize = 16;

/// The programs of one kind a thread built, each with the registers its
/// answer is read from, by a key naming everything the program was built
/// from but its imports: a run whose query has the same key runs the same
/// program with its own imports ([`Program::bind`]), so the program is not
/// built, encoded, or checked for support again. A program holds no
/// objects of UI Automation's, so it may outlive the client and the
/// imports it was built with; it is kept by the thread that runs its
/// programs all the same, as a remote operation and its imports are per
/// client and thread, so it is not `Send`. A cache is a plain value its
/// owner, a reader's worker, holds and passes to each run; the request
/// list's executors (`batch`) keep theirs in thread-locals until they are
/// deleted. At most [`KEPT_PROGRAMS`]; when full, all are forgotten.
pub struct ProgramCache<K, R> {
    programs: RefCell<HashMap<K, (Rc<Program>, R)>>,
}

impl<K, R> Default for ProgramCache<K, R> {
    fn default() -> Self {
        Self {
            programs: RefCell::new(HashMap::new()),
        }
    }
}

impl<K: Eq + Hash, R: Clone> ProgramCache<K, R> {
    /// The program kept for `key`, bound to `imports`, with its registers;
    /// else the program `build` builds, kept for `key`.
    #[must_use]
    pub fn operation(
        &self,
        key: K,
        imports: impl FnOnce() -> Vec<Import>,
        build: impl FnOnce(&mut crate::Builder) -> R,
    ) -> (Operation, R) {
        let kept = self.programs.borrow().get(&key).cloned();
        if let Some((program, registers)) = kept
            && let Some(operation) = program.bind(imports())
        {
            return (operation, registers);
        }
        let mut b = crate::Builder::new();
        let registers = build(&mut b);
        let operation = b.finish();
        let mut programs = self.programs.borrow_mut();
        if programs.len() >= KEPT_PROGRAMS {
            programs.clear();
        }
        programs.insert(key, (operation.program(), registers.clone()));
        (operation, registers)
    }
}

/// A finished program with its imports and requested results, ready to
/// run. Running it is one cross-process round trip to the provider that
/// serves the imported elements.
pub struct Operation {
    program: Rc<Program>,
    imports: Vec<(OperandId, Import)>,
}

impl Operation {
    pub(crate) fn new(
        emitted: Vec<Emitted>,
        imports: Vec<(OperandId, Import)>,
        results: Vec<OperandId>,
        next_id: u32,
    ) -> Self {
        // The version, then every instruction.
        let mut bytecode = 0u32.to_le_bytes().to_vec();
        let mut opcodes = BTreeSet::new();
        for item in &emitted {
            item.instruction.encode(&mut bytecode);
            opcodes.insert(item.instruction.opcode());
        }
        let import_ids = imports
            .iter()
            .map(|(id, import)| (*id, import.is_element()))
            .collect();
        Self {
            program: Rc::new(Program {
                emitted,
                bytecode,
                import_ids,
                results,
                opcodes,
                next_id,
                verified: Cell::new(false),
            }),
            imports,
        }
    }

    /// The program alone, to run again with other imports.
    pub(crate) fn program(&self) -> Rc<Program> {
        Rc::clone(&self.program)
    }

    /// The same program counting what it executes: before each of its
    /// instructions, an `Add` of one to a counter register of its own, every
    /// jump's offset adjusted so it lands on the `Add` before its target,
    /// and the counter added to the results. Its registers, results, and
    /// effects are the program's; the counter ends as the number of the
    /// program's own instructions the run executed. The counting program
    /// executes twice as many and two more, so it reaches the platform's
    /// instruction limit at half the program's size.
    fn counting(&self) -> (Self, Reg<kind::Int>) {
        let program = &self.program;
        let counter = OperandId(program.next_id);
        // Saturating, as the builder allocates: a program's registers are
        // far fewer than `u32::MAX`.
        let one = OperandId(program.next_id.saturating_add(1));
        let at = Location::caller();
        let mut emitted = vec![
            Emitted {
                instruction: Instruction::NewInt {
                    result: counter,
                    value: 0,
                },
                location: at,
            },
            Emitted {
                instruction: Instruction::NewInt {
                    result: one,
                    value: 1,
                },
                location: at,
            },
        ];
        for item in &program.emitted {
            emitted.push(Emitted {
                instruction: Instruction::Add {
                    target: counter,
                    value: one,
                },
                location: item.location,
            });
            // An offset counts instructions from the jump to its target;
            // each now has an `Add` before it.
            // Saturating: offsets are bounded by the platform's limit on a
            // program.
            let doubled = |offset: i32| offset.saturating_mul(2).saturating_sub(1);
            let mut instruction = item.instruction.clone();
            match &mut instruction {
                Instruction::ForkIfFalse { offset, .. }
                | Instruction::ForkIfTrue { offset, .. }
                | Instruction::Fork { offset }
                | Instruction::NewTryBlock {
                    catch_offset: offset,
                } => *offset = doubled(*offset),
                Instruction::NewLoopBlock {
                    break_offset,
                    continue_offset,
                } => {
                    *break_offset = doubled(*break_offset);
                    *continue_offset = doubled(*continue_offset);
                }
                Instruction::Nop
                | Instruction::Set { .. }
                | Instruction::Halt
                | Instruction::EndLoopBlock
                | Instruction::BreakLoop
                | Instruction::ContinueLoop
                | Instruction::EndTryBlock
                | Instruction::SetOperationStatus { .. }
                | Instruction::GetOperationStatus { .. }
                | Instruction::Add { .. }
                | Instruction::Subtract { .. }
                | Instruction::Multiply { .. }
                | Instruction::Divide { .. }
                | Instruction::BinaryAdd { .. }
                | Instruction::BinarySubtract { .. }
                | Instruction::BinaryMultiply { .. }
                | Instruction::BinaryDivide { .. }
                | Instruction::InPlaceBoolNot { .. }
                | Instruction::InPlaceBoolAnd { .. }
                | Instruction::InPlaceBoolOr { .. }
                | Instruction::BoolNot { .. }
                | Instruction::BoolAnd { .. }
                | Instruction::BoolOr { .. }
                | Instruction::Compare { .. }
                | Instruction::NewInt { .. }
                | Instruction::NewUint { .. }
                | Instruction::NewBool { .. }
                | Instruction::NewDouble { .. }
                | Instruction::NewChar { .. }
                | Instruction::NewString { .. }
                | Instruction::NewPoint { .. }
                | Instruction::NewRect { .. }
                | Instruction::NewArray { .. }
                | Instruction::NewStringMap { .. }
                | Instruction::NewNull { .. }
                | Instruction::GetPointProperty { .. }
                | Instruction::GetRectProperty { .. }
                | Instruction::ArrayAppend { .. }
                | Instruction::ArraySetAt { .. }
                | Instruction::ArrayRemoveAt { .. }
                | Instruction::ArrayGetAt { .. }
                | Instruction::ArraySize { .. }
                | Instruction::StringMapInsert { .. }
                | Instruction::StringMapRemove { .. }
                | Instruction::StringMapHasKey { .. }
                | Instruction::StringMapLookup { .. }
                | Instruction::StringMapSize { .. }
                | Instruction::StringGetAt { .. }
                | Instruction::StringSubstr { .. }
                | Instruction::StringConcat { .. }
                | Instruction::StringSize { .. }
                | Instruction::GetPropertyValue { .. }
                | Instruction::Navigate { .. }
                | Instruction::Is { .. }
                | Instruction::NewGuid { .. }
                | Instruction::LookupId { .. }
                | Instruction::LookupGuid { .. }
                | Instruction::NewCacheRequest { .. }
                | Instruction::CacheRequestAddProperty { .. }
                | Instruction::CacheRequestAddPattern { .. }
                | Instruction::PopulateCache { .. }
                | Instruction::Stringify { .. }
                | Instruction::GetMetadataValue { .. }
                | Instruction::CallExtension { .. }
                | Instruction::IsExtensionSupported { .. }
                | Instruction::TextRangeClone { .. }
                | Instruction::GetTextPattern { .. }
                | Instruction::GetTextPattern2 { .. }
                | Instruction::TextPatternGetSelection { .. }
                | Instruction::TextPatternGetVisibleRanges { .. }
                | Instruction::TextPatternGetDocumentRange { .. }
                | Instruction::TextPattern2GetCaretRange { .. }
                | Instruction::TextRangeCompare { .. }
                | Instruction::TextRangeCompareEndpoints { .. }
                | Instruction::TextRangeExpandToEnclosingUnit { .. }
                | Instruction::TextRangeFindAttribute { .. }
                | Instruction::TextRangeFindText { .. }
                | Instruction::TextRangeGetAttributeValue { .. }
                | Instruction::TextRangeGetBoundingRectangles { .. }
                | Instruction::TextRangeGetEnclosingElement { .. }
                | Instruction::TextRangeGetText { .. }
                | Instruction::TextRangeMove { .. }
                | Instruction::TextRangeMoveEndpointByUnit { .. }
                | Instruction::TextRangeMoveEndpointByRange { .. }
                | Instruction::TextRangeSelect { .. }
                | Instruction::TextRangeAddToSelection { .. }
                | Instruction::TextRangeRemoveFromSelection { .. }
                | Instruction::TextRangeScrollIntoView { .. }
                | Instruction::TextRangeGetChildren { .. }
                | Instruction::TextRangeShowContextMenu { .. } => {}
            }
            emitted.push(Emitted {
                instruction,
                location: item.location,
            });
        }
        let imports = self
            .imports
            .iter()
            .map(|(id, import)| (*id, import.clone()))
            .collect();
        let mut results = program.results.clone();
        results.push(counter);
        (
            Self::new(emitted, imports, results, program.next_id.saturating_add(2)),
            Reg::new(counter),
        )
    }

    #[cfg(test)]
    pub(crate) fn emitted(&self) -> &[Emitted] {
        &self.program.emitted
    }

    /// The program's bytes, as `Execute` receives them.
    #[must_use]
    pub fn bytecode(&self) -> &[u8] {
        &self.program.bytecode
    }

    /// The operands the program asks back, in order.
    #[must_use]
    pub fn results(&self) -> &[OperandId] {
        &self.program.results
    }

    /// What a run answered, raw, for a recording's `answer` line
    /// (`docs/design/recording.md`, section 3.1): the run's status, its
    /// extended error, and each operand asked back that the run produced,
    /// with its id, read raw a second time from the same result, so the
    /// typed reads are unchanged; or the code of the call that failed. An
    /// element or a range is named by `object`, which gives it its
    /// recording id.
    pub fn raw_answer(
        &self,
        run: &Result<Outcome, Error>,
        object: &mut dyn FnMut(OperandId, Received) -> Raw,
    ) -> Raw {
        let code = |error: &windows::core::Error| Raw::Hresult(error.code().0);
        match run {
            Ok(outcome) => Raw::List(vec![
                Raw::Int(0),
                Raw::Hresult(0),
                outcome.raw_operands(self.results(), object),
            ]),
            Err(Error::Failed(failure)) => Raw::List(vec![
                Raw::Int(i64::from(failure.status.value())),
                Raw::Hresult(failure.extended_error.0),
                failure.partial.raw_operands(self.results(), object),
            ]),
            Err(Error::Unsupported(opcode)) => Raw::List(vec![
                Raw::Str(Utf16::from("unsupported")),
                Raw::Int(i64::from(opcode.code())),
            ]),
            Err(Error::MissingResult(operand)) => Raw::List(vec![
                Raw::Str(Utf16::from("missing result")),
                Raw::Uint(u64::from(operand.0)),
            ]),
            Err(
                Error::Unavailable(error)
                | Error::Import(error)
                | Error::Execute(error)
                | Error::Uia(error)
                | Error::ResultType { error, .. },
            ) => code(error),
        }
    }

    /// The number of instructions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.program.emitted.len()
    }

    /// Whether the program has no instructions (never true of a finished
    /// program, which ends with a `Halt`).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.program.emitted.is_empty()
    }

    /// The instruction at `index`, as a failure's location numbers it.
    #[must_use]
    pub fn instruction(&self, index: usize) -> Option<&Instruction> {
        self.program
            .emitted
            .get(index)
            .map(|emitted| &emitted.instruction)
    }

    /// The Rust source location that emitted the instruction at `index`.
    #[must_use]
    pub fn location(&self, index: usize) -> Option<&'static Location<'static>> {
        self.program
            .emitted
            .get(index)
            .map(|emitted| emitted.location)
    }

    /// Runs the program: imports its elements and text ranges, checks that
    /// the provider supports every instruction it uses, executes it, and
    /// returns the requested results. Blocks for one cross-process round
    /// trip, which counts as one UIA call on this thread
    /// (`verbatim_uia::calls`); the support check is answered locally (see
    /// the crate guide).
    ///
    /// # Errors
    ///
    /// [`Error::Unavailable`] when Windows lacks the API,
    /// [`Error::Import`] when an import fails (a client-side proxy),
    /// [`Error::Unsupported`] when the provider lacks an instruction,
    /// [`Error::Execute`] when the call fails, and [`Error::Failed`] when
    /// the program stops with a failure status.
    ///
    /// While [`counting`] is on for this thread, the program runs as its
    /// counting form instead, which has the same results and effects, and
    /// how many of its instructions the run executed is recorded.
    pub fn execute(&self) -> Result<Outcome, Error> {
        if !counting::active() {
            return self.run();
        }
        let (program, counter) = self.counting();
        let result = program.run();
        let executed = match &result {
            Ok(outcome) => outcome.get(counter).ok(),
            Err(Error::Failed(failure)) => failure.partial.get(counter).ok(),
            Err(
                Error::Unavailable(_)
                | Error::Import(_)
                | Error::Unsupported(_)
                | Error::Execute(_)
                | Error::MissingResult(_)
                | Error::ResultType { .. }
                | Error::Uia(_),
            ) => None,
        };
        counting::record(executed.and_then(|count| u32::try_from(count).ok()));
        result
    }

    /// Runs the program as [`execute`](Self::execute) describes. A program
    /// a run on this thread already verified and ran skips the support
    /// check; any failure has the next run check again.
    fn run(&self) -> Result<Outcome, Error> {
        let result = self.run_once();
        self.program.verified.set(result.is_ok());
        result
    }

    /// One run, as [`run`](Self::run) describes.
    fn run_once(&self) -> Result<Outcome, Error> {
        let program = &*self.program;
        let remote = CoreAutomationRemoteOperation::new().map_err(Error::Unavailable)?;
        for (id, import) in &self.imports {
            let operand = operand_id(*id);
            match import {
                Import::Element(element) => {
                    let element: AutomationElement = element.cast().map_err(Error::Import)?;
                    remote.ImportElement(operand, &element)
                }
                Import::TextRange(range) => {
                    let range: AutomationTextRange = range.cast().map_err(Error::Import)?;
                    remote.ImportTextRange(operand, &range)
                }
            }
            .map_err(Error::Import)?;
        }
        // Support is known only once something is imported, since it
        // depends on the provider's process: this thread's application,
        // whose support a run that verified it already found.
        let opcodes = if program.verified.get() {
            None
        } else {
            Some(&program.opcodes)
        };
        for &opcode in opcodes.into_iter().flatten() {
            work::checked();
            // The opcode's bits, as the API takes them.
            let supported = remote
                .IsOpcodeSupported(opcode.code().cast_unsigned())
                .map_err(Error::Execute)?;
            if !supported {
                return Err(Error::Unsupported(opcode));
            }
        }
        for id in &program.results {
            remote
                .AddToResults(operand_id(*id))
                .map_err(Error::Execute)?;
        }
        // One cross-process round trip, counted as one UIA call
        // (`books/dev/src/reference/performance.md`).
        verbatim_win32::calls::count(verbatim_model::CallKind::Uia)
            .map_err(|refused| Error::Execute(refused.into()))?;
        // From its arrival in the application until UIA begins evaluating
        // it there, a remote operation makes every new UIA connection from
        // another process to the application fail without an error, a
        // defect of UIA's (`books/dev/src/reference/uia-bugs.md`): only the application's own
        // outpost sends it one and connects to it, so no other Verbatim
        // process meets it (`books/dev/src/explanation/design/listener-without-connections.md`,
        // section 2).
        let result = remote.Execute(&program.bytecode).map_err(Error::Execute)?;
        let outcome = Outcome { result };
        let status = Status::from_value(outcome.result.Status().map_err(Error::Execute)?.0);
        if status == Status::Success {
            return Ok(outcome);
        }
        let extended_error = outcome.result.ExtendedError().map_err(Error::Execute)?;
        let instruction = outcome
            .result
            .ErrorLocation()
            .ok()
            .and_then(|index| usize::try_from(index).ok());
        let opcode = instruction
            .and_then(|index| self.instruction(index))
            .map(Instruction::opcode);
        let location = instruction.and_then(|index| self.location(index));
        Err(Error::Failed(Box::new(Failure {
            status,
            extended_error,
            instruction,
            opcode,
            location,
            partial: outcome,
        })))
    }
}

/// What this thread has spent on programs besides running them: how many
/// it built and how many opcodes it checked the support of, so a test can
/// see a program kept and run again ([`ProgramCache`]) spend neither.
pub mod work {
    use std::cell::Cell;

    thread_local! {
        static BUILT: Cell<u64> = const { Cell::new(0) };
        static CHECKED: Cell<u64> = const { Cell::new(0) };
    }

    /// How many programs this thread has built ([`crate::Builder::finish`]).
    #[must_use]
    pub fn programs_built() -> u64 {
        BUILT.with(Cell::get)
    }

    /// How many opcodes this thread's runs have checked the support of.
    #[must_use]
    pub fn support_checks() -> u64 {
        CHECKED.with(Cell::get)
    }

    pub(crate) fn built() {
        BUILT.with(|built| built.set(built.get().saturating_add(1)));
    }

    pub(super) fn checked() {
        CHECKED.with(|checked| checked.set(checked.get().saturating_add(1)));
    }
}

/// Counting the instructions remote programs execute, to measure them
/// against the platform's limit on one run (`books/dev/src/reference/performance.md`, "The
/// instruction limit"). While counting is on for a thread, every program
/// that thread runs is run in its counting form, which has the same
/// results and effects, and how many of the program's own instructions it
/// executed is recorded. The counting form executes twice as many and two
/// more, so a program over half the limit fails with the limit's status
/// while counted; it is a measurement, never on in Verbatim itself.
pub mod counting {
    use std::cell::RefCell;

    thread_local! {
        static COUNTS: RefCell<Option<Vec<Option<u32>>>> = const { RefCell::new(None) };
    }

    /// Turns counting on for this thread, forgetting earlier counts.
    pub fn start() {
        COUNTS.with(|counts| *counts.borrow_mut() = Some(Vec::new()));
    }

    /// Turns counting off for this thread and returns, in order, how many
    /// instructions each program run since [`start`] executed: `None` for
    /// a run that gave no count (one that failed before it ran, or whose
    /// counter could not be read).
    #[must_use]
    pub fn stop() -> Vec<Option<u32>> {
        COUNTS.with(|counts| counts.borrow_mut().take().unwrap_or_default())
    }

    pub(super) fn active() -> bool {
        COUNTS.with(|counts| counts.borrow().is_some())
    }

    pub(super) fn record(executed: Option<u32>) {
        COUNTS.with(|counts| {
            if let Some(counts) = counts.borrow_mut().as_mut() {
                counts.push(executed);
            }
        });
    }
}

fn operand_id(id: OperandId) -> AutomationRemoteOperationOperandId {
    // Operand ids are small, assigned from 1 upward.
    AutomationRemoteOperationOperandId {
        Value: i32::try_from(id.0).unwrap_or(i32::MAX),
    }
}

/// The results of one run.
pub struct Outcome {
    result: AutomationRemoteOperationResult,
}

impl std::fmt::Debug for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Outcome")
    }
}

/// An element or a range a run gave back, to be given its recording id.
pub enum Received {
    /// An element.
    Element(IUIAutomationElement),
    /// A text range.
    TextRange(IUIAutomationTextRange),
}

impl Outcome {
    /// Each of `operands` the run produced, with its id, read raw.
    fn raw_operands(
        &self,
        operands: &[OperandId],
        object: &mut dyn FnMut(OperandId, Received) -> Raw,
    ) -> Raw {
        let mut read = Vec::new();
        for &operand in operands {
            let raw = match self.result.HasOperand(operand_id(operand)) {
                Ok(false) => continue,
                Ok(true) => match self.result.GetOperand(operand_id(operand)) {
                    Ok(value) => raw_inspectable(&value, &mut |received| object(operand, received)),
                    // A null value comes back as a null pointer, which
                    // `windows` reports as an error carrying no failure code.
                    Err(error) if error.code().is_ok() => Raw::Null,
                    Err(error) => Raw::Hresult(error.code().0),
                },
                Err(error) => Raw::Hresult(error.code().0),
            };
            read.push(Raw::List(vec![Raw::Uint(u64::from(operand.0)), raw]));
        }
        Raw::List(read)
    }

    /// Whether the run produced a value for `reg` (it was requested, and
    /// the run reached the instruction that set it).
    ///
    /// # Errors
    ///
    /// The query's own failure.
    pub fn has<K>(&self, reg: Reg<K>) -> windows::core::Result<bool> {
        self.result.HasOperand(operand_id(reg.id()))
    }

    /// `Ok` when the run produced a value for `reg`.
    fn produced<K>(&self, reg: Reg<K>) -> Result<(), Error> {
        match self.has(reg) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Error::MissingResult(reg.id())),
            Err(error) => Err(Error::Uia(error)),
        }
    }

    /// `reg`'s value, converted to its Rust type.
    ///
    /// # Errors
    ///
    /// [`Error::MissingResult`] when the run produced no value for it,
    /// [`Error::Uia`] when that cannot be asked, and [`Error::ResultType`]
    /// when the value is not of `K`'s type.
    pub fn get<K: Read>(&self, reg: Reg<K>) -> Result<K::Value, Error> {
        let operand = reg.id();
        self.produced(reg)?;
        let raw = match self.result.GetOperand(operand_id(operand)) {
            Ok(raw) => Some(raw),
            // A null value comes back as a null pointer, which `windows`
            // reports as an error carrying no failure code.
            Err(error) if error.code().is_ok() => None,
            Err(error) => return Err(Error::ResultType { operand, error }),
        };
        K::read(raw).map_err(|error| Error::ResultType { operand, error })
    }

    /// A string register's value as the provider gave it, UTF-16, never
    /// decoded, or null.
    ///
    /// # Errors
    ///
    /// [`Error::MissingResult`] when the run produced no value for it,
    /// [`Error::Uia`] when that cannot be asked, and [`Error::ResultType`]
    /// when the value is neither null nor a string.
    pub fn get_utf16(&self, reg: Reg<kind::Str>) -> Result<StrRead, Error> {
        let operand = reg.id();
        self.produced(reg)?;
        let raw = match self.result.GetOperand(operand_id(operand)) {
            Ok(raw) => Some(raw),
            // A null value comes back as a null pointer, which `windows`
            // reports as an error carrying no failure code.
            Err(error) if error.code().is_ok() => None,
            Err(error) => return Err(Error::ResultType { operand, error }),
        };
        StrRead::of(raw).map_err(|error| Error::ResultType { operand, error })
    }
}

/// A string register's value, UTF-16 as the provider gave it, or null,
/// which a provider may give for an empty string: the caller says what a
/// null means where it reads one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StrRead {
    /// The value was null.
    Null,
    /// The string.
    Text(Vec<u16>),
}

impl StrRead {
    /// The value `raw` (`None` for null) read as a string.
    ///
    /// # Errors
    ///
    /// `E_NOINTERFACE` when it is neither null nor a string, or the COM
    /// error its read gave.
    fn of(raw: Option<IInspectable>) -> windows::core::Result<Self> {
        let Some(raw) = raw else {
            return Ok(Self::Null);
        };
        let value = raw.cast::<IPropertyValue>()?;
        if value.Type()? != PropertyType::String {
            return Err(windows::core::Error::from(
                windows::Win32::Foundation::E_NOINTERFACE,
            ));
        }
        Ok(Self::Text(value.GetString()?.to_vec()))
    }
}

/// A result's value when its type is known only at run time.
#[derive(Clone, Debug)]
pub enum Value {
    /// Null.
    Null,
    /// A boolean.
    Bool(bool),
    /// A signed integer.
    Int(i32),
    /// An unsigned integer.
    Uint(u32),
    /// A 64-bit integer.
    Int64(i64),
    /// A double, or a single widened to one.
    Double(f64),
    /// A UTF-16 code unit.
    Char(u16),
    /// A string.
    String(String),
    /// A point.
    Point {
        /// The horizontal coordinate.
        x: f32,
        /// The vertical coordinate.
        y: f32,
    },
    /// A rectangle.
    Rect {
        /// The left edge.
        x: f32,
        /// The top edge.
        y: f32,
        /// The width.
        width: f32,
        /// The height.
        height: f32,
    },
    /// An integer array, such as a runtime id.
    IntArray(Vec<i32>),
    /// An element, with any cache the program populated.
    Element(IUIAutomationElement),
    /// A text range.
    TextRange(IUIAutomationTextRange),
    /// An array.
    Array(Vec<Value>),
    /// Something else, left as the object Windows returned.
    Other(IInspectable),
}

impl Value {
    /// Converts one returned object.
    ///
    /// # Errors
    ///
    /// The COM error from reading a property value or an array.
    pub fn from_inspectable(raw: Option<IInspectable>) -> windows::core::Result<Self> {
        let Some(raw) = raw else {
            return Ok(Self::Null);
        };
        if let Ok(value) = raw.cast::<IPropertyValue>() {
            return Ok(match value.Type()? {
                PropertyType::Empty => Self::Null,
                PropertyType::Boolean => Self::Bool(value.GetBoolean()?),
                PropertyType::Int32 => Self::Int(value.GetInt32()?),
                PropertyType::UInt32 => Self::Uint(value.GetUInt32()?),
                PropertyType::Int64 => Self::Int64(value.GetInt64()?),
                PropertyType::Double => Self::Double(value.GetDouble()?),
                PropertyType::Single => Self::Double(f64::from(value.GetSingle()?)),
                PropertyType::Char16 => Self::Char(value.GetChar16()?),
                PropertyType::String => Self::String(value.GetString()?.to_string()),
                PropertyType::Point => {
                    let point = value.GetPoint()?;
                    Self::Point {
                        x: point.X,
                        y: point.Y,
                    }
                }
                PropertyType::Rect => {
                    let rect = value.GetRect()?;
                    Self::Rect {
                        x: rect.X,
                        y: rect.Y,
                        width: rect.Width,
                        height: rect.Height,
                    }
                }
                PropertyType::Int32Array => {
                    let mut array = windows::core::Array::<i32>::new();
                    value.GetInt32Array(&mut array)?;
                    Self::IntArray(array.to_vec())
                }
                _ => Self::Other(raw),
            });
        }
        if let Ok(vector) = raw.cast::<IVector<IInspectable>>() {
            let size = vector.Size()?;
            let mut items = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
            for index in 0..size {
                let item = match vector.GetAt(index) {
                    Ok(item) => Some(item),
                    Err(error) if error.code().is_ok() => None,
                    Err(error) => return Err(error),
                };
                items.push(Self::from_inspectable(item)?);
            }
            return Ok(Self::Array(items));
        }
        if let Ok(element) = raw.cast::<IUIAutomationElement>() {
            return Ok(Self::Element(element));
        }
        if let Ok(range) = raw.cast::<IUIAutomationTextRange>() {
            return Ok(Self::TextRange(range));
        }
        Ok(Self::Other(raw))
    }
}

/// A returned object, raw: a property value as its `PropertyType` and its
/// payload as stored, read only by the getter of its own type; a vector of
/// these; an element or a range as `object` names it; a failed read of its
/// type or size as its `HRESULT`; and an object of any other interface as
/// [`Raw::Unrecognized`] (`docs/design/recording.md`, section 3.1).
fn raw_inspectable(value: &IInspectable, object: &mut dyn FnMut(Received) -> Raw) -> Raw {
    if let Ok(property) = value.cast::<IPropertyValue>() {
        let code = |error: windows::core::Error| Raw::Hresult(error.code().0);
        let kind = match property.Type() {
            Ok(kind) => kind,
            Err(error) => return code(error),
        };
        let v = match kind {
            PropertyType::Boolean => property.GetBoolean().map_or_else(code, Raw::Bool),
            PropertyType::Int32 => property
                .GetInt32()
                .map_or_else(code, |value| Raw::Int(i64::from(value))),
            PropertyType::UInt32 => property
                .GetUInt32()
                .map_or_else(code, |value| Raw::Uint(u64::from(value))),
            PropertyType::Int64 => property.GetInt64().map_or_else(code, Raw::Int),
            PropertyType::UInt64 => property.GetUInt64().map_or_else(code, Raw::Uint),
            PropertyType::Double => property
                .GetDouble()
                .map_or_else(code, |value| Raw::Float(F64Bits::of(value))),
            PropertyType::Single => property
                .GetSingle()
                .map_or_else(code, |value| Raw::Float(F64Bits::of(f64::from(value)))),
            PropertyType::Char16 => property
                .GetChar16()
                .map_or_else(code, |value| Raw::Uint(u64::from(value))),
            PropertyType::String => property
                .GetString()
                .map_or_else(code, |text| Raw::Str(Utf16::new(text.to_vec()))),
            PropertyType::Point => property.GetPoint().map_or_else(code, |point| {
                Raw::List(vec![
                    Raw::Float(F64Bits::of(f64::from(point.X))),
                    Raw::Float(F64Bits::of(f64::from(point.Y))),
                ])
            }),
            PropertyType::Rect => property.GetRect().map_or_else(code, |rect| {
                Raw::List(
                    [rect.X, rect.Y, rect.Width, rect.Height]
                        .into_iter()
                        .map(|edge| Raw::Float(F64Bits::of(f64::from(edge))))
                        .collect(),
                )
            }),
            PropertyType::Int32Array => {
                let mut array = windows::core::Array::<i32>::new();
                property.GetInt32Array(&mut array).map_or_else(code, |()| {
                    Raw::List(
                        array
                            .iter()
                            .map(|item| Raw::Int(i64::from(*item)))
                            .collect(),
                    )
                })
            }
            _ => Raw::Null,
        };
        return Raw::Operand(Box::new(Operand {
            property_type: kind.0,
            v,
        }));
    }
    if let Ok(vector) = value.cast::<IVector<IInspectable>>() {
        let size = match vector.Size() {
            Ok(size) => size,
            Err(error) => return Raw::Hresult(error.code().0),
        };
        return Raw::List(
            (0..size)
                .map(|index| match vector.GetAt(index) {
                    Ok(item) => raw_inspectable(&item, object),
                    Err(error) if error.code().is_ok() => Raw::Null,
                    Err(error) => Raw::Hresult(error.code().0),
                })
                .collect(),
        );
    }
    if let Ok(element) = value.cast::<IUIAutomationElement>() {
        return object(Received::Element(element));
    }
    if let Ok(range) = value.cast::<IUIAutomationTextRange>() {
        return object(Received::TextRange(range));
    }
    Raw::Unrecognized
}

/// How a register's kind is read back into Rust.
pub trait Read {
    /// The Rust type the value becomes.
    type Value;

    /// Converts the returned object (`None` for null).
    ///
    /// # Errors
    ///
    /// The COM error when the object is not of this kind.
    fn read(raw: Option<IInspectable>) -> windows::core::Result<Self::Value>;
}

fn property_value(raw: Option<IInspectable>) -> windows::core::Result<IPropertyValue> {
    raw.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))?
        .cast()
}

impl Read for kind::Int {
    type Value = i32;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<i32> {
        property_value(raw)?.GetInt32()
    }
}

impl Read for kind::Uint {
    type Value = u32;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<u32> {
        property_value(raw)?.GetUInt32()
    }
}

impl Read for kind::Bool {
    type Value = bool;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<bool> {
        property_value(raw)?.GetBoolean()
    }
}

impl Read for kind::Double {
    type Value = f64;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<f64> {
        property_value(raw)?.GetDouble()
    }
}

impl Read for kind::Char {
    type Value = u16;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<u16> {
        property_value(raw)?.GetChar16()
    }
}

impl Read for kind::Str {
    type Value = String;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<String> {
        Ok(property_value(raw)?.GetString()?.to_string())
    }
}

impl Read for kind::Element {
    type Value = Option<IUIAutomationElement>;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<Self::Value> {
        raw.map(|raw| raw.cast()).transpose()
    }
}

impl Read for kind::TextRange {
    type Value = Option<IUIAutomationTextRange>;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<Self::Value> {
        raw.map(|raw| raw.cast()).transpose()
    }
}

impl Read for kind::Array {
    type Value = Vec<Value>;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<Vec<Value>> {
        match Value::from_inspectable(raw)? {
            Value::Array(items) => Ok(items),
            Value::Null
            | Value::Bool(_)
            | Value::Int(_)
            | Value::Uint(_)
            | Value::Int64(_)
            | Value::Double(_)
            | Value::Char(_)
            | Value::String(_)
            | Value::Point { .. }
            | Value::Rect { .. }
            | Value::IntArray(_)
            | Value::Element(_)
            | Value::TextRange(_)
            | Value::Other(_) => Err(windows::core::Error::from(
                windows::Win32::Foundation::E_NOINTERFACE,
            )),
        }
    }
}

impl Read for kind::Any {
    type Value = Value;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<Value> {
        Value::from_inspectable(raw)
    }
}

#[cfg(test)]
mod tests {
    use crate::builder::Builder;
    use crate::instruction::{Instruction, OperandId};
    use crate::opcode::Comparison;

    use super::StrRead;
    use windows::Foundation::PropertyValue;
    use windows::core::HSTRING;

    /// A null string register reads as null, not as an empty string.
    #[test]
    fn a_null_string_reads_as_null() {
        assert_eq!(StrRead::of(None).expect("a null reads"), StrRead::Null);
    }

    /// A string register's text reads as its code units, an empty one as
    /// empty text.
    #[test]
    fn a_string_reads_as_its_text() {
        let text = PropertyValue::CreateString(&HSTRING::from("ab")).expect("a string value");
        assert_eq!(
            StrRead::of(Some(text)).expect("a string reads"),
            StrRead::Text(vec![u16::from(b'a'), u16::from(b'b')])
        );
        let empty = PropertyValue::CreateString(&HSTRING::new()).expect("an empty string value");
        assert_eq!(
            StrRead::of(Some(empty)).expect("an empty string reads"),
            StrRead::Text(Vec::new())
        );
    }

    /// A value of another type in a string register is an error, never
    /// read as an empty string.
    #[test]
    fn a_value_of_another_type_is_an_error() {
        let number = PropertyValue::CreateInt32(7).expect("a number value");
        let error = StrRead::of(Some(number)).expect_err("a number is not a string");
        assert_eq!(
            error.code(),
            windows::Win32::Foundation::E_NOINTERFACE,
            "{error}"
        );
    }

    /// The offsets of a jump instruction, none for another.
    fn offsets(instruction: &Instruction) -> Vec<i32> {
        match instruction {
            Instruction::ForkIfFalse { offset, .. }
            | Instruction::ForkIfTrue { offset, .. }
            | Instruction::Fork { offset }
            | Instruction::NewTryBlock {
                catch_offset: offset,
            } => vec![*offset],
            Instruction::NewLoopBlock {
                break_offset,
                continue_offset,
            } => vec![*break_offset, *continue_offset],
            Instruction::Nop
            | Instruction::Set { .. }
            | Instruction::Halt
            | Instruction::EndLoopBlock
            | Instruction::BreakLoop
            | Instruction::ContinueLoop
            | Instruction::EndTryBlock
            | Instruction::SetOperationStatus { .. }
            | Instruction::GetOperationStatus { .. }
            | Instruction::Add { .. }
            | Instruction::Subtract { .. }
            | Instruction::Multiply { .. }
            | Instruction::Divide { .. }
            | Instruction::BinaryAdd { .. }
            | Instruction::BinarySubtract { .. }
            | Instruction::BinaryMultiply { .. }
            | Instruction::BinaryDivide { .. }
            | Instruction::InPlaceBoolNot { .. }
            | Instruction::InPlaceBoolAnd { .. }
            | Instruction::InPlaceBoolOr { .. }
            | Instruction::BoolNot { .. }
            | Instruction::BoolAnd { .. }
            | Instruction::BoolOr { .. }
            | Instruction::Compare { .. }
            | Instruction::NewInt { .. }
            | Instruction::NewUint { .. }
            | Instruction::NewBool { .. }
            | Instruction::NewDouble { .. }
            | Instruction::NewChar { .. }
            | Instruction::NewString { .. }
            | Instruction::NewPoint { .. }
            | Instruction::NewRect { .. }
            | Instruction::NewArray { .. }
            | Instruction::NewStringMap { .. }
            | Instruction::NewNull { .. }
            | Instruction::GetPointProperty { .. }
            | Instruction::GetRectProperty { .. }
            | Instruction::ArrayAppend { .. }
            | Instruction::ArraySetAt { .. }
            | Instruction::ArrayRemoveAt { .. }
            | Instruction::ArrayGetAt { .. }
            | Instruction::ArraySize { .. }
            | Instruction::StringMapInsert { .. }
            | Instruction::StringMapRemove { .. }
            | Instruction::StringMapHasKey { .. }
            | Instruction::StringMapLookup { .. }
            | Instruction::StringMapSize { .. }
            | Instruction::StringGetAt { .. }
            | Instruction::StringSubstr { .. }
            | Instruction::StringConcat { .. }
            | Instruction::StringSize { .. }
            | Instruction::GetPropertyValue { .. }
            | Instruction::Navigate { .. }
            | Instruction::Is { .. }
            | Instruction::NewGuid { .. }
            | Instruction::LookupId { .. }
            | Instruction::LookupGuid { .. }
            | Instruction::NewCacheRequest { .. }
            | Instruction::CacheRequestAddProperty { .. }
            | Instruction::CacheRequestAddPattern { .. }
            | Instruction::PopulateCache { .. }
            | Instruction::Stringify { .. }
            | Instruction::GetMetadataValue { .. }
            | Instruction::CallExtension { .. }
            | Instruction::IsExtensionSupported { .. }
            | Instruction::TextRangeClone { .. }
            | Instruction::GetTextPattern { .. }
            | Instruction::GetTextPattern2 { .. }
            | Instruction::TextPatternGetSelection { .. }
            | Instruction::TextPatternGetVisibleRanges { .. }
            | Instruction::TextPatternGetDocumentRange { .. }
            | Instruction::TextPattern2GetCaretRange { .. }
            | Instruction::TextRangeCompare { .. }
            | Instruction::TextRangeCompareEndpoints { .. }
            | Instruction::TextRangeExpandToEnclosingUnit { .. }
            | Instruction::TextRangeFindAttribute { .. }
            | Instruction::TextRangeFindText { .. }
            | Instruction::TextRangeGetAttributeValue { .. }
            | Instruction::TextRangeGetBoundingRectangles { .. }
            | Instruction::TextRangeGetEnclosingElement { .. }
            | Instruction::TextRangeGetText { .. }
            | Instruction::TextRangeMove { .. }
            | Instruction::TextRangeMoveEndpointByUnit { .. }
            | Instruction::TextRangeMoveEndpointByRange { .. }
            | Instruction::TextRangeSelect { .. }
            | Instruction::TextRangeAddToSelection { .. }
            | Instruction::TextRangeRemoveFromSelection { .. }
            | Instruction::TextRangeScrollIntoView { .. }
            | Instruction::TextRangeGetChildren { .. }
            | Instruction::TextRangeShowContextMenu { .. } => Vec::new(),
        }
    }

    #[test]
    fn the_counting_form_counts_before_every_instruction_and_keeps_its_jumps() {
        let mut b = Builder::new();
        let count = b.new_int(0);
        let limit = b.int(3);
        b.while_(
            |b| b.compare(count, limit, Comparison::LessThan),
            |b| {
                let flag = b.new_bool(false);
                b.if_(flag, Builder::break_loop);
                let one = b.int(1);
                b.add_assign(count, one);
            },
        );
        b.try_catch(|b| b.halt(), |_, _| {});
        let program = b.finish();
        let (counting, counter) = program.counting();
        let original: Vec<&Instruction> = program
            .emitted()
            .iter()
            .map(|emitted| &emitted.instruction)
            .collect();
        let instrumented: Vec<&Instruction> = counting
            .emitted()
            .iter()
            .map(|emitted| &emitted.instruction)
            .collect();
        // The counter and its step first, then an add before each
        // instruction.
        assert_eq!(instrumented.len(), 2 + 2 * original.len());
        let add = Instruction::Add {
            target: counter.id(),
            value: OperandId(counter.id().0 + 1),
        };
        let mut jumps = 0;
        for (index, instruction) in original.iter().enumerate() {
            assert_eq!(instrumented[2 + 2 * index], &add);
            let at = 3 + 2 * index;
            let (old, new) = (offsets(instruction), offsets(instrumented[at]));
            assert_eq!(old.len(), new.len());
            // Every jump lands on the add before its old target.
            for (old, new) in old.into_iter().zip(new) {
                let target = index.checked_add_signed(old as isize).expect("a target");
                let landed = at.checked_add_signed(new as isize).expect("a landing");
                assert_eq!(landed, 2 + 2 * target, "the jump at {index}");
                jumps += 1;
            }
        }
        // The loop block's two, its condition's fork, the break's fork, the
        // try block's catch, and the fork past the catch.
        assert_eq!(jumps, 6);
    }
}
