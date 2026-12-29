//! A program's frame and what its steps share: the text, its points and its units.
//! Each step's own instructions are in [`super::steps`]. A program reads what the
//! call gatherer reads ([`Raw`](verbatim_reader_rules::execute::Raw)), call for
//! call: each helper here is the program's form of the text adapter's method of its
//! name (`verbatim-reader-rules`, `text.rs`), so that the two read alike, which the
//! contract suite checks against the real UI Automation core.

use windows::Win32::UI::Accessibility::{
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character,
    TextUnit_Document, TextUnit_Format, TextUnit_Line, TextUnit_Page, TextUnit_Paragraph,
    TextUnit_Word,
};

use verbatim_model::MAX_CHUNK_BYTES;
use verbatim_uia_rops::{Builder, Comparison, Reg, kind};
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit as RangeUnit};

use super::steps::{Gathered, UnitRegisters, emit};
use verbatim_windows_calls::api::program::{Ends, Movement, Shape, Shapes, Spot};

pub(super) type Range = Reg<kind::TextRange>;
pub(super) type Flag = Reg<kind::Bool>;
pub(super) type Number = Reg<kind::Int>;
pub(super) type Text = Reg<kind::Str>;

/// The registers a program's answer is read from.
#[derive(Clone, Debug)]
pub struct Registers {
    /// Whether the element has a text: every step's registers are read
    /// only when it does.
    pub text: Flag,
    /// Each step's, in the program's order.
    pub steps: Vec<Step>,
}

/// One step's registers.
#[derive(Clone, Debug)]
pub struct Step {
    /// Whether it ran, for a step that runs only once the earlier steps
    /// whose points it starts from found them; `None` for one that always
    /// runs.
    pub ran: Option<Flag>,
    /// What it read.
    pub read: Gathered,
}

impl Step {
    /// The flag that says it found its points, for one that may not.
    fn found(&self) -> Option<Flag> {
        self.read.found().or(self.ran)
    }
}

/// What every emitter shares: the text and the endpoints' names.
#[derive(Clone, Copy)]
pub(super) struct Cx {
    pub(super) element: Reg<kind::Element>,
    pub(super) pattern: Reg<kind::TextPattern>,
    pub(super) start: Number,
    pub(super) end: Number,
    pub(super) zero: Number,
}

impl Cx {
    const fn endpoint(self, end: Endpoint) -> Number {
        match end {
            Endpoint::Start => self.start,
            Endpoint::End => self.end,
        }
    }
}

/// A length limit as UI Automation takes it: past the type's end, none.
pub(super) fn most(b: &mut Builder, most: usize) -> Number {
    b.int(i32::try_from(most).unwrap_or(-1))
}

/// UI Automation's unit for a range unit, as the platform's calls give it.
fn unit(b: &mut Builder, unit: RangeUnit) -> Number {
    b.int(
        match unit {
            RangeUnit::Character => TextUnit_Character,
            RangeUnit::Word => TextUnit_Word,
            RangeUnit::Line => TextUnit_Line,
            RangeUnit::Paragraph => TextUnit_Paragraph,
            RangeUnit::Page => TextUnit_Page,
            RangeUnit::Document => TextUnit_Document,
            RangeUnit::Format => TextUnit_Format,
        }
        .0,
    )
}

/// The program for `shapes`, one text's steps, its element at `element`
/// and the ranges it imports at `ranges`.
pub fn program(
    b: &mut Builder,
    element: Reg<kind::Element>,
    ranges: &[Range],
    shapes: &Shapes,
) -> Registers {
    let pattern = b.get_text_pattern(element, false);
    let none = b.is_null(pattern);
    let text = b.not(none);
    let text = b.add_to_results(text);
    let cx = Cx {
        element,
        pattern,
        start: b.int(TextPatternRangeEndpoint_Start.0),
        end: b.int(TextPatternRangeEndpoint_End.0),
        zero: b.int(0),
    };
    // Each step's flag, which the steps that start from its points need
    // set, is made before the text's branch, so that it holds false for
    // a text with none.
    let every = |b: &mut Builder| {
        let mut done: Vec<Step> = Vec::new();
        for shape in shapes {
            let step = emit_step(b, cx, ranges, &done, shape);
            done.push(step);
        }
        done
    };
    let steps = if shapes.alone() {
        every(b)
    } else {
        b.if_(text, every)
    };
    Registers { text, steps }
}

/// The flag that says an earlier step found the points `shape` starts
/// from, if any of them can be missing.
fn needed(b: &mut Builder, done: &[Step], shape: &Shape) -> Option<Flag> {
    let mut flags = shape.spots().into_iter().filter_map(|spot| match spot {
        Spot::Step(at, _) => done.get(at).and_then(Step::found),
        Spot::Start | Spot::End | Spot::Imported(_) => None,
    });
    let first = flags.next()?;
    Some(flags.fold(first, |all, flag| b.and(all, flag)))
}

fn emit_step(b: &mut Builder, cx: Cx, ranges: &[Range], done: &[Step], shape: &Shape) -> Step {
    let Some(needed) = needed(b, done, shape) else {
        return Step {
            ran: None,
            read: emit(b, cx, ranges, done, shape),
        };
    };
    let ran = b.new_bool(false);
    let ran = b.add_to_results(ran);
    let read = b.if_(needed, |b| {
        let read = emit(b, cx, ranges, done, shape);
        let yes = b.bool(true);
        b.set(ran, yes);
        read
    });
    Step {
        ran: Some(ran),
        read,
    }
}

/// The range a spot names.
#[expect(
    clippy::unreachable,
    reason = "a program imports every range it names, and `Shapes::push` takes a point of an earlier step only from one that reads it"
)]
pub(super) fn at_spot(
    b: &mut Builder,
    cx: Cx,
    ranges: &[Range],
    done: &[Step],
    spot: Spot,
) -> Range {
    let range = match spot {
        Spot::Start => return edge(b, cx, Endpoint::Start),
        Spot::End => return edge(b, cx, Endpoint::End),
        Spot::Imported(index) => ranges.get(index).copied(),
        Spot::Step(step, of) => done.get(step).and_then(|done| done.read.point(of)),
    };
    // The limit of `Shapes`: `done` and `ranges` are built in the order of
    // its steps and imports, but outside it.
    range.unwrap_or_else(|| unreachable!("a program names {spot:?}, which it holds no range for"))
}

/// `Text::at`: `range` collapsed at `end`, on a copy.
pub(super) fn at(b: &mut Builder, cx: Cx, range: Range, end: Endpoint) -> Range {
    let other = match end {
        Endpoint::Start => Endpoint::End,
        Endpoint::End => Endpoint::Start,
    };
    let copy = b.text_range_clone(range);
    b.text_range_move_endpoint_by_range(copy, cx.endpoint(other), range, cx.endpoint(end));
    copy
}

/// `Text::edge`.
pub(super) fn edge(b: &mut Builder, cx: Cx, end: Endpoint) -> Range {
    let document = b.text_pattern_get_document_range(cx.pattern);
    at(b, cx, document, end)
}

/// `Text::order`: above zero when `one` is after `other`.
pub(super) fn order(b: &mut Builder, cx: Cx, one: Range, other: Range) -> Number {
    b.text_range_compare_endpoints(one, cx.start, other, cx.start)
}

/// `Text::between`.
fn between(b: &mut Builder, cx: Cx, one: Range, other: Range) -> Range {
    let past = order(b, cx, one, other);
    let after = b.compare(past, cx.zero, Comparison::GreaterThan);
    let from = b.new_null().assume::<kind::TextRange>();
    let to = b.new_null().assume::<kind::TextRange>();
    b.if_else(
        after,
        |b| {
            b.set(from, other);
            b.set(to, one);
        },
        |b| {
            b.set(from, one);
            b.set(to, other);
        },
    );
    let range = b.text_range_clone(from);
    b.text_range_move_endpoint_by_range(range, cx.end, to, cx.start);
    range
}

/// `Segment::range`: the range between two points, through the
/// character at its later end when the step gives the points past them.
pub(super) fn between_ends(
    b: &mut Builder,
    cx: Cx,
    ranges: &[Range],
    done: &[Step],
    ends: Ends,
) -> Range {
    let from = at_spot(b, cx, ranges, done, ends.start);
    let to = at_spot(b, cx, ranges, done, ends.end);
    let Some((past_start, past_end)) = ends.through else {
        return between(b, cx, from, to);
    };
    let past_start = at_spot(b, cx, ranges, done, past_start);
    let past_end = at_spot(b, cx, ranges, done, past_end);
    let past = order(b, cx, from, to);
    let after = b.compare(past, cx.zero, Comparison::GreaterThan);
    let one = b.new_null().assume::<kind::TextRange>();
    let other = b.new_null().assume::<kind::TextRange>();
    b.set(one, from);
    b.if_else(
        after,
        |b| {
            b.set(one, to);
            b.set(other, past_start);
        },
        |b| b.set(other, past_end),
    );
    between(b, cx, one, other)
}

/// `Text::moved`: the point moved by units, and how many it went.
pub(super) fn moved(b: &mut Builder, cx: Cx, from: Range, movement: Movement) -> (Range, Number) {
    let Movement { unit: by, count } = movement;
    if by == RangeUnit::Document {
        // The document: its start or end, and one unit unless the point
        // was there already.
        let to = edge(
            b,
            cx,
            if count < 0 {
                Endpoint::Start
            } else {
                Endpoint::End
            },
        );
        let went = b.new_int(count.signum());
        if count != 0 {
            let past = order(b, cx, from, to);
            let there = b.equal(past, cx.zero);
            b.if_(there, |b| b.set(went, cx.zero));
        }
        return (to, went);
    }
    let by = unit(b, by);
    let expanded = b.text_range_clone(from);
    b.text_range_expand_to_enclosing_unit(expanded, by);
    let start = at(b, cx, expanded, Endpoint::Start);
    let to = b.text_range_clone(start);
    let count = b.int(count);
    let went = b.text_range_move(to, by, count);
    (to, went)
}

/// `Text::unit_at`.
fn unit_at(b: &mut Builder, cx: Cx, point: Range, by: RangeUnit) -> UnitRegisters {
    let (start, range) = enclosing(b, cx, point, by);
    unit_from(b, cx, (start, range), point)
}

/// The unit around `point`, before it is read: its start and the whole of it.
pub(super) fn enclosing(b: &mut Builder, cx: Cx, point: Range, by: RangeUnit) -> (Range, Range) {
    let by = unit(b, by);
    let range = b.text_range_clone(point);
    b.text_range_expand_to_enclosing_unit(range, by);
    (at(b, cx, range, Endpoint::Start), range)
}

/// `Text::unit_from`.
fn unit_from(
    b: &mut Builder,
    cx: Cx,
    (start, range): (Range, Range),
    point: Range,
) -> UnitRegisters {
    let before = b.text_range_clone(start);
    b.text_range_move_endpoint_by_range(before, cx.end, point, cx.start);
    let limit = most(b, MAX_CHUNK_BYTES);
    let before = b.text_range_get_text(before, limit);
    let mut found = unit_of(b, start, range);
    found.before = Some(b.add_to_results(before));
    found
}

/// `Text::unit_of`.
pub(super) fn unit_of(b: &mut Builder, start: Range, range: Range) -> UnitRegisters {
    let limit = most(b, MAX_CHUNK_BYTES + 1);
    let text = b.text_range_get_text(range, limit);
    UnitRegisters {
        start: b.add_to_results(start),
        range: b.add_to_results(range),
        text: b.add_to_results(text),
        before: None,
    }
}

/// `Text::char_offset`'s read: the text before a point, all of it.
pub(super) fn before(b: &mut Builder, cx: Cx, point: Range) -> Text {
    let start = edge(b, cx, Endpoint::Start);
    let before = between(b, cx, start, point);
    let all = b.int(-1);
    let text = b.text_range_get_text(before, all);
    b.add_to_results(text)
}

/// `Text::units`, every one of `count` read, so that the reader cuts them
/// where reading ahead would have stopped: the first always, and each
/// later one while the one before had a next. The first, and those after
/// it.
pub(super) fn units(
    b: &mut Builder,
    cx: Cx,
    point: Range,
    (by, count): (RangeUnit, u16),
    (found, ended): (&mut Vec<Flag>, &mut Vec<Flag>),
) -> (UnitRegisters, Vec<UnitRegisters>) {
    let first = unit_at(b, cx, point, by);
    let mut rest: Vec<UnitRegisters> = Vec::new();
    let going = b.new_bool(true);
    for _ in 1..count {
        let last_start = rest.last().map_or(first.start, |last| last.start);
        let next_found = b.new_bool(false);
        let next_found = b.add_to_results(next_found);
        let no_next = b.new_bool(false);
        let no_next = b.add_to_results(no_next);
        let next = b.if_(going, |b| {
            let movement = Movement { unit: by, count: 1 };
            let (to, went) = moved(b, cx, last_start, movement);
            let stopped = b.equal(went, cx.zero);
            let ((), next) = b.if_else(
                stopped,
                |b| {
                    let yes = b.bool(true);
                    b.set(no_next, yes);
                },
                |b| {
                    // `Text::unit_after`: a unit that starts no later than the
                    // one before it is that one again.
                    let (start, range) = enclosing(b, cx, to, by);
                    let past = order(b, cx, start, last_start);
                    let same = b.compare(past, cx.zero, Comparison::LessThanOrEqual);
                    let ((), next) = b.if_else(
                        same,
                        |b| {
                            let yes = b.bool(true);
                            b.set(no_next, yes);
                        },
                        |b| {
                            let next = unit_from(b, cx, (start, range), to);
                            let yes = b.bool(true);
                            b.set(next_found, yes);
                            next
                        },
                    );
                    next
                },
            );
            b.set(going, next_found);
            next
        });
        found.push(next_found);
        ended.push(no_next);
        rest.push(next);
    }
    (first, rest)
}

/// `Text::span`: the unit, and how far its end moved.
pub(super) fn span(
    b: &mut Builder,
    cx: Cx,
    point: Range,
    by: RangeUnit,
    count: u16,
) -> (UnitRegisters, Number) {
    let asked = i32::from(count);
    let (to, went) = moved(
        b,
        cx,
        point,
        Movement {
            unit: by,
            count: asked,
        },
    );
    let end = b.new_null().assume::<kind::TextRange>();
    b.set(end, to);
    let asked = b.int(asked);
    let short = b.compare(went, asked, Comparison::LessThan);
    b.if_(short, |b| {
        let finish = edge(b, cx, Endpoint::End);
        b.set(end, finish);
    });
    let range = between(b, cx, point, end);
    (unit_of(b, point, range), b.add_to_results(went))
}
