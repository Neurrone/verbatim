//! The typed program builder.
//!
//! Ported in design from NVDA's `source/UIAHandler/_remoteOps/builder.py`,
//! `remoteAPI.py`, and `remoteTypes/` (copyright NV Access Limited and
//! contributors, GPL version 2 or later, used here under
//! GPL-3.0-or-later): registers typed by what they hold, constants gathered
//! in a section ahead of the program, structured control flow that computes
//! its own jump offsets, and a record of where each instruction was
//! emitted. NVDA's local emulator and its Python operator overloading are
//! not ported.
//!
//! A program is written once per call, with that call's values as
//! constants. Each method emits instructions; nothing runs until the
//! finished [`Operation`] executes. Control flow takes closures, which run
//! once at build time to emit their bodies:
//!
//! ```no_run
//! # use verbatim_uia_rops::{Builder, NavigationDirection};
//! # fn example(element: &windows::Win32::UI::Accessibility::IUIAutomationElement) {
//! let mut b = Builder::new();
//! let current = b.import_element(element);
//! let count = b.new_int(0);
//! b.while_(
//!     |b| {
//!         let null = b.is_null(current);
//!         b.not(null)
//!     },
//!     |b| {
//!         let parent = b.navigate(current, NavigationDirection::Parent);
//!         b.set(current, parent);
//!         let one = b.int(1);
//!         b.add_assign(count, one);
//!     },
//! );
//! b.add_to_results(count);
//! let operation = b.finish();
//! # }
//! ```

mod arithmetic;
mod containers;
mod control_flow;
mod elements;
mod text_ranges;
mod values;

use std::collections::HashMap;
use std::marker::PhantomData;
use std::panic::Location;

use windows::Win32::UI::Accessibility::{IUIAutomationElement, IUIAutomationTextRange};

use crate::instruction::{Instruction, OperandId};
use crate::operation::{Import, Operation};
use kind::{Any, Char, Double, Element, Int, Str, TextRange, Uint};

/// The types a register can hold, as marker types for [`Reg`](Reg).
pub mod kind {
    /// A UIA element (or null).
    #[derive(Debug)]
    pub enum Element {}
    /// A UIA text range (or null).
    #[derive(Debug)]
    pub enum TextRange {}
    /// A UIA text pattern (or null), `TextPattern` or `TextPattern2`.
    #[derive(Debug)]
    pub enum TextPattern {}
    /// A signed 32-bit integer.
    #[derive(Debug)]
    pub enum Int {}
    /// An unsigned 32-bit integer.
    #[derive(Debug)]
    pub enum Uint {}
    /// A boolean.
    #[derive(Debug)]
    pub enum Bool {}
    /// A double.
    #[derive(Debug)]
    pub enum Double {}
    /// A UTF-16 code unit.
    #[derive(Debug)]
    pub enum Char {}
    /// A string.
    #[derive(Debug)]
    pub enum Str {}
    /// A point.
    #[derive(Debug)]
    pub enum Point {}
    /// A rectangle.
    #[derive(Debug)]
    pub enum Rect {}
    /// An array of values of any type.
    #[derive(Debug)]
    pub enum Array {}
    /// A map from strings to values of any type.
    #[derive(Debug)]
    pub enum StringMap {}
    /// A cache request, filled by `PopulateCache`.
    #[derive(Debug)]
    pub enum CacheRequest {}
    /// A GUID.
    #[derive(Debug)]
    pub enum Guid {}
    /// A value whose type is known only when the program runs: a property
    /// value, an array item, or a string map entry. [`Reg::assume`](Reg::assume) names
    /// its type.
    #[derive(Debug)]
    pub enum Any {}
}

/// The kinds that order: integers, doubles, and characters.
pub trait Ordered: sealed::Sealed {}
impl Ordered for Int {}
impl Ordered for Uint {}
impl Ordered for Double {}
impl Ordered for Char {}

/// The kinds `equal` and `not_equal` take: only those a program run
/// against UI Automation in this repository's tests has compared. UI
/// Automation's remote operations rejected a `Compare` of two booleans
/// with `E_UNEXPECTED` and ended the program (found on 2026-11-20 measuring
/// a generated focus read; NVDA's library allows it but NVDA never emits
/// one), so a kind joins this list only with a test that runs its
/// comparison. Test a boolean directly, or its `not`; take an `Any` as
/// its type once a `TypeTest` has proven it.
pub trait Equatable: sealed::Sealed {}
impl Equatable for Int {}
impl Equatable for Uint {}
impl Equatable for Str {}
/// The kinds arithmetic works on.
pub trait Numeric: sealed::Sealed {}
impl Numeric for Int {}
impl Numeric for Uint {}
impl Numeric for Double {}

/// The kinds an index can be.
pub trait Index: sealed::Sealed {}
impl Index for Int {}
impl Index for Uint {}

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::Int {}
    impl Sealed for super::Uint {}
    impl Sealed for super::Double {}
    impl Sealed for super::Char {}
    impl Sealed for super::Any {}
    impl Sealed for super::Str {}
}

/// A register holding a value of kind `K`. Copyable; it only names the
/// register.
pub struct Reg<K> {
    id: OperandId,
    kind: PhantomData<fn() -> K>,
}

impl<K> Clone for Reg<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for Reg<K> {}

impl<K> std::fmt::Debug for Reg<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Reg({})", self.id.0)
    }
}

impl<K> Reg<K> {
    pub(crate) const fn new(id: OperandId) -> Self {
        Self {
            id,
            kind: PhantomData,
        }
    }

    /// The register's operand id.
    #[must_use]
    pub const fn id(self) -> OperandId {
        self.id
    }

    /// The same register, its type left to the run.
    #[must_use]
    pub const fn any(self) -> Reg<Any> {
        Reg::new(self.id)
    }
}

impl Reg<Any> {
    /// The same register, taken to hold a `K`. Nothing checks this while
    /// building; an instruction given a value of the wrong type fails when
    /// the program runs.
    #[must_use]
    pub const fn assume<K>(self) -> Reg<K> {
        Reg::new(self.id)
    }
}

/// An instruction with the source location of the call that emitted it.
pub(crate) struct Emitted {
    pub(crate) instruction: Instruction,
    pub(crate) location: &'static Location<'static>,
}

/// Builds one program. See the [module documentation](self).
pub struct Builder {
    constants: Vec<Emitted>,
    /// The main section being emitted: the whole of it, or, inside a
    /// control-flow construct, the section of it that construct is
    /// gathering ([`Section`]).
    main: Vec<Emitted>,
    /// Where `main`'s first instruction lands in the finished main
    /// section: 0 outside every construct.
    base: usize,
    next_id: u32,
    int_constants: HashMap<i32, OperandId>,
    uint_constants: HashMap<u32, OperandId>,
    bool_constants: HashMap<bool, OperandId>,
    string_constants: HashMap<String, OperandId>,
    imports: Vec<(OperandId, Import)>,
    results: Vec<OperandId>,
    loop_depth: usize,
}

impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

impl Builder {
    /// An empty program.
    #[must_use]
    pub fn new() -> Self {
        Self {
            constants: Vec::new(),
            main: Vec::new(),
            base: 0,
            next_id: 1,
            int_constants: HashMap::new(),
            uint_constants: HashMap::new(),
            bool_constants: HashMap::new(),
            string_constants: HashMap::new(),
            imports: Vec::new(),
            results: Vec::new(),
            loop_depth: 0,
        }
    }

    /// A new register, whose id no other register of the program has.
    #[expect(
        clippy::expect_used,
        reason = "a program's registers are far fewer than `u32::MAX`, its instructions being bounded by the platform's limit; past it a register would share another's id, so the build stops loudly"
    )]
    fn allocate<K>(&mut self) -> Reg<K> {
        let id = OperandId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("a program has fewer than u32::MAX registers");
        Reg::new(id)
    }

    /// Emits `instruction` into the program, recording the caller's source
    /// location.
    #[track_caller]
    fn emit(&mut self, instruction: Instruction) {
        self.main.push(Emitted {
            instruction,
            location: Location::caller(),
        });
    }

    /// Starts gathering a section of the main section apart, to be placed
    /// `ahead` instructions past what is emitted so far, once the jump
    /// before it, which needs its length, is known; [`end`](Self::end)
    /// gives it back.
    fn begin(&mut self, ahead: usize) -> Section {
        let base = self.emitted_count().saturating_add(ahead);
        Section {
            outer: std::mem::take(&mut self.main),
            base: std::mem::replace(&mut self.base, base),
        }
    }

    /// Ends the section `section` began, and returns its instructions.
    fn end(&mut self, section: Section) -> Vec<Emitted> {
        self.base = section.base;
        std::mem::replace(&mut self.main, section.outer)
    }

    #[track_caller]
    fn emit_constant(&mut self, instruction: Instruction) {
        self.constants.push(Emitted {
            instruction,
            location: Location::caller(),
        });
    }

    /// Emits an instruction that writes a new register and returns it.
    #[track_caller]
    fn produce<K>(&mut self, make: impl FnOnce(OperandId) -> Instruction) -> Reg<K> {
        let result = self.allocate();
        self.emit(make(result.id));
        result
    }

    /// How many instructions the program's main section holds so far: a
    /// stretch of straight-line code executes as many as it emitted.
    pub(crate) fn emitted_count(&self) -> usize {
        self.base.saturating_add(self.main.len())
    }

    // Imports and results.

    /// Imports `element` into a new register. Every element and text range
    /// in one program must come from the same provider process.
    pub fn import_element(&mut self, element: &IUIAutomationElement) -> Reg<Element> {
        let reg = self.allocate();
        self.imports
            .push((reg.id, Import::Element(element.clone())));
        reg
    }

    /// Imports `range` into a new register.
    pub fn import_text_range(&mut self, range: &IUIAutomationTextRange) -> Reg<TextRange> {
        let reg = self.allocate();
        self.imports
            .push((reg.id, Import::TextRange(range.clone())));
        reg
    }

    /// Asks for `reg`'s value after the run, and returns it for reading
    /// with [`Outcome::get`](crate::Outcome::get).
    pub fn add_to_results<K>(&mut self, reg: Reg<K>) -> Reg<K> {
        if !self.results.contains(&reg.id) {
            self.results.push(reg.id);
        }
        reg
    }

    /// Finishes the program with a `Halt`, as NVDA ends every program.
    #[must_use]
    #[track_caller]
    pub fn finish(mut self) -> Operation {
        crate::operation::work::built();
        self.emit(Instruction::Halt);
        let mut emitted = self.constants;
        emitted.append(&mut self.main);
        Operation::new(emitted, self.imports, self.results, self.next_id)
    }
}

/// A section of the main section gathered apart ([`Builder::begin`]): what
/// was emitted before it, and where that lands.
struct Section {
    outer: Vec<Emitted>,
    base: usize,
}

/// A jump's offset over `sections` and `more` instructions besides,
/// saturating at `i32::MAX`, past the platform's limit on a program.
fn offset<const N: usize>(sections: [&[Emitted]; N], more: usize) -> i32 {
    let over = sections
        .iter()
        .fold(more, |sum, section| sum.saturating_add(section.len()));
    i32::try_from(over).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests;
