//! What a program does for each kind of step
//! ([`Shape`](verbatim_windows_calls::api::program::Shape)): the instructions that
//! read it ([`emit()`]), the registers they leave ([`Gathered`]), the points of them
//! that a later step starts from ([`Gathered::point`]), and each register's value
//! read raw ([`read()`]). What the kinds share of a text is in [`super::emit`].

use verbatim_model::MAX_RANGE_BYTES;
use verbatim_uia_rops::{Builder, Comparison, Outcome, Reg, kind};
use verbatim_windows_calls::api::program::{
    CaretAnswer, MoveAnswer, Movement, Of, Reading, SelectionAnswer, Shape, Spot, StepRead,
    TextAnswer, VisibleAnswer,
};
use verbatim_windows_calls::api::uia::Endpoint;
use verbatim_windows_calls::failure::FailureCode;

use super::emit::{
    Cx, Flag, Number, Range, Step, Text, at, at_spot, before, between_ends, edge, most, moved,
    order, span, units,
};
use super::fields::{self, Registers as FieldsRegisters};
use super::{
    Held, attribute, elements, fields_of, got, int, one, range, read_only, text, texts, unit,
};
use crate::Element;

/// What one step's program read.
#[derive(Clone, Debug)]
pub enum Gathered {
    /// A `Caret`'s.
    Caret(CaretRegisters),
    /// A `ReadText`'s.
    ReadText(TextRegisters),
    /// A `ReadRange`'s: the text of the range, read past its limit.
    ReadRange(Text),
    /// A `Select`'s: nothing but that it ran.
    Select,
    /// A `Visible`'s.
    Visible(VisibleRegisters),
    /// A `Move`'s.
    Move(MoveRegisters),
    /// A `ComparePoints`'s: how the first point's start compares, and the code of
    /// a comparison that failed, zero for none.
    ComparePoints(Number, Number),
    /// A `CompareSelection`'s.
    CompareSelection(SelectionRegisters),
    /// A `Fields`'s.
    Fields(FieldsRegisters),
    /// A `ReadOnly`'s, as [`elements::document`] tells it.
    ReadOnly(Reg<kind::Any>),
    /// A `Selected`'s: [`elements::selected_name`]'s, or its failure's code.
    Selected(Reg<kind::Any>),
}

/// A `Caret`'s registers.
#[derive(Clone, Debug)]
pub struct CaretRegisters {
    /// Whether the provider gave a selection: the rest are read only when
    /// it did.
    pub has: Flag,
    /// The selection.
    pub range: Range,
    /// Its start.
    pub caret: Range,
    /// Whether it is empty.
    pub empty: Flag,
    /// For a selection that is not empty: its end, and how the caret
    /// compares with the text's start.
    pub end: Range,
    /// See `end`.
    pub from_top: Number,
    /// The text before the caret, when the step counts it.
    pub before: Option<Text>,
    /// The selection's end, its caret when it is empty: a point later
    /// steps start from.
    selection_end: Range,
}

/// One unit's registers.
#[derive(Clone, Debug)]
pub struct UnitRegisters {
    /// Its start.
    pub start: Range,
    /// The whole of it.
    pub range: Range,
    /// Its text, read past the limit.
    pub text: Text,
    /// The text from its start to the point it was read at, for a unit
    /// read at a point.
    pub before: Option<Text>,
}

/// A `ReadText`'s registers.
#[derive(Clone, Debug)]
pub struct TextRegisters {
    /// How far the point moved before the read.
    pub moved: Number,
    /// The first unit, always read.
    pub first: UnitRegisters,
    /// The units after the first, each read when `found` says so.
    pub rest: Vec<UnitRegisters>,
    /// For each unit after the first, whether it was found.
    pub found: Vec<Flag>,
    /// For each unit but the last, whether no unit came after it.
    pub ended: Vec<Flag>,
    /// For a span, how far its end moved, and how far it was asked to,
    /// which is more at the text's end.
    pub span: Option<(Number, i32)>,
    /// The first unit's end.
    pub end: Range,
    /// The text before the first unit, when the step counts it.
    pub before: Option<Text>,
}

/// A `Visible`'s registers.
#[derive(Clone, Debug)]
pub struct VisibleRegisters {
    /// The start of what is shown.
    pub start: Range,
    /// Its end.
    pub end: Range,
    /// How its start compares with the text's.
    pub from_top: Number,
    /// Its text, read past the limit.
    pub text: Text,
}

/// A `Move`'s registers.
#[derive(Clone, Debug)]
pub struct MoveRegisters {
    /// The point it moved from.
    pub from: Range,
    /// The point it moved to.
    pub to: Range,
    /// How many units it went.
    pub moved: Number,
    /// The text before where it landed, when the step counts it.
    pub before: Option<Text>,
}

/// A `CompareSelection`'s registers, as
/// [`SelectionAnswer`](verbatim_windows_calls::api::program::SelectionAnswer)
/// describes them.
#[derive(Clone, Debug)]
pub struct SelectionRegisters {
    /// The code that the comparison of the starts or of the ends failed with, zero
    /// for none: the rest are read only when it is.
    pub failed: Number,
    pub start: Number,
    pub end: Number,
    pub new_length: Number,
    pub old_length: Number,
    pub start_to_end: Number,
    pub end_to_start: Number,
    pub new: Text,
    pub old: Text,
    pub start_part: Text,
    pub end_part: Text,
    pub whole: bool,
}

impl Gathered {
    /// The flag that says it found its points, for a kind that may run and
    /// find none.
    pub(super) const fn found(&self) -> Option<Flag> {
        match self {
            Self::Caret(caret) => Some(caret.has),
            Self::ReadText(_)
            | Self::ReadRange(_)
            | Self::Select
            | Self::Visible(_)
            | Self::Move(_)
            | Self::ComparePoints(..)
            | Self::CompareSelection(_)
            | Self::Fields(_)
            | Self::ReadOnly(_)
            | Self::Selected(_) => None,
        }
    }

    /// The point `of` its read, `None` for one it does not read.
    pub(super) const fn point(&self, of: Of) -> Option<Range> {
        use Of::{
            Caret, Chunk, ChunkEnd, ChunkStart, Moved, Selection, SelectionEnd, SelectionStart,
            VisibleEnd, VisibleStart,
        };
        match self {
            Self::Caret(caret) => match of {
                Caret | SelectionStart => Some(caret.caret),
                SelectionEnd => Some(caret.selection_end),
                Selection => Some(caret.range),
                Chunk | ChunkStart | ChunkEnd | VisibleStart | VisibleEnd | Moved => None,
            },
            Self::ReadText(text) => match of {
                ChunkStart => Some(text.first.start),
                ChunkEnd => Some(text.end),
                Chunk => Some(text.first.range),
                Caret | SelectionStart | SelectionEnd | Selection | VisibleStart | VisibleEnd
                | Moved => None,
            },
            Self::Visible(visible) => match of {
                VisibleStart => Some(visible.start),
                VisibleEnd => Some(visible.end),
                Caret | SelectionStart | SelectionEnd | Selection | Chunk | ChunkStart
                | ChunkEnd | Moved => None,
            },
            Self::Move(moved) => match of {
                Moved => Some(moved.to),
                Caret | SelectionStart | SelectionEnd | Selection | Chunk | ChunkStart
                | ChunkEnd | VisibleStart | VisibleEnd => None,
            },
            Self::ReadRange(_)
            | Self::Select
            | Self::ComparePoints(..)
            | Self::CompareSelection(_)
            | Self::Fields(_)
            | Self::ReadOnly(_)
            | Self::Selected(_) => None,
        }
    }
}

/// The instructions of a step of `shape`, `done` the steps before it.
pub(super) fn emit(
    b: &mut Builder,
    cx: Cx,
    ranges: &[Range],
    done: &[Step],
    shape: &Shape,
) -> Gathered {
    let point = |b: &mut Builder, spot: Spot| at_spot(b, cx, ranges, done, spot);
    match *shape {
        Shape::Fields(ref asked) => {
            Gathered::Fields(fields::walk(b, (cx.element, cx.pattern), point, asked))
        }
        Shape::ReadOnly => {
            let told = elements::document(b, cx.element);
            Gathered::ReadOnly(b.add_to_results(told))
        }
        Shape::Selected => {
            let told = b.new_null();
            b.try_catch(
                |b| {
                    let name = elements::selected_name(b, cx.element);
                    b.set(told, name);
                },
                |b, status| b.set(told.assume(), status),
            );
            Gathered::Selected(b.add_to_results(told))
        }
        Shape::Caret { char_offset } => Gathered::Caret(caret(b, cx, char_offset)),
        Shape::ReadText {
            at,
            movement,
            reading,
            count,
            char_offset,
        } => {
            let at = point(b, at);
            Gathered::ReadText(read_text(
                b,
                cx,
                at,
                (movement, reading, count),
                char_offset,
            ))
        }
        Shape::ReadRange(ends) => {
            let range = between_ends(b, cx, ranges, done, ends);
            // Whole, so that the reader counts every code point
            // (`RangeText::characters`) before it cuts the text.
            let whole = b.int(-1);
            let text = b.text_range_get_text(range, whole);
            Gathered::ReadRange(b.add_to_results(text))
        }
        Shape::Select(ends) => {
            let range = between_ends(b, cx, ranges, done, ends);
            b.text_range_select(range);
            Gathered::Select
        }
        Shape::Visible => Gathered::Visible(visible(b, cx)),
        Shape::Move {
            at,
            movement,
            char_offset,
        } => {
            let from = point(b, at);
            let (to, moved) = moved(b, cx, from, movement);
            let before = char_offset.then(|| before(b, cx, to));
            Gathered::Move(MoveRegisters {
                from: b.add_to_results(from),
                to: b.add_to_results(to),
                moved: b.add_to_results(moved),
                before,
            })
        }
        Shape::ComparePoints { point: one, than } => {
            let one = point(b, one);
            let than = point(b, than);
            let [compared, failed] = [(); 2].map(|()| b.new_int(0));
            b.try_catch(
                |b| {
                    let order = order(b, cx, one, than);
                    b.set(compared, order);
                },
                |b, status| b.set(failed, status),
            );
            Gathered::ComparePoints(b.add_to_results(compared), b.add_to_results(failed))
        }
        Shape::CompareSelection {
            before,
            after,
            whole,
        } => {
            let old = point(b, before);
            let new = point(b, after);
            Gathered::CompareSelection(compare_selection(b, cx, (new, old), whole))
        }
    }
}

/// Two places that the provider did not compare, from the code it `failed` with;
/// none where it compared them.
fn uncompared<R, E>(outcome: &Outcome, failed: Number) -> Option<StepRead<R, E>> {
    let code = got(outcome, failed).map(|code| FailureCode::try_from(code).ok());
    code.transpose().map(StepRead::Uncompared)
}

/// Each register of one step's program, read raw.
pub(super) fn read(
    outcome: &Outcome,
    read: &Gathered,
    held: &Held<'_>,
) -> StepRead<crate::Range, Element> {
    match read {
        Gathered::Caret(CaretRegisters {
            has,
            range: selection,
            caret,
            empty,
            end,
            from_top,
            before,
            ..
        }) => StepRead::Caret(CaretAnswer {
            has: got(outcome, *has),
            range: range(outcome, *selection),
            caret: range(outcome, *caret),
            empty: got(outcome, *empty),
            end: range(outcome, *end),
            from_top: got(outcome, *from_top),
            before: texts(outcome, *before),
        }),
        Gathered::ReadText(TextRegisters {
            moved,
            first,
            rest,
            found,
            ended,
            span,
            end,
            before,
        }) => StepRead::ReadText(TextAnswer {
            moved: got(outcome, *moved),
            first: unit(outcome, first),
            rest: rest
                .iter()
                .map(|registers| unit(outcome, registers))
                .collect(),
            found: found.iter().map(|found| got(outcome, *found)).collect(),
            ended: ended.iter().map(|ended| got(outcome, *ended)).collect(),
            span: span.map(|(went, asked)| (got(outcome, went), asked)),
            end: range(outcome, *end),
            before: texts(outcome, *before),
        }),
        Gathered::ReadRange(read) => StepRead::ReadRange(text(outcome, *read)),
        Gathered::Select => StepRead::Select,
        Gathered::Visible(VisibleRegisters {
            start,
            end,
            from_top,
            text: shown,
        }) => StepRead::Visible(VisibleAnswer {
            start: range(outcome, *start),
            end: range(outcome, *end),
            from_top: got(outcome, *from_top),
            text: text(outcome, *shown),
        }),
        Gathered::Move(MoveRegisters {
            from,
            to,
            moved,
            before,
        }) => StepRead::Move(MoveAnswer {
            from: range(outcome, *from),
            to: range(outcome, *to),
            moved: got(outcome, *moved),
            before: texts(outcome, *before),
        }),
        Gathered::ComparePoints(order, failed) => uncompared(outcome, *failed)
            .unwrap_or_else(|| StepRead::ComparePoints(got(outcome, *order))),
        Gathered::CompareSelection(SelectionRegisters {
            failed,
            start,
            end,
            new_length,
            old_length,
            start_to_end,
            end_to_start,
            new,
            old,
            start_part,
            end_part,
            whole,
        }) => uncompared(outcome, *failed).unwrap_or_else(|| {
            StepRead::CompareSelection(SelectionAnswer {
                start: got(outcome, *start),
                end: got(outcome, *end),
                new_length: got(outcome, *new_length),
                old_length: got(outcome, *old_length),
                start_to_end: got(outcome, *start_to_end),
                end_to_start: got(outcome, *end_to_start),
                new: text(outcome, *new),
                old: text(outcome, *old),
                start_part: text(outcome, *start_part),
                end_part: text(outcome, *end_part),
                whole: *whole,
            })
        }),
        Gathered::Fields(registers) => StepRead::Fields(fields_of(outcome, registers, held)),
        Gathered::ReadOnly(told) => {
            StepRead::ReadOnly(one(outcome, *told, |told| read_only(&told)))
        }
        Gathered::Selected(told) => StepRead::Selected(one(outcome, *told, |told| {
            Some(int(&told).map_or_else(|| Ok(attribute(told)), Err))
        })),
    }
}

/// `Segment::caret` with `Text::selected`.
fn caret(b: &mut Builder, cx: Cx, char_offset: bool) -> CaretRegisters {
    let has = b.new_bool(false);
    let has = b.add_to_results(has);
    let ranges = b.text_pattern_get_selection(cx.pattern);
    let size = b.array_size(ranges);
    let none = b.uint(0);
    let some = b.not_equal(size, none);
    b.if_(some, |b| {
        let yes = b.bool(true);
        b.set(has, yes);
        let range = b.array_get_at(ranges, none).assume::<kind::TextRange>();
        let past = b.text_range_compare_endpoints(range, cx.end, range, cx.start);
        let empty = b.equal(past, cx.zero);
        let caret = at(b, cx, range, Endpoint::Start);
        let before = char_offset.then(|| before(b, cx, caret));
        let selection_end = b.new_null().assume::<kind::TextRange>();
        b.set(selection_end, caret);
        let end = b.new_null().assume::<kind::TextRange>();
        let from_top = b.new_int(0);
        let selected = b.not(empty);
        b.if_(selected, |b| {
            let top = edge(b, cx, Endpoint::Start);
            let order = order(b, cx, caret, top);
            b.set(from_top, order);
            let finish = at(b, cx, range, Endpoint::End);
            b.set(end, finish);
            b.set(selection_end, finish);
        });
        CaretRegisters {
            has,
            range: b.add_to_results(range),
            caret: b.add_to_results(caret),
            empty: b.add_to_results(empty),
            end: b.add_to_results(end),
            from_top: b.add_to_results(from_top),
            before,
            selection_end,
        }
    })
}

/// The `ReadText` gatherer: the point moved, then its units or its span.
fn read_text(
    b: &mut Builder,
    cx: Cx,
    point: Range,
    (movement, reading, count): (Option<Movement>, Reading, u16),
    char_offset: bool,
) -> TextRegisters {
    let (point, went) = match movement {
        Some(movement) => moved(b, cx, point, movement),
        None => (point, b.int(0)),
    };
    let went = b.add_to_results(went);
    let mut found = Vec::new();
    let mut ended = Vec::new();
    let mut span_end = None;
    let (first, rest) = match reading {
        Reading::Span(by) => {
            let (span, to) = span(b, cx, point, by, count);
            span_end = Some((to, i32::from(count)));
            (span, Vec::new())
        }
        Reading::Units(by) => units(b, cx, point, (by, count), (&mut found, &mut ended)),
    };
    let end = at(b, cx, first.range, Endpoint::End);
    let before = char_offset.then(|| before(b, cx, first.start));
    TextRegisters {
        moved: went,
        first,
        rest,
        found,
        ended,
        span: span_end,
        end: b.add_to_results(end),
        before,
    }
}

/// `Segment::visible`.
fn visible(b: &mut Builder, cx: Cx) -> VisibleRegisters {
    let shown = b.text_pattern_get_visible_ranges(cx.pattern);
    let size = b.array_size(shown);
    let none = b.uint(0);
    let empty = b.equal(size, none);
    let range = b.new_null().assume::<kind::TextRange>();
    b.if_else(
        empty,
        |b| {
            let document = b.text_pattern_get_document_range(cx.pattern);
            b.set(range, document);
        },
        |b| {
            let first = b.array_get_at(shown, none).assume::<kind::TextRange>();
            let one = b.uint(1);
            let last = b.subtract(size, one);
            let last = b.array_get_at(shown, last).assume::<kind::TextRange>();
            let copy = b.text_range_clone(first);
            b.text_range_move_endpoint_by_range(copy, cx.end, last, cx.end);
            b.set(range, copy);
        },
    );
    let top = edge(b, cx, Endpoint::Start);
    let start = at(b, cx, range, Endpoint::Start);
    let end = at(b, cx, range, Endpoint::End);
    let from_top = order(b, cx, start, top);
    let limit = most(b, MAX_RANGE_BYTES + 1);
    let text = b.text_range_get_text(range, limit);
    VisibleRegisters {
        start: b.add_to_results(start),
        end: b.add_to_results(end),
        from_top: b.add_to_results(from_top),
        text: b.add_to_results(text),
    }
}

/// `Text::difference`: how the selection `new` differs from `old`, with the
/// text of each part of them that changed, chosen as
/// [`parts`](verbatim_reader_rules::selection::parts) chooses them. A failure to
/// compare the two at all is its answer.
fn compare_selection(
    b: &mut Builder,
    cx: Cx,
    (new, old): (Range, Range),
    whole: bool,
) -> SelectionRegisters {
    let [failed, start, end] = [(); 3].map(|()| b.new_int(0));
    b.try_catch(
        |b| {
            // Set once neither is refused: nothing is then read of a refusal.
            let starts = b.text_range_compare_endpoints(new, cx.start, old, cx.start);
            let ends = b.text_range_compare_endpoints(new, cx.end, old, cx.end);
            b.set(start, starts);
            b.set(end, ends);
        },
        |b, status| b.set(failed, status),
    );
    let numbers = [(); 4].map(|()| b.new_int(0));
    let texts = [(); 4].map(|()| b.new_null().assume::<kind::Str>());
    let [new_length, old_length, start_to_end, end_to_start] = numbers;
    let [new_text, old_text, start_part, end_part] = texts;
    let start_moved = b.not_equal(start, cx.zero);
    let end_moved = b.not_equal(end, cx.zero);
    let moved = b.or(start_moved, end_moved);
    b.if_(moved, |b| {
        for (into, one, other) in [
            (new_length, (new, cx.end), (new, cx.start)),
            (old_length, (old, cx.end), (old, cx.start)),
            (start_to_end, (new, cx.start), (old, cx.end)),
            (end_to_start, (new, cx.end), (old, cx.start)),
        ] {
            let order = b.text_range_compare_endpoints(one.0, one.1, other.0, other.1);
            b.set(into, order);
        }
        let some_new = b.not_equal(new_length, cx.zero);
        let some_old = b.not_equal(old_length, cx.zero);
        let both = b.and(some_new, some_old);
        let past = b.compare(start_to_end, cx.zero, Comparison::GreaterThan);
        let short = b.compare(end_to_start, cx.zero, Comparison::LessThan);
        let apart = b.or(past, short);
        let near = b.not(apart);
        let near = b.and(both, near);
        let all = b.int(-1);
        let read_new = |b: &mut Builder| {
            b.if_(some_new, |b| {
                let text = b.text_range_get_text(new, all);
                b.set(new_text, text);
            });
        };
        if whole {
            read_new(b);
        }
        b.if_else(
            near,
            |b| {
                for (part, moved, order, out, ends) in [
                    // An end moved out of the old selection when the start
                    // went back or the end went on.
                    (
                        start_part,
                        start_moved,
                        start,
                        Comparison::LessThan,
                        (cx.end, cx.start),
                    ),
                    (
                        end_part,
                        end_moved,
                        end,
                        Comparison::GreaterThan,
                        (cx.start, cx.end),
                    ),
                ] {
                    b.if_(moved, |b| {
                        let out = b.compare(order, cx.zero, out);
                        let outer = b.new_null().assume::<kind::TextRange>();
                        let inner = b.new_null().assume::<kind::TextRange>();
                        b.if_else(
                            out,
                            |b| {
                                b.set(outer, new);
                                b.set(inner, old);
                            },
                            |b| {
                                b.set(outer, old);
                                b.set(inner, new);
                            },
                        );
                        let (set, at) = ends;
                        let range = b.text_range_clone(outer);
                        b.text_range_move_endpoint_by_range(range, set, inner, at);
                        let text = b.text_range_get_text(range, all);
                        b.set(part, text);
                    });
                }
            },
            |b| {
                if !whole {
                    read_new(b);
                }
                b.if_(some_old, |b| {
                    let text = b.text_range_get_text(old, all);
                    b.set(old_text, text);
                });
            },
        );
    });
    SelectionRegisters {
        failed: b.add_to_results(failed),
        start: b.add_to_results(start),
        end: b.add_to_results(end),
        new_length: b.add_to_results(new_length),
        old_length: b.add_to_results(old_length),
        start_to_end: b.add_to_results(start_to_end),
        end_to_start: b.add_to_results(end_to_start),
        new: b.add_to_results(new_text),
        old: b.add_to_results(old_text),
        start_part: b.add_to_results(start_part),
        end_part: b.add_to_results(end_part),
        whole,
    }
}
