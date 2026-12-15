//! Arithmetic and logic on registers.
//!
//! Ported in design from NVDA's
//! `source/UIAHandler/_remoteOps/remoteTypes/__init__.py` (copyright NV
//! Access Limited and contributors, GPL version 2 or later, used here under
//! GPL-3.0-or-later).

use super::kind::Bool;
use super::{Builder, Numeric, Reg};
use crate::instruction::Instruction;

impl Builder {
    // Arithmetic.

    /// `left + right`.
    #[track_caller]
    pub fn add<K: Numeric>(&mut self, left: Reg<K>, right: Reg<K>) -> Reg<K> {
        self.produce(|result| Instruction::BinaryAdd {
            result,
            left: left.id,
            right: right.id,
        })
    }

    /// `left - right`.
    #[track_caller]
    pub fn subtract<K: Numeric>(&mut self, left: Reg<K>, right: Reg<K>) -> Reg<K> {
        self.produce(|result| Instruction::BinarySubtract {
            result,
            left: left.id,
            right: right.id,
        })
    }

    /// `left * right`.
    #[track_caller]
    pub fn multiply<K: Numeric>(&mut self, left: Reg<K>, right: Reg<K>) -> Reg<K> {
        self.produce(|result| Instruction::BinaryMultiply {
            result,
            left: left.id,
            right: right.id,
        })
    }

    /// `left / right`.
    #[track_caller]
    pub fn divide<K: Numeric>(&mut self, left: Reg<K>, right: Reg<K>) -> Reg<K> {
        self.produce(|result| Instruction::BinaryDivide {
            result,
            left: left.id,
            right: right.id,
        })
    }

    /// `target += value`.
    #[track_caller]
    pub fn add_assign<K: Numeric>(&mut self, target: Reg<K>, value: Reg<K>) {
        self.emit(Instruction::Add {
            target: target.id,
            value: value.id,
        });
    }

    /// `target -= value`.
    #[track_caller]
    pub fn subtract_assign<K: Numeric>(&mut self, target: Reg<K>, value: Reg<K>) {
        self.emit(Instruction::Subtract {
            target: target.id,
            value: value.id,
        });
    }

    /// `target *= value`.
    #[track_caller]
    pub fn multiply_assign<K: Numeric>(&mut self, target: Reg<K>, value: Reg<K>) {
        self.emit(Instruction::Multiply {
            target: target.id,
            value: value.id,
        });
    }

    /// `target /= value`.
    #[track_caller]
    pub fn divide_assign<K: Numeric>(&mut self, target: Reg<K>, value: Reg<K>) {
        self.emit(Instruction::Divide {
            target: target.id,
            value: value.id,
        });
    }

    // Booleans.

    /// `!value`.
    #[track_caller]
    pub fn not(&mut self, value: Reg<Bool>) -> Reg<Bool> {
        self.produce(|result| Instruction::BoolNot {
            result,
            target: value.id,
        })
    }

    /// `left && right` (both are already evaluated).
    #[track_caller]
    pub fn and(&mut self, left: Reg<Bool>, right: Reg<Bool>) -> Reg<Bool> {
        self.produce(|result| Instruction::BoolAnd {
            result,
            left: left.id,
            right: right.id,
        })
    }

    /// `left || right` (both are already evaluated).
    #[track_caller]
    pub fn or(&mut self, left: Reg<Bool>, right: Reg<Bool>) -> Reg<Bool> {
        self.produce(|result| Instruction::BoolOr {
            result,
            left: left.id,
            right: right.id,
        })
    }

    /// Negates `target` in place.
    #[track_caller]
    pub fn not_assign(&mut self, target: Reg<Bool>) {
        self.emit(Instruction::InPlaceBoolNot { target: target.id });
    }

    /// `target = target && value`.
    #[track_caller]
    pub fn and_assign(&mut self, target: Reg<Bool>, value: Reg<Bool>) {
        self.emit(Instruction::InPlaceBoolAnd {
            target: target.id,
            value: value.id,
        });
    }

    /// `target = target || value`.
    #[track_caller]
    pub fn or_assign(&mut self, target: Reg<Bool>, value: Reg<Bool>) {
        self.emit(Instruction::InPlaceBoolOr {
            target: target.id,
            value: value.id,
        });
    }
}
