//! Points, rectangles, arrays, string maps and strings.
//!
//! The arrays and strings are ported in design from NVDA's
//! `source/UIAHandler/_remoteOps/remoteTypes/__init__.py` (copyright NV
//! Access Limited and contributors, GPL version 2 or later, used here under
//! GPL-3.0-or-later).

use super::kind::{Any, Array, Bool, Char, Double, Point, Rect, Str, StringMap, Uint};
use super::{Builder, Index, Reg};
use crate::instruction::Instruction;
use crate::opcode::{PointProperty, RectProperty};

impl Builder {
    // Points and rectangles.

    /// One coordinate of a point.
    #[track_caller]
    pub fn point_property(&mut self, point: Reg<Point>, property: PointProperty) -> Reg<Double> {
        self.produce(|result| Instruction::GetPointProperty {
            result,
            target: point.id,
            property,
        })
    }

    /// One part of a rectangle.
    #[track_caller]
    pub fn rect_property(&mut self, rect: Reg<Rect>, property: RectProperty) -> Reg<Double> {
        self.produce(|result| Instruction::GetRectProperty {
            result,
            target: rect.id,
            property,
        })
    }

    // Arrays.

    /// Appends `value` to `array`.
    #[track_caller]
    pub fn array_append<K>(&mut self, array: Reg<Array>, value: Reg<K>) {
        self.emit(Instruction::ArrayAppend {
            target: array.id,
            value: value.id,
        });
    }

    /// Sets the item at `index`.
    #[track_caller]
    pub fn array_set_at<I: Index, K>(&mut self, array: Reg<Array>, index: Reg<I>, value: Reg<K>) {
        self.emit(Instruction::ArraySetAt {
            target: array.id,
            index: index.id,
            value: value.id,
        });
    }

    /// Removes the item at `index`, returning it.
    #[track_caller]
    pub fn array_remove_at<I: Index>(&mut self, array: Reg<Array>, index: Reg<I>) -> Reg<Any> {
        self.produce(|result| Instruction::ArrayRemoveAt {
            result,
            target: array.id,
            index: index.id,
        })
    }

    /// The item at `index`.
    #[track_caller]
    pub fn array_get_at<I: Index>(&mut self, array: Reg<Array>, index: Reg<I>) -> Reg<Any> {
        self.produce(|result| Instruction::ArrayGetAt {
            result,
            target: array.id,
            index: index.id,
        })
    }

    /// The number of items.
    #[track_caller]
    pub fn array_size(&mut self, array: Reg<Array>) -> Reg<Uint> {
        self.produce(|result| Instruction::ArraySize {
            result,
            target: array.id,
        })
    }

    // String maps.

    /// Inserts or replaces the entry for `key`.
    #[track_caller]
    pub fn map_insert<K>(&mut self, map: Reg<StringMap>, key: Reg<Str>, value: Reg<K>) {
        self.emit(Instruction::StringMapInsert {
            target: map.id,
            key: key.id,
            value: value.id,
        });
    }

    /// Removes the entry for `key`, returning what the platform reports.
    #[track_caller]
    pub fn map_remove(&mut self, map: Reg<StringMap>, key: Reg<Str>) -> Reg<Any> {
        self.produce(|result| Instruction::StringMapRemove {
            result,
            target: map.id,
            key: key.id,
        })
    }

    /// Whether the map has an entry for `key`.
    #[track_caller]
    pub fn map_has_key(&mut self, map: Reg<StringMap>, key: Reg<Str>) -> Reg<Bool> {
        self.produce(|result| Instruction::StringMapHasKey {
            result,
            target: map.id,
            key: key.id,
        })
    }

    /// The entry for `key`; the run fails if there is none.
    #[track_caller]
    pub fn map_lookup(&mut self, map: Reg<StringMap>, key: Reg<Str>) -> Reg<Any> {
        self.produce(|result| Instruction::StringMapLookup {
            result,
            target: map.id,
            key: key.id,
        })
    }

    /// The number of entries.
    #[track_caller]
    pub fn map_size(&mut self, map: Reg<StringMap>) -> Reg<Uint> {
        self.produce(|result| Instruction::StringMapSize {
            result,
            target: map.id,
        })
    }

    // Strings.

    /// The character at `index`.
    #[track_caller]
    pub fn string_get_at<I: Index>(&mut self, string: Reg<Str>, index: Reg<I>) -> Reg<Char> {
        self.produce(|result| Instruction::StringGetAt {
            result,
            target: string.id,
            index: index.id,
        })
    }

    /// `length` characters from `index`.
    #[track_caller]
    pub fn substring<I: Index>(
        &mut self,
        string: Reg<Str>,
        index: Reg<I>,
        length: Reg<I>,
    ) -> Reg<Str> {
        self.produce(|result| Instruction::StringSubstr {
            result,
            target: string.id,
            index: index.id,
            length: length.id,
        })
    }

    /// `left` followed by `right`.
    #[track_caller]
    pub fn concat(&mut self, left: Reg<Str>, right: Reg<Str>) -> Reg<Str> {
        self.produce(|result| Instruction::StringConcat {
            result,
            left: left.id,
            right: right.id,
        })
    }

    /// The string's length in UTF-16 code units.
    #[track_caller]
    pub fn string_size(&mut self, string: Reg<Str>) -> Reg<Uint> {
        self.produce(|result| Instruction::StringSize {
            result,
            target: string.id,
        })
    }
}
