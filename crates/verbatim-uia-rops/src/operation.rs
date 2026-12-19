//! Running a finished program: imports, execution, status, and results.
//!
//! Follows NVDA's `source/UIAHandler/_remoteOps/operation.py` and
//! `nvdaHelper/UIARemote/lowLevel.cpp` (copyright NV Access Limited and
//! contributors, GPL version 2 or later, used here under GPL-3.0-or-later),
//! calling Windows' `CoreAutomationRemoteOperation` directly.

mod outcome;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::hash::Hash;
use std::panic::Location;
use std::rc::Rc;

use windows::UI::UIAutomation::Core::{
    AutomationRemoteOperationOperandId, CoreAutomationRemoteOperation,
};
use windows::UI::UIAutomation::{AutomationElement, AutomationTextRange};
use windows::Win32::UI::Accessibility::{IUIAutomationElement, IUIAutomationTextRange};
use windows::core::Interface;

use crate::builder::{Emitted, Reg, kind};
use crate::error::{Error, Failure};
use crate::instruction::{Instruction, OperandId};
use crate::opcode::{Opcode, Status};
pub use outcome::{Outcome, Read, Received, StrRead, Value};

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
    /// (`verbatim_uia::calls`); the support check is answered locally.
    ///
    /// It blocks while the provider is stalled, as a classic call does, and
    /// UIA's connection timeout does not bound it: the process's transaction
    /// timeout (`verbatim_uia::UIA_TRANSACTION_TIMEOUT`) does, ending it with
    /// `ExecutionFailure` and `UIA_E_TIMEOUT`, so a program is one wait where
    /// a classic walk is one per remaining hop. A provider whose process has
    /// exited fails it at once with `UIA_E_ELEMENTNOTAVAILABLE`.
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
        verbatim_win32::calls::count(verbatim_model::CallKind::Uia);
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

#[cfg(test)]
mod tests {
    use crate::builder::Builder;
    use crate::instruction::{Instruction, OperandId};
    use crate::opcode::Comparison;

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
