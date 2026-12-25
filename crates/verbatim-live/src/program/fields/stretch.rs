//! The text between controls and in them: its runs, each with its formatting,
//! split while that is mixed.

use verbatim_model::MAX_CHUNK_BYTES;
use verbatim_uia_rops::{Builder, Comparison, Reg, TypeTest, kind};

use super::{ANNOTATION_TYPES, Flag, NO_ROOM, Number, RUN, Range, UNITS, Walk, cost};

impl Walk<'_> {
    /// Emits the text of a range with no child, whole, or split while its
    /// formatting is mixed; one whose children failed to be read, `failed` not
    /// zero, with that code for its formatting.
    pub(super) fn leaf(&self, b: &mut Builder, range: Range, failed: Number) {
        let plain = b.not_equal(failed, self.zero);
        b.if_else(
            plain,
            |b| {
                self.charge(b, cost::TEXT);
                self.run(b, range, failed);
            },
            |b| self.formatted(b, range, &UNITS),
        );
    }

    /// A run of text, of the unit's one formatting, or of its own.
    pub(super) fn formatted(&self, b: &mut Builder, range: Range, units: &[i32]) {
        if units.len() < UNITS.len() {
            // A split, of a unit that has several.
            return self.formatted_alone(b, range, units);
        }
        b.if_else(
            self.alike,
            |b| {
                self.charge(b, cost::TEXT);
                self.run(b, range, self.whole);
            },
            |b| self.formatted_alone(b, range, units),
        );
    }

    /// Reads the formatting of the unit's whole text, which is that of each run
    /// when it is one, as a run's is that of each part of it: a browser takes as
    /// long for each run of a line of links as for a short line (Claude,
    /// 2026-12-25).
    pub(super) fn format_of_all(&self, b: &mut Builder, unit: Range) {
        let (format, mixed) = self.attributes(b, unit, &UNITS);
        b.set(self.whole, format);
        // Not the code of a read that failed.
        let read = b.is(TypeTest::Array, format);
        let one = b.not(mixed);
        let alike = b.and(read, one);
        b.set(self.alike, alike);
    }

    /// One attempt at a run of text: its attributes, then the run or its split
    /// by the first of `units`.
    fn formatted_alone(&self, b: &mut Builder, range: Range, units: &[i32]) {
        self.charge(b, self.text_cost());
        let (format, mixed) = self.attributes(b, range, units);
        match units.split_first() {
            Some((unit, further)) => b.if_else(
                mixed,
                |b| self.split(b, range, *unit, further),
                |b| self.run(b, range, format),
            ),
            None => (self.run(b, range, format), ()),
        };
    }

    /// Emits the read of a range's attributes: a list of their values, or the
    /// code the read failed with, and whether one is mixed.
    fn attributes(&self, b: &mut Builder, range: Range, units: &[i32]) -> (Reg<kind::Any>, Flag) {
        let format = b.new_null();
        let mixed = b.new_bool(false);
        b.try_catch(
            |b| {
                let values = b.new_array();
                b.set(format.assume(), values);
                for attribute in &self.asked.attributes {
                    let is_annotated = *attribute == ANNOTATION_TYPES;
                    let attribute = b.int(attribute.0);
                    let value = b.text_range_get_attribute_value(range, attribute);
                    let several = b.is(TypeTest::MixedAttribute, value);
                    b.or_assign(mixed, several);
                    if is_annotated && units.len() == UNITS.len() {
                        self.annotated(b, value, mixed);
                    }
                    let lacks = b.is(TypeTest::NotSupported, value);
                    // Mixed values are answered only where nothing is split.
                    if units.is_empty() {
                        b.or_assign(lacks, several);
                    }
                    b.if_(lacks, |b| b.set(value, self.null));
                    b.array_append(values, value);
                }
            },
            |b, status| {
                b.set(format.assume(), status);
                let no = b.bool(false);
                b.set(mixed, no);
            },
        );
        (format, mixed)
    }

    /// Sets `mixed` where the annotation types of a stretch read whole name one,
    /// which may be of a part of it, as the calls do (`stretch.rs`, `format`).
    fn annotated(&self, b: &mut Builder, value: Reg<kind::Any>, mixed: Flag) {
        let is_list = b.is(TypeTest::Array, value);
        b.if_(is_list, |b| {
            let (size, none) = (b.array_size(value.assume()), b.uint(0));
            let some = b.not_equal(size, none);
            b.or_assign(mixed, some);
        });
        let is_one = b.is(TypeTest::Int, value);
        b.if_(is_one, |b| {
            let some = b.not_equal(value.assume(), self.zero);
            b.or_assign(mixed, some);
        });
    }

    /// Emits a run of text and `format`, its formatting.
    fn run<K>(&self, b: &mut Builder, range: Range, format: Reg<K>) {
        let most = b.int(i32::try_from(MAX_CHUNK_BYTES.saturating_add(1)).unwrap_or(-1));
        let text = b.text_range_get_text(range, most);
        let run = b.int(RUN);
        b.array_append(self.out.pieces, run);
        b.array_append(self.out.texts, text);
        b.array_append(self.out.formats, format);
    }

    /// Emits `range` by `unit`, each piece split by the `further` units when it
    /// is mixed still, as the calls split it (`stretch.rs`, `split`).
    fn split(&self, b: &mut Builder, range: Range, unit: i32, further: &[i32]) {
        let (start, end) = (self.start, self.end);
        let no = b.bool(false);
        let (unit, one) = (b.int(unit), b.int(1));
        let at = b.text_range_clone(range);
        b.text_range_move_endpoint_by_range(at, end, range, start);
        let left = b.text_range_clone(range);
        let (going, stuck) = (b.new_bool(true), b.new_bool(false));
        b.while_(
            |b| {
                let on = b.not(self.stopped);
                b.and(going, on)
            },
            |b| {
                let piece = |b: &mut Builder| {
                    self.charge(b, cost::PIECE);
                    let moved = b.text_range_move(at, unit, one);
                    let last = b.compare(moved, self.zero, Comparison::LessThanOrEqual);
                    let order = b.text_range_compare_endpoints(at, start, range, end);
                    let past = b.compare(order, self.zero, Comparison::GreaterThanOrEqual);
                    b.or_assign(last, past);
                    let order = b.text_range_compare_endpoints(at, start, left, start);
                    let same = b.compare(order, self.zero, Comparison::LessThanOrEqual);
                    // A unit answered twice in turn: the rest is one piece.
                    let twice = b.and(same, stuck);
                    b.or_assign(last, twice);
                    b.set(stuck, same);
                    let piece = b.text_range_clone(left);
                    let not_last = b.not(last);
                    b.if_else(
                        last,
                        |b| b.set(going, no),
                        |b| b.text_range_move_endpoint_by_range(piece, end, at, start),
                    );
                    let moves_on = b.not(same);
                    let reads = b.or(last, moves_on);
                    b.if_(reads, |b| {
                        self.formatted(b, piece, further);
                        b.if_(not_last, |b| {
                            b.text_range_move_endpoint_by_range(left, start, at, start);
                        });
                    });
                };
                self.with_room(b, self.piece_room(), piece, |b| {
                    let to = b.text_range_clone(left);
                    b.text_range_move_endpoint_by_range(to, end, left, start);
                    b.set(self.at, to);
                    self.stop(b, NO_ROOM);
                });
            },
        );
    }
}
