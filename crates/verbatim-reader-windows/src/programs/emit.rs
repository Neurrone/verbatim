//! The emitters: each fusable step's program, which reads what the call
//! gatherer reads ([`Raw`](verbatim_reader_rules_rewrite::execute::Raw)),
//! call for call: each helper here is the program's form of the text
//! adapter's method of its name (`verbatim-reader-rules-rewrite`,
//! `text.rs`), so that the two read alike, which the contract suite
//! checks against the real UI Automation core.

use windows::Win32::UI::Accessibility::{
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character,
    TextUnit_Document, TextUnit_Line, TextUnit_Page, TextUnit_Paragraph, TextUnit_Word,
};

use verbatim_model::{MAX_CHUNK_BYTES, MAX_RANGE_BYTES, TextUnit};
use verbatim_reader_rules_rewrite::platform::{End, RangeUnit};
use verbatim_reader_rules_rewrite::values::uia;
use verbatim_uia_rops::{Builder, Comparison, Reg, kind};

use super::shape::{Ends, Movement, Of, Reading, Shape, Spot};

type Range = Reg<kind::TextRange>;
type Flag = Reg<kind::Bool>;
type Number = Reg<kind::Int>;
type Text = Reg<kind::Str>;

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
    /// A `ComparePoints`'s: how the first point's start compares.
    ComparePoints(Number),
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
    /// Its culture.
    pub culture: Reg<kind::Any>,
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

/// What every emitter shares: the text and the endpoints' names.
#[derive(Clone, Copy)]
struct Cx {
    pattern: Reg<kind::TextPattern>,
    start: Number,
    end: Number,
    zero: Number,
}

impl Cx {
    const fn endpoint(self, end: End) -> Number {
        match end {
            End::Start => self.start,
            End::Finish => self.end,
        }
    }
}

/// A length limit as UI Automation takes it: past the type's end, none.
fn most(b: &mut Builder, most: usize) -> Number {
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
        }
        .0,
    )
}

/// `Builder::if_`, giving back what `body` built.
fn if_then<T>(b: &mut Builder, condition: Flag, body: impl FnOnce(&mut Builder) -> T) -> T {
    let mut built = None;
    b.if_(condition, |b| built = Some(body(b)));
    once(built)
}

/// `Builder::if_else`, giving back what `otherwise` built.
fn if_else_then<T>(
    b: &mut Builder,
    condition: Flag,
    then: impl FnOnce(&mut Builder),
    otherwise: impl FnOnce(&mut Builder) -> T,
) -> T {
    let mut built = None;
    b.if_else(condition, then, |b| built = Some(otherwise(b)));
    once(built)
}

/// What a branch's body built, which the builder builds before it returns.
#[expect(
    clippy::expect_used,
    reason = "`Builder::if_` and `Builder::if_else` build each branch's body once before they return, so its value is always there"
)]
fn once<T>(built: Option<T>) -> T {
    built.expect("the branch's body is built at once")
}

/// The program for `shapes`, one text's steps, its element at `element`
/// and the ranges it imports at `ranges`.
pub fn program(
    b: &mut Builder,
    element: Reg<kind::Element>,
    ranges: &[Range],
    shapes: &[Shape],
) -> Registers {
    let pattern = b.get_text_pattern(element, false);
    let none = b.is_null(pattern);
    let text = b.not(none);
    let text = b.add_to_results(text);
    let cx = Cx {
        pattern,
        start: b.int(TextPatternRangeEndpoint_Start.0),
        end: b.int(TextPatternRangeEndpoint_End.0),
        zero: b.int(0),
    };
    // Each step's flag, which the steps that start from its points need
    // set, is made before the text's branch, so that it holds false for
    // a text with none.
    let mut steps: Vec<Step> = Vec::new();
    let mut emitted = None;
    b.if_(text, |b| {
        let mut done: Vec<Step> = Vec::new();
        for shape in shapes {
            let step = emit_step(b, cx, ranges, &done, shape);
            done.push(step);
        }
        emitted = Some(done);
    });
    steps.extend(emitted.into_iter().flatten());
    Registers { text, steps }
}

/// The flag that says an earlier step found the points `shape` starts
/// from, if any of them can be missing.
fn needed(b: &mut Builder, done: &[Step], shape: &Shape) -> Option<Flag> {
    let mut flags = shape.spots().into_iter().filter_map(|spot| match spot {
        Spot::Step(at, _) => done.get(at).and_then(ok),
        Spot::Start | Spot::End | Spot::Imported(_) => None,
    });
    let first = flags.next()?;
    Some(flags.fold(first, |all, flag| b.and(all, flag)))
}

/// The flag that says a step found its points, for one that may not.
fn ok(step: &Step) -> Option<Flag> {
    match &step.read {
        Gathered::Caret(caret) => Some(caret.has),
        _ => step.ran,
    }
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
    let read = if_then(b, needed, |b| {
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

fn emit(b: &mut Builder, cx: Cx, ranges: &[Range], done: &[Step], shape: &Shape) -> Gathered {
    let point = |b: &mut Builder, spot: Spot| at_spot(b, cx, ranges, done, spot);
    match *shape {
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
            let limit = most(b, MAX_RANGE_BYTES + 1);
            let text = b.text_range_get_text(range, limit);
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
            let order = order(b, cx, one, than);
            Gathered::ComparePoints(b.add_to_results(order))
        }
    }
}

/// The range a spot names.
#[expect(
    clippy::unreachable,
    reason = "a plan names only a range it imported, and only a point an earlier step of the program reads (`Plan::spot`)"
)]
fn at_spot(b: &mut Builder, cx: Cx, ranges: &[Range], done: &[Step], spot: Spot) -> Range {
    match spot {
        Spot::Start => edge(b, cx, End::Start),
        Spot::End => edge(b, cx, End::Finish),
        Spot::Imported(index) => match ranges.get(index) {
            Some(range) => *range,
            None => unreachable!("a plan names imported range {index}, which it did not import"),
        },
        Spot::Step(step, of) => match (done.get(step).map(|done| &done.read), of) {
            (Some(Gathered::Caret(caret)), Of::Caret | Of::SelectionStart) => caret.caret,
            (Some(Gathered::Caret(caret)), Of::SelectionEnd) => caret.selection_end,
            (Some(Gathered::ReadText(text)), Of::ChunkStart) => text.first.start,
            (Some(Gathered::ReadText(text)), Of::ChunkEnd) => text.end,
            (Some(Gathered::Visible(visible)), Of::VisibleStart) => visible.start,
            (Some(Gathered::Visible(visible)), Of::VisibleEnd) => visible.end,
            (Some(Gathered::Move(moved)), Of::Moved) => moved.to,
            (read, of) => unreachable!("a plan names {of:?} of step {step}, which reads {read:?}"),
        },
    }
}

/// `Text::at`: `range` collapsed at `end`, on a copy.
fn at(b: &mut Builder, cx: Cx, range: Range, end: End) -> Range {
    let other = match end {
        End::Start => End::Finish,
        End::Finish => End::Start,
    };
    let copy = b.text_range_clone(range);
    b.text_range_move_endpoint_by_range(copy, cx.endpoint(other), range, cx.endpoint(end));
    copy
}

/// `Text::edge`.
fn edge(b: &mut Builder, cx: Cx, end: End) -> Range {
    let document = b.text_pattern_get_document_range(cx.pattern);
    at(b, cx, document, end)
}

/// `Text::order`: above zero when `one` is after `other`.
fn order(b: &mut Builder, cx: Cx, one: Range, other: Range) -> Number {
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
fn between_ends(b: &mut Builder, cx: Cx, ranges: &[Range], done: &[Step], ends: Ends) -> Range {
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
fn moved(b: &mut Builder, cx: Cx, from: Range, movement: Movement) -> (Range, Number) {
    let Movement { unit: by, count } = movement;
    let Some(by) = verbatim_reader_rules_rewrite::execute::text_range_unit(by) else {
        // The document: its start or end, and one unit unless the point
        // was there already.
        debug_assert_eq!(
            by,
            TextUnit::Document,
            "a plan moves by a unit UI Automation has"
        );
        let to = edge(b, cx, if count < 0 { End::Start } else { End::Finish });
        let went = b.new_int(count.signum());
        if count != 0 {
            let past = order(b, cx, from, to);
            let there = b.equal(past, cx.zero);
            b.if_(there, |b| b.set(went, cx.zero));
        }
        return (to, went);
    };
    let by = unit(b, by);
    let expanded = b.text_range_clone(from);
    b.text_range_expand_to_enclosing_unit(expanded, by);
    let start = at(b, cx, expanded, End::Start);
    let to = b.text_range_clone(start);
    let count = b.int(count);
    let went = b.text_range_move(to, by, count);
    (to, went)
}

/// `Text::unit_at`.
fn unit_at(b: &mut Builder, cx: Cx, point: Range, by: RangeUnit) -> UnitRegisters {
    let by = unit(b, by);
    let range = b.text_range_clone(point);
    b.text_range_expand_to_enclosing_unit(range, by);
    let start = at(b, cx, range, End::Start);
    let before = b.text_range_clone(start);
    b.text_range_move_endpoint_by_range(before, cx.end, point, cx.start);
    let limit = most(b, MAX_CHUNK_BYTES);
    let before = b.text_range_get_text(before, limit);
    let mut found = unit_of(b, start, range);
    found.before = Some(b.add_to_results(before));
    found
}

/// `Text::unit_of`.
fn unit_of(b: &mut Builder, start: Range, range: Range) -> UnitRegisters {
    let limit = most(b, MAX_CHUNK_BYTES + 1);
    let text = b.text_range_get_text(range, limit);
    let culture = b.int(uia::CULTURE);
    let culture = b.text_range_get_attribute_value(range, culture);
    UnitRegisters {
        start: b.add_to_results(start),
        range: b.add_to_results(range),
        text: b.add_to_results(text),
        before: None,
        culture: b.add_to_results(culture),
    }
}

/// `Text::char_offset`'s read: the text before a point, all of it.
fn before(b: &mut Builder, cx: Cx, point: Range) -> Text {
    let start = edge(b, cx, End::Start);
    let before = between(b, cx, start, point);
    let all = b.int(-1);
    let text = b.text_range_get_text(before, all);
    b.add_to_results(text)
}

/// `Segment::caret` with `Text::selected`.
fn caret(b: &mut Builder, cx: Cx, char_offset: bool) -> CaretRegisters {
    let has = b.new_bool(false);
    let has = b.add_to_results(has);
    let ranges = b.text_pattern_get_selection(cx.pattern);
    let size = b.array_size(ranges);
    let none = b.uint(0);
    let some = b.not_equal(size, none);
    if_then(b, some, |b| {
        let yes = b.bool(true);
        b.set(has, yes);
        let range = b.array_get_at(ranges, none).assume::<kind::TextRange>();
        let past = b.text_range_compare_endpoints(range, cx.end, range, cx.start);
        let empty = b.equal(past, cx.zero);
        let caret = at(b, cx, range, End::Start);
        let before = char_offset.then(|| before(b, cx, caret));
        let selection_end = b.new_null().assume::<kind::TextRange>();
        b.set(selection_end, caret);
        let end = b.new_null().assume::<kind::TextRange>();
        let from_top = b.new_int(0);
        let selected = b.not(empty);
        b.if_(selected, |b| {
            let top = edge(b, cx, End::Start);
            let order = order(b, cx, caret, top);
            b.set(from_top, order);
            let finish = at(b, cx, range, End::Finish);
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
    let end = at(b, cx, first.range, End::Finish);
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

/// `Text::units`, every one of `count` read, so that the reader cuts them
/// where reading ahead would have stopped: the first always, and each
/// later one while the one before had a next. The first, and those after
/// it.
fn units(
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
        let next = if_then(b, going, |b| {
            let movement = Movement {
                unit: unit_of_range(by),
                count: 1,
            };
            let (to, went) = moved(b, cx, last_start, movement);
            let stopped = b.equal(went, cx.zero);
            if_else_then(
                b,
                stopped,
                |b| {
                    let yes = b.bool(true);
                    b.set(no_next, yes);
                    let no = b.bool(false);
                    b.set(going, no);
                },
                |b| {
                    let next = unit_at(b, cx, to, by);
                    let yes = b.bool(true);
                    b.set(next_found, yes);
                    next
                },
            )
        });
        found.push(next_found);
        ended.push(no_next);
        rest.push(next);
    }
    (first, rest)
}

/// The model's unit a range unit is.
const fn unit_of_range(unit: RangeUnit) -> TextUnit {
    match unit {
        RangeUnit::Character => TextUnit::Character,
        RangeUnit::Word => TextUnit::Word,
        RangeUnit::Line => TextUnit::Line,
        RangeUnit::Paragraph => TextUnit::Paragraph,
        RangeUnit::Page => TextUnit::Page,
        RangeUnit::Document => TextUnit::Document,
    }
}

/// `Text::span`: the unit, and how far its end moved.
fn span(
    b: &mut Builder,
    cx: Cx,
    point: Range,
    by: TextUnit,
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
        let finish = edge(b, cx, End::Finish);
        b.set(end, finish);
    });
    let range = between(b, cx, point, end);
    (unit_of(b, point, range), b.add_to_results(went))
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
    let top = edge(b, cx, End::Start);
    let start = at(b, cx, range, End::Start);
    let end = at(b, cx, range, End::Finish);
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
