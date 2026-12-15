//! Constants, new registers, and what any register can be asked.
//!
//! Ported in design from NVDA's `source/UIAHandler/_remoteOps/builder.py`,
//! `remoteAPI.py`, and `remoteTypes/` (copyright NV Access Limited and
//! contributors, GPL version 2 or later, used here under GPL-3.0-or-later).

use windows::core::GUID;

use super::kind::{
    Any, Array, Bool, CacheRequest, Char, Double, Element, Guid, Int, Point, Rect, Str, StringMap,
    Uint,
};
use super::{Builder, Equatable, Ordered, Reg};
use crate::instruction::{Instruction, OperandId, TypeTest};
use crate::opcode::Comparison;

impl Builder {
    // Constants and constructors.

    /// A constant integer, set once at the start of the program and shared
    /// by every use of the same value. Never change a constant's register.
    #[track_caller]
    pub fn int(&mut self, value: i32) -> Reg<Int> {
        if let Some(&id) = self.int_constants.get(&value) {
            return Reg::new(id);
        }
        let reg: Reg<Int> = self.allocate();
        self.emit_constant(Instruction::NewInt {
            result: reg.id,
            value,
        });
        self.int_constants.insert(value, reg.id);
        reg
    }

    /// A constant unsigned integer; see [`Builder::int`].
    #[track_caller]
    pub fn uint(&mut self, value: u32) -> Reg<Uint> {
        if let Some(&id) = self.uint_constants.get(&value) {
            return Reg::new(id);
        }
        let reg: Reg<Uint> = self.allocate();
        self.emit_constant(Instruction::NewUint {
            result: reg.id,
            value,
        });
        self.uint_constants.insert(value, reg.id);
        reg
    }

    /// A constant boolean; see [`Builder::int`].
    #[track_caller]
    pub fn bool(&mut self, value: bool) -> Reg<Bool> {
        if let Some(&id) = self.bool_constants.get(&value) {
            return Reg::new(id);
        }
        let reg: Reg<Bool> = self.allocate();
        self.emit_constant(Instruction::NewBool {
            result: reg.id,
            value,
        });
        self.bool_constants.insert(value, reg.id);
        reg
    }

    /// A constant string; see [`Builder::int`].
    #[track_caller]
    pub fn string(&mut self, value: &str) -> Reg<Str> {
        if let Some(&id) = self.string_constants.get(value) {
            return Reg::new(id);
        }
        let reg: Reg<Str> = self.allocate();
        self.emit_constant(Instruction::NewString {
            result: reg.id,
            value: value.to_owned(),
        });
        self.string_constants.insert(value.to_owned(), reg.id);
        reg
    }

    /// A new integer variable, set where this is emitted (each time a loop
    /// passes it).
    #[track_caller]
    pub fn new_int(&mut self, value: i32) -> Reg<Int> {
        self.produce(|result| Instruction::NewInt { result, value })
    }

    /// A new unsigned integer variable.
    #[track_caller]
    pub fn new_uint(&mut self, value: u32) -> Reg<Uint> {
        self.produce(|result| Instruction::NewUint { result, value })
    }

    /// A new boolean variable.
    #[track_caller]
    pub fn new_bool(&mut self, value: bool) -> Reg<Bool> {
        self.produce(|result| Instruction::NewBool { result, value })
    }

    /// A new double variable.
    #[track_caller]
    pub fn new_double(&mut self, value: f64) -> Reg<Double> {
        self.produce(|result| Instruction::NewDouble { result, value })
    }

    /// A new character variable.
    #[track_caller]
    pub fn new_char(&mut self, value: u16) -> Reg<Char> {
        self.produce(|result| Instruction::NewChar { result, value })
    }

    /// A new string variable.
    #[track_caller]
    pub fn new_string(&mut self, value: &str) -> Reg<Str> {
        let value = value.to_owned();
        self.produce(|result| Instruction::NewString { result, value })
    }

    /// A new point.
    #[track_caller]
    pub fn new_point(&mut self, x: f64, y: f64) -> Reg<Point> {
        self.produce(|result| Instruction::NewPoint { result, x, y })
    }

    /// A new rectangle.
    #[track_caller]
    pub fn new_rect(&mut self, left: f64, top: f64, width: f64, height: f64) -> Reg<Rect> {
        self.produce(|result| Instruction::NewRect {
            result,
            left,
            top,
            width,
            height,
        })
    }

    /// A new, empty array.
    #[track_caller]
    pub fn new_array(&mut self) -> Reg<Array> {
        self.produce(|result| Instruction::NewArray { result })
    }

    /// A new, empty string map.
    #[track_caller]
    pub fn new_string_map(&mut self) -> Reg<StringMap> {
        self.produce(|result| Instruction::NewStringMap { result })
    }

    /// A new null, which an element or text range register can be set to.
    #[track_caller]
    pub fn new_null(&mut self) -> Reg<Any> {
        self.produce(|result| Instruction::NewNull { result })
    }

    /// A new null element, for a register that may be given an element
    /// later.
    #[track_caller]
    pub fn new_null_element(&mut self) -> Reg<Element> {
        self.produce(|result| Instruction::NewNull { result })
    }

    /// A new GUID.
    #[track_caller]
    pub fn new_guid(&mut self, value: GUID) -> Reg<Guid> {
        self.produce(|result| Instruction::NewGuid { result, value })
    }

    /// A new, empty cache request.
    #[track_caller]
    pub fn new_cache_request(&mut self) -> Reg<CacheRequest> {
        self.produce(|result| Instruction::NewCacheRequest { result })
    }

    // General instructions.

    /// Sets `target` to `value`. Elements, text ranges, arrays, and string
    /// maps are held by reference, so both registers then name one object.
    #[track_caller]
    pub fn set<K>(&mut self, target: Reg<K>, value: Reg<K>) {
        self.emit(Instruction::Set {
            target: target.id,
            value: value.id,
        });
    }

    /// Whether `left` equals `right`.
    #[track_caller]
    pub fn equal<K: Equatable>(&mut self, left: Reg<K>, right: Reg<K>) -> Reg<Bool> {
        self.compare_unchecked(left.id, right.id, Comparison::Equal)
    }

    /// Whether `left` differs from `right`.
    #[track_caller]
    pub fn not_equal<K: Equatable>(&mut self, left: Reg<K>, right: Reg<K>) -> Reg<Bool> {
        self.compare_unchecked(left.id, right.id, Comparison::NotEqual)
    }

    /// Compares two ordered values.
    #[track_caller]
    pub fn compare<K: Ordered>(
        &mut self,
        left: Reg<K>,
        right: Reg<K>,
        comparison: Comparison,
    ) -> Reg<Bool> {
        self.compare_unchecked(left.id, right.id, comparison)
    }

    #[track_caller]
    fn compare_unchecked(
        &mut self,
        left: OperandId,
        right: OperandId,
        comparison: Comparison,
    ) -> Reg<Bool> {
        self.produce(|result| Instruction::Compare {
            result,
            left,
            right,
            comparison,
        })
    }

    /// Whether `reg` holds a value of the tested type.
    #[track_caller]
    pub fn is<K>(&mut self, test: TypeTest, reg: Reg<K>) -> Reg<Bool> {
        self.produce(|result| Instruction::Is {
            test,
            result,
            target: reg.id,
        })
    }

    /// Whether `reg` is null.
    #[track_caller]
    pub fn is_null<K>(&mut self, reg: Reg<K>) -> Reg<Bool> {
        self.is(TypeTest::Null, reg)
    }

    /// `reg`'s value as a string.
    #[track_caller]
    pub fn stringify<K>(&mut self, reg: Reg<K>) -> Reg<Str> {
        self.produce(|result| Instruction::Stringify {
            result,
            target: reg.id,
        })
    }

    /// The operation's status: zero, or the error an instruction raised.
    #[track_caller]
    pub fn get_operation_status(&mut self) -> Reg<Int> {
        self.produce(|result| Instruction::GetOperationStatus { result })
    }

    /// Sets the operation's status.
    #[track_caller]
    pub fn set_operation_status(&mut self, status: Reg<Int>) {
        self.emit(Instruction::SetOperationStatus { status: status.id });
    }
}
