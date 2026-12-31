//! The program that reads one range of a text with its controls and formatting:
//! the walk the readers make by calls (`verbatim-reader-rules`,
//! `execute/formatted/walk.rs` and `stretch.rs`), as one loop with a stack of
//! its own (`books/dev/src/explanation/design/text-with-formatting.md`, "The remote
//! program").
//!
//! It charges itself for what each pass executes, and stops before one that
//! could take the program past the instructions it is lent. It then answers the
//! state of its loop: each range whose children it was reading, with the next
//! child, and how far the text is read. Another run takes that state up, so that
//! any number of runs make the list that one would: nothing is found again from
//! a place in the text, which does not tell the controls around it from those
//! that the read passed by.
//!
//! An element is known by its runtime id as text, which a map finds among the
//! controls open in one instruction, however many there are.

use verbatim_uia_rops::{Builder, Comparison, NavigationDirection, Reg, TypeTest, kind};
use verbatim_windows_calls::api::program::{Fields, FieldsFrom, FieldsPlace, Spot};
use verbatim_windows_calls::api::uia::UiaAttributeId;
use windows::Win32::UI::Accessibility::{
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character,
    TextUnit_Format, TextUnit_Word, UIA_AnnotationTypesAttributeId, UIA_RuntimeIdPropertyId,
};

use super::cost;
use super::elements::{self, Elements};
use super::pieces::{
    EARLIER, EMPTY, END, LATER, LEAF, NO_ROOM, NO_RUNTIME_ID, RUN, START, TOO_DEEP, WHOLE,
};
pub use super::pieces::{end, piece};

mod stretch;

type Range = Reg<kind::TextRange>;
type Element = Reg<kind::Element>;
type Flag = Reg<kind::Bool>;
type Number = Reg<kind::Int>;
type Count = Reg<kind::Uint>;
type List = Reg<kind::Array>;
/// An element's runtime id as text.
type Key = Reg<kind::Str>;

/// The units a stretch of mixed formatting is split by, in turn.
const UNITS: [i32; 3] = [TextUnit_Format.0, TextUnit_Word.0, TextUnit_Character.0];

/// The attribute whose value for a whole may be a part's alone.
const ANNOTATION_TYPES: UiaAttributeId = UiaAttributeId(UIA_AnnotationTypesAttributeId.0);

/// The registers the answer is read from.
#[derive(Clone, Copy, Debug)]
pub struct Registers {
    /// How the read ended, whose codes [`end`] knows.
    pub ended: Number,
    /// What is left of the instructions the program was lent, as it is charged.
    pub left: Number,
    /// What was read, in reading order, each an integer above.
    pub pieces: List,
    /// The controls' elements, null for one that has gone.
    pub elements: List,
    /// What each lacks, as [`elements::answered`] takes it.
    pub lacks: List,
    /// Whether the document of each one's text is read-only, null where that is
    /// not asked, or the code its read failed with.
    pub read_only: List,
    /// The name of the item selected in each, as [`Elements::name_selected`] adds it.
    pub selected: List,
    /// The runs' texts.
    pub texts: List,
    /// The runs' formatting: a list with each attribute's value, null for one
    /// that has none or several, or the code its read failed with.
    pub formats: List,
    /// Where another run goes on, when there was no room: a range whose end is
    /// where the text is read to.
    pub reached: Range,
    /// Each range whose children were being read, outermost first: a list of it,
    /// the place of its next child and how many it has.
    pub frames: List,
}

/// The state of the walk, each a register that changes.
struct Walk<'a> {
    asked: &'a Fields,
    out: Registers,
    start: Number,
    end: Number,
    zero: Number,
    null: Reg<kind::Any>,
    pattern: Reg<kind::TextPattern>,
    elements: Elements,
    /// The keys of the text's element and of the controls open.
    open: Reg<kind::StringMap>,
    stopped: Flag,
    /// Whether the unit's text has one formatting, and it, as a run's.
    alike: Flag,
    whole: Reg<kind::Any>,
    /// Where a split that stopped had got to, as [`Registers::reached`].
    at: Range,
}

/// What a read of the attributes of a range costs at most, with its run of text.
fn text_cost(asked: &Fields) -> i32 {
    let attributes = i32::try_from(asked.attributes.len()).unwrap_or(i32::MAX);
    let annotated = i32::from(asked.attributes.contains(&ANNOTATION_TYPES));
    cost::TEXT
        .saturating_add(attributes.saturating_mul(cost::ATTRIBUTE))
        .saturating_add(annotated.saturating_mul(cost::ANNOTATED))
}

/// What a read is charged outside its loops.
fn once(asked: &Fields) -> i32 {
    let count = |many: usize| i32::try_from(many).unwrap_or(i32::MAX);
    let mut most = (cost::ONCE + cost::LAST)
        .saturating_add(elements::once(&asked.properties))
        // The unit's one formatting.
        .saturating_add(text_cost(asked));
    if let FieldsFrom::Stopped(place) = &asked.from {
        most = most
            .saturating_add(count(place.frames.len()).saturating_mul(cost::RESUMED + cost::LAST));
        for id in &place.open {
            most = most.saturating_add(cost::OPEN);
            most = most.saturating_add(count(id.len()).saturating_mul(2));
        }
    }
    most
}

/// The least a program is lent, with which it takes no more than that.
#[must_use]
pub fn least(asked: &Fields) -> i32 {
    once(asked)
        .saturating_add(elements::each(&asked.properties))
        .saturating_add(cost::ABOVE + cost::ALONE)
}

/// Emits the read of a range, or of what the run before left of it, in the text
/// of `root`, each point's range as `at` finds it, for at most the instructions
/// it is lent, which are the [`least`] or more.
pub fn walk(
    b: &mut Builder,
    (root, pattern): (Element, Reg<kind::TextPattern>),
    mut at: impl FnMut(&mut Builder, Spot) -> Range,
    asked: &Fields,
) -> Registers {
    let lent = i32::try_from(asked.lent).unwrap_or(i32::MAX);
    let from = match &asked.from {
        FieldsFrom::Start(spot) => at(b, *spot),
        FieldsFrom::Stopped(place) => at(b, place.reached),
    };
    let ended = b.new_int(WHOLE);
    let budget = b.new_int(lent);
    let [
        pieces,
        elements,
        lacks,
        read_only,
        selected,
        texts,
        formats,
        frames,
    ] = [(); 8].map(|()| b.new_array());
    let start = b.int(TextPatternRangeEndpoint_Start.0);
    let end = b.int(TextPatternRangeEndpoint_End.0);
    let reached = b.text_range_clone(from);
    if let FieldsFrom::Start(_) = &asked.from {
        b.text_range_move_endpoint_by_range(reached, end, from, start);
    }
    let out = Registers {
        ended: b.add_to_results(ended),
        left: b.add_to_results(budget),
        pieces: b.add_to_results(pieces),
        elements: b.add_to_results(elements),
        lacks: b.add_to_results(lacks),
        read_only: b.add_to_results(read_only),
        selected: b.add_to_results(selected),
        texts: b.add_to_results(texts),
        formats: b.add_to_results(formats),
        reached: b.add_to_results(reached),
        frames: b.add_to_results(frames),
    };
    let walk = Walk {
        asked,
        out,
        start,
        end,
        zero: b.int(0),
        null: b.new_null(),
        pattern,
        elements: Elements::new(b, &asked.properties),
        open: b.new_string_map(),
        stopped: b.new_bool(false),
        alike: b.new_bool(false),
        whole: b.new_null(),
        at: b.text_range_clone(reached),
    };
    walk.charge(b, once(asked));
    walk.check_keys(b);
    let key = walk.key(b, root);
    walk.set_open(b, key);
    let stack = b.new_array();
    let going = b.new_bool(true);
    let frame = match &asked.from {
        FieldsFrom::Start(_) => walk.begin(b, from, key, going),
        FieldsFrom::Stopped(place) => {
            let ranges: Vec<_> = place
                .frames
                .iter()
                .map(|frame| at(b, frame.range))
                .collect();
            walk.resume(b, place, &ranges, stack)
        }
    };
    walk.read(b, frame, stack, going);
    walk.elements.read_again(b, elements, lacks, read_only);
    (walk.elements).name_selected(b, elements, selected, out.left);
    out
}

/// What is directly in a range.
struct Inside {
    children: List,
    /// Whether its text is read with no child: it has none, it is its own only
    /// child, or its children cannot be read, whose code is `failed`.
    leaf: Flag,
    itself: Flag,
    failed: Number,
}

/// The range whose children are being read.
#[derive(Clone, Copy)]
struct Frame {
    range: Range,
    children: List,
    next: Count,
    /// A range that starts at or before this one's end, by which most children
    /// are found to end in it ([`Walk::place`]).
    last: Range,
    /// Where the read has got to: this range's end.
    reached: Range,
    /// Its control's key, none for the outermost.
    key: Key,
}

/// A child, cut to what is left of the frame it is in.
#[derive(Clone, Copy)]
struct Placed {
    element: Element,
    key: Key,
    range: Range,
    /// The piece it starts with, but for whether it is a leaf.
    starts: Number,
    /// Above zero when text is before it.
    from: Number,
    /// Above zero when it ends after the frame it is in.
    over: Number,
}

/// Sets `into`, an empty list, to the elements in `range`'s text. Null leaves it
/// empty: WPF answers null where a text has none (dotnet/wpf,
/// `TextRangeAdaptor.cs`, `TextRangeGetChildren`), though an empty collection is
/// what Microsoft documents (`ITextRangeProvider::GetChildren`).
fn list_children(b: &mut Builder, range: Range, into: List) {
    let found = b.text_range_get_children(range);
    let any = b.is(TypeTest::Array, found);
    b.if_(any, |b| b.set(into, found));
}

impl Walk<'_> {
    fn charge(&self, b: &mut Builder, instructions: i32) {
        let cost = b.int(instructions);
        b.subtract_assign(self.out.left, cost);
    }

    /// What a control costs at most: `most`, with what is told of its element.
    fn control(&self, most: i32) -> i32 {
        most.saturating_add(elements::each(&self.asked.properties))
    }

    /// Emits `body` where there is room for `most` instructions, and `stop` where
    /// there is not.
    fn with_room(
        &self,
        b: &mut Builder,
        most: i32,
        body: impl FnOnce(&mut Builder),
        stop: impl FnOnce(&mut Builder),
    ) {
        let most = b.int(most);
        let room = b.compare(self.out.left, most, Comparison::GreaterThan);
        b.if_else(room, body, stop);
    }

    /// Ends the read, `why` unless it had ended.
    fn stop(&self, b: &mut Builder, why: i32) {
        let on = b.not(self.stopped);
        b.if_(on, |b| {
            let (yes, why) = (b.bool(true), b.int(why));
            b.set(self.stopped, yes);
            b.set(self.out.ended, why);
        });
    }

    /// What a run of text costs at most, before a split of it.
    fn text_cost(&self) -> i32 {
        text_cost(self.asked)
    }

    /// Room for a step of a split, which any room asked for after a split is
    /// at least: so none is left after a split that stopped.
    fn piece_room(&self) -> i32 {
        self.text_cost()
            .saturating_add(cost::PIECE + cost::PIECE + cost::PIECE + cost::FRAME + cost::LAST)
    }

    /// An element's key. One with no runtime id has none, which stops the run:
    /// the calls compare such elements in another way.
    fn key(&self, b: &mut Builder, element: Element) -> Key {
        let id = b.property_or_default(element, UIA_RuntimeIdPropertyId.0);
        let is_id = b.is(TypeTest::Array, id);
        let none = b.not(is_id);
        b.if_(none, |b| self.stop(b, NO_RUNTIME_ID));
        b.stringify(id)
    }

    /// Stops a run where a list's text does not tell its items, on which the
    /// keys rest. No Windows was seen to do so; the calls read the text there.
    fn check_keys(&self, b: &mut Builder) {
        let [one, other] = [1, 2].map(|item| {
            let list = b.new_array();
            let item = b.int(item);
            b.array_append(list, item);
            b.stringify(list)
        });
        let blind = b.equal(one, other);
        b.if_(blind, |b| self.stop(b, NO_RUNTIME_ID));
    }

    fn set_open(&self, b: &mut Builder, key: Key) {
        let yes = b.bool(true);
        b.map_insert(self.open, key, yes);
    }

    /// Emits what the run before left taken up: the controls open, and the ranges
    /// it was reading, each with its children asked again. Answers the innermost.
    fn resume(
        &self,
        b: &mut Builder,
        place: &FieldsPlace<Spot>,
        ranges: &[Range],
        stack: List,
    ) -> Frame {
        let mut keys = Vec::with_capacity(place.open.len());
        for id in &place.open {
            let numbers = b.new_array();
            for number in id {
                let number = b.int(*number);
                b.array_append(numbers, number);
            }
            let key = b.stringify(numbers);
            self.set_open(b, key);
            keys.push(key);
        }
        // The outermost is the unit's, and each other a control's.
        let mut inner = keys.split_off(keys.len().saturating_sub(ranges.len().saturating_sub(1)));
        inner.insert(0, b.new_string(""));
        let frame = Frame {
            range: b.new_null().assume(),
            children: b.new_array(),
            next: b.new_uint(0),
            last: b.new_null().assume(),
            reached: b.text_range_clone(self.out.reached),
            key: b.new_string(""),
        };
        if let Some(unit) = ranges.first() {
            self.format_of_all(b, *unit);
        }
        let kept = place.frames.iter().zip(ranges).zip(inner);
        for (depth, ((was, range), key)) in kept.enumerate() {
            if depth > 0 {
                self.push(b, frame, stack);
            }
            let children = b.new_array();
            list_children(b, *range, children);
            let size = b.array_size(children);
            let before = b.uint(was.size);
            let other = b.not_equal(size, before);
            // Another list, in which a place says nothing.
            b.if_(other, |b| self.stop(b, NO_ROOM));
            let next = b.new_uint(was.next);
            b.set(frame.range, *range);
            b.set(frame.children, children);
            b.set(frame.next, next);
            self.set_last(b, frame);
            b.set(frame.key, key);
        }
        frame
    }

    /// Notes the range whose children are being read as one to go on with.
    fn save(&self, b: &mut Builder, frame: Frame) {
        let place = b.new_array();
        b.array_append(place, frame.range);
        b.array_append(place, frame.next);
        let size = b.array_size(frame.children);
        b.array_append(place, size);
        b.array_append(self.out.frames, place);
    }

    fn push(&self, b: &mut Builder, frame: Frame, stack: List) {
        self.save(b, frame);
        let kept = b.new_array();
        b.array_append(kept, frame.children);
        b.array_append(kept, frame.key);
        b.array_append(kept, frame.last);
        b.array_append(stack, kept);
    }

    /// Finds the last of `frame`: the range of its last child, unless that starts
    /// past its end, and else its own.
    fn set_last(&self, b: &mut Builder, frame: Frame) {
        b.set(frame.last, frame.range);
        let (one, few) = (b.uint(1), b.uint(2));
        let size = b.array_size(frame.children);
        let many = b.compare(size, few, Comparison::GreaterThan);
        b.if_(many, |b| {
            b.try_catch(
                |b| {
                    let place = b.subtract(size, one);
                    let last = b.array_get_at(frame.children, place).assume();
                    let last = b.text_pattern_range_from_child(self.pattern, last);
                    let order =
                        b.text_range_compare_endpoints(last, self.start, frame.range, self.end);
                    let within = b.compare(order, self.zero, Comparison::LessThanOrEqual);
                    b.if_(within, |b| b.set(frame.last, last));
                },
                |_, _| {},
            );
        });
    }

    fn inside(&self, b: &mut Builder, range: Range, key: Key) -> Inside {
        let children = b.new_array();
        let failed = b.new_int(0);
        b.try_catch(
            |b| list_children(b, range, children),
            |b, status| b.set(failed, status),
        );
        let size = b.array_size(children);
        let (none, one) = (b.uint(0), b.uint(1));
        let leaf = b.equal(size, none);
        let itself = b.new_bool(false);
        let alone = b.equal(size, one);
        b.if_(alone, |b| {
            self.charge(b, cost::ALONE);
            let only = b.array_get_at(children, none).assume::<kind::Element>();
            b.try_catch(
                |b| {
                    let own = self.key(b, only);
                    let same = b.equal(own, key);
                    b.set(itself, same);
                },
                |_, _| {},
            );
            b.or_assign(leaf, itself);
        });
        Inside {
            children,
            leaf,
            itself,
            failed,
        }
    }

    /// A control starts, `code` its piece but for whether it is a leaf.
    fn start_control(
        &self,
        b: &mut Builder,
        (element, key): (Element, Key),
        code: Number,
        leaf: Flag,
    ) {
        b.if_(leaf, |b| {
            let leaf = b.int(LEAF);
            b.add_assign(code, leaf);
        });
        b.array_append(self.out.pieces, code);
        b.array_append(self.out.elements, element);
        self.set_open(b, key);
    }

    /// The innermost control is closed.
    fn end_control(&self, b: &mut Builder, key: Key) {
        let end = b.int(END);
        b.array_append(self.out.pieces, end);
        let _ = b.map_remove(self.open, key);
    }

    /// Emits the walk up from `range`: the controls around it, innermost first,
    /// each a list of its element, its key and the piece it starts with. As by calls,
    /// one that ends before the text's own element leaves its last control out.
    fn above(&self, b: &mut Builder, range: Range, root: Key) -> List {
        let above = b.new_array();
        let met = b.new_bool(false);
        let (yes, no) = (b.bool(true), b.bool(false));
        b.try_catch(
            |b| {
                let next = b.text_range_get_enclosing_element(range);
                let going = b.new_bool(true);
                b.while_(
                    |b| {
                        let none = b.is_null(next);
                        let some = b.not(none);
                        b.and(going, some)
                    },
                    |b| {
                        self.charge(b, self.control(cost::ABOVE));
                        let key = self.key(b, next);
                        let is_root = b.equal(key, root);
                        b.if_else(
                            is_root,
                            |b| {
                                b.set(met, yes);
                                b.set(going, no);
                            },
                            |b| {
                                self.around(b, range, (next, key), above);
                                // A faulty tree goes round until there is no
                                // room.
                                b.set(going, no);
                                self.with_room(
                                    b,
                                    self.control(cost::ABOVE + cost::ALONE),
                                    |b| b.set(going, yes),
                                    |b| self.stop(b, TOO_DEEP),
                                );
                                let parent = b.navigate(next, NavigationDirection::Parent);
                                b.set(next, parent);
                            },
                        );
                    },
                );
            },
            |_, _| {},
        );
        let count = b.array_size(above);
        let (none, one) = (b.uint(0), b.uint(1));
        let some = b.not_equal(count, none);
        let unmet = b.not(met);
        let drop = b.and(some, unmet);
        b.if_(drop, |b| {
            let last = b.subtract(count, one);
            let _ = b.array_remove_at(above, last);
        });
        above
    }

    /// Adds to `above` a control around `range`, with how it cuts it.
    fn around(&self, b: &mut Builder, range: Range, (next, key): (Element, Key), above: List) {
        self.elements.fill(b, next);
        let outer = b.text_pattern_range_from_child(self.pattern, next);
        let starts = b.text_range_compare_endpoints(range, self.start, outer, self.start);
        let ends = b.text_range_compare_endpoints(range, self.end, outer, self.end);
        let code = b.new_int(START);
        let earlier = b.compare(starts, self.zero, Comparison::GreaterThan);
        b.if_(earlier, |b| {
            let earlier = b.int(EARLIER);
            b.add_assign(code, earlier);
        });
        let short = b.compare(ends, self.zero, Comparison::LessThan);
        // A range past its control's end by as much as its start is a
        // provider's fault.
        let alike = b.equal(starts, ends);
        let past = b.compare(ends, self.zero, Comparison::GreaterThan);
        let faulty = b.and(alike, past);
        let later = b.or(short, faulty);
        b.if_(later, |b| {
            let later = b.int(LATER);
            b.add_assign(code, later);
        });
        let control = b.new_array();
        b.array_append(control, next);
        b.array_append(control, key);
        b.array_append(control, code);
        b.array_append(above, control);
    }

    /// Emits the start of the controls around `range`, and the read of its text
    /// where it has no child. Answers it as the outermost range to read.
    fn begin(&self, b: &mut Builder, range: Range, root: Key, going: Flag) -> Frame {
        let above = self.above(b, range, root);
        let first = self.inside(b, range, root);
        let (none, one) = (b.uint(0), b.uint(1));
        let at = b.new_uint(0);
        let count = b.array_size(above);
        b.set(at, count);
        b.while_(
            |b| b.compare(at, none, Comparison::GreaterThan),
            |b| {
                let before = b.subtract(at, one);
                b.set(at, before);
                let control = b.array_get_at(above, at).assume();
                let innermost = b.equal(at, none);
                let leaf = b.and(innermost, first.itself);
                let (element, key, code) = (
                    b.array_get_at(control, none).assume(),
                    b.array_get_at(control, one).assume(),
                    b.uint(2),
                );
                let code = b.array_get_at(control, code).assume();
                self.start_control(b, (element, key), code, leaf);
            },
        );
        let frame = Frame {
            range: b.text_range_clone(range),
            children: first.children,
            next: b.new_uint(0),
            last: b.text_range_clone(range),
            reached: b.text_range_clone(self.out.reached),
            key: b.new_string(""),
        };
        b.if_else(
            first.leaf,
            |b| {
                let no = b.bool(false);
                b.set(going, no);
                self.with_room(
                    b,
                    self.text_cost(),
                    |b| self.leaf(b, range, first.failed),
                    |b| self.stop(b, NO_ROOM),
                );
                b.set(frame.reached, self.at);
            },
            |b| {
                self.format_of_all(b, range);
                self.set_last(b, frame);
            },
        );
        frame
    }

    /// Emits the read of `frame` and what is in it, to its end or to where there
    /// is no more room.
    fn read(&self, b: &mut Builder, frame: Frame, stack: List, going: Flag) {
        let child = cost::CHILD + cost::NEW + cost::PLACED + cost::REST;
        b.while_(
            |b| {
                let on = b.not(self.stopped);
                b.and(going, on)
            },
            |b| {
                self.with_room(
                    b,
                    self.text_cost().saturating_add(child),
                    |b| {
                        let size = b.array_size(frame.children);
                        let more = b.compare(frame.next, size, Comparison::LessThan);
                        b.if_else(
                            more,
                            |b| self.child(b, frame, stack),
                            |b| self.rest(b, frame, stack, going),
                        );
                    },
                    |b| self.stop(b, NO_ROOM),
                );
            },
        );
        b.if_(self.stopped, |b| {
            self.save(b, frame);
            b.set(self.out.reached, frame.reached);
        });
    }

    /// Emits the next child of `frame`: skipped, or cut to what is left of the
    /// frame and read, after the text before it.
    fn child(&self, b: &mut Builder, frame: Frame, stack: List) {
        self.charge(b, cost::CHILD);
        let (one, yes) = (b.uint(1), b.bool(true));
        let element = b.array_get_at(frame.children, frame.next).assume();
        b.add_assign(frame.next, one);
        let within = b.new_bool(false);
        let mut child = None;
        b.try_catch(
            |b| {
                let key = self.key(b, element);
                let open = b.map_has_key(self.open, key);
                let new = b.not(open);
                b.if_(new, |b| {
                    self.charge(b, cost::NEW);
                    let placed = self.place(b, frame, (element, key));
                    child = Some(placed.0);
                    b.if_(placed.1, |b| {
                        self.charge(b, cost::PLACED);
                        self.cut(b, frame, placed.0);
                        b.set(within, yes);
                    });
                });
            },
            |_, _| {},
        );
        let Some(child) = child else {
            return;
        };
        b.if_(within, |b| {
            let text = b.compare(child.from, self.zero, Comparison::GreaterThan);
            b.if_(text, |b| {
                let between = b.text_range_clone(frame.reached);
                b.text_range_move_endpoint_by_range(between, self.start, frame.reached, self.end);
                b.text_range_move_endpoint_by_range(between, self.end, child.range, self.start);
                self.formatted(b, between, &UNITS);
                self.got_to(b, frame, between);
            });
            let most = self
                .control(cost::ENTER + cost::ALONE + cost::FRAME + cost::LAST)
                .saturating_add(self.text_cost())
                .max(self.piece_room());
            self.with_room(
                b,
                most,
                |b| self.enter(b, frame, stack, child),
                |b| {
                    // It is the next run's.
                    let one = b.uint(1);
                    b.subtract_assign(frame.next, one);
                    self.stop(b, NO_ROOM);
                },
            );
        });
    }

    /// Notes that `frame` is read to the end of `read`, or to where its split
    /// stopped.
    fn got_to(&self, b: &mut Builder, frame: Frame, read: Range) {
        b.if_else(
            self.stopped,
            |b| b.set(frame.reached, self.at),
            |b| b.set(frame.reached, read),
        );
    }

    /// Emits the range of a child, and whether it is in `frame` at all. One that
    /// starts at or past the frame's end is the last looked at, as in NVDA
    /// (`NVDAObjects/UIA/__init__.py` 924 to 934). One that ends before a place
    /// that is not past the frame's end is not past it either. That place is the
    /// start of the last child, since a browser takes ten times as long to compare
    /// the end of a long line (Claude, 2026-12-25).
    fn place(
        &self,
        b: &mut Builder,
        frame: Frame,
        (element, key): (Element, Key),
    ) -> (Placed, Flag) {
        let range = b.text_pattern_range_from_child(self.pattern, element);
        let from = b.text_range_compare_endpoints(range, self.start, frame.reached, self.end);
        // One after what is read is after the frame's start.
        let within = b.compare(from, self.zero, Comparison::GreaterThan);
        let unsure = b.not(within);
        b.if_(unsure, |b| {
            let order = b.text_range_compare_endpoints(range, self.end, frame.range, self.start);
            let after_start = b.compare(order, self.zero, Comparison::GreaterThan);
            b.set(within, after_start);
        });
        let over = b.new_int(0);
        let order = b.text_range_compare_endpoints(range, self.end, frame.last, self.start);
        let far = b.compare(order, self.zero, Comparison::GreaterThanOrEqual);
        b.if_(far, |b| {
            let past = b.text_range_compare_endpoints(range, self.start, frame.range, self.end);
            let is_past = b.compare(past, self.zero, Comparison::GreaterThanOrEqual);
            b.if_(is_past, |b| {
                b.if_(within, |b| {
                    let size = b.array_size(frame.children);
                    b.set(frame.next, size);
                });
                let no = b.bool(false);
                b.set(within, no);
            });
            let order = b.text_range_compare_endpoints(range, self.end, frame.range, self.end);
            b.set(over, order);
        });
        let child = Placed {
            element,
            key,
            range,
            starts: b.new_int(START),
            from,
            over,
        };
        (child, within)
    }

    /// Cuts a child to what is left of `frame`, and fills its cache.
    fn cut(&self, b: &mut Builder, frame: Frame, child: Placed) {
        let (start, end, range) = (self.start, self.end, child.range);
        let is_over = b.compare(child.over, self.zero, Comparison::GreaterThan);
        b.if_(is_over, |b| {
            let later = b.int(LATER);
            b.add_assign(child.starts, later);
            b.text_range_move_endpoint_by_range(range, end, frame.range, end);
        });
        let is_early = b.compare(child.from, self.zero, Comparison::LessThan);
        b.if_(is_early, |b| {
            let earlier = b.int(EARLIER);
            b.add_assign(child.starts, earlier);
            b.text_range_move_endpoint_by_range(range, start, frame.reached, end);
        });
        let order = b.text_range_compare_endpoints(range, start, range, end);
        let empty = b.compare(order, self.zero, Comparison::GreaterThanOrEqual);
        b.if_(empty, |b| {
            let empty = b.int(EMPTY);
            b.add_assign(child.starts, empty);
        });
        self.elements.fill(b, child.element);
    }

    /// Emits a child placed: read as a leaf, or gone into as a new frame, as is a
    /// leaf whose split stopped.
    fn enter(&self, b: &mut Builder, frame: Frame, stack: List, child: Placed) {
        self.charge(b, self.control(cost::ENTER));
        let range = child.range;
        b.set(frame.reached, range);
        let inside = self.inside(b, range, child.key);
        self.start_control(b, (child.element, child.key), child.starts, inside.itself);
        let goes_in = b.not(inside.leaf);
        b.if_(inside.leaf, |b| {
            self.leaf(b, range, inside.failed);
            b.if_else(
                self.stopped,
                |b| {
                    let yes = b.bool(true);
                    b.set(goes_in, yes);
                },
                |b| self.end_control(b, child.key),
            );
        });
        b.if_(goes_in, |b| {
            self.charge(b, cost::FRAME + cost::LAST);
            self.push(b, frame, stack);
            b.set(frame.range, range);
            b.set(frame.children, inside.children);
            let first = b.new_uint(0);
            b.set(frame.next, first);
            self.set_last(b, frame);
            let start = b.text_range_clone(range);
            b.text_range_move_endpoint_by_range(start, self.end, range, self.start);
            self.got_to(b, frame, start);
            b.set(frame.key, child.key);
        });
    }

    /// Emits the text past the last child of `frame`, its control's end, and the
    /// frame it is in taken up again, or the end of the read.
    fn rest(&self, b: &mut Builder, frame: Frame, stack: List, going: Flag) {
        self.charge(b, cost::REST);
        let order = b.text_range_compare_endpoints(frame.reached, self.end, frame.range, self.end);
        let left = b.compare(order, self.zero, Comparison::LessThan);
        b.if_(left, |b| {
            let rest = b.text_range_clone(frame.range);
            b.text_range_move_endpoint_by_range(rest, self.start, frame.reached, self.end);
            self.formatted(b, rest, &UNITS);
            self.got_to(b, frame, rest);
        });
        let depth = b.array_size(stack);
        let none = b.uint(0);
        let outermost = b.equal(depth, none);
        let no = b.bool(false);
        // A split that stopped leaves the end of its control to the next run.
        let ends = b.not(self.stopped);
        b.if_(ends, |b| {
            b.if_else(
                outermost,
                |b| b.set(going, no),
                |b| {
                    let one = b.uint(1);
                    let last = b.subtract(depth, one);
                    let place = b.array_remove_at(self.out.frames, last).assume();
                    let kept = b.array_remove_at(stack, last).assume();
                    self.end_control(b, frame.key);
                    // What it is in is read to its end.
                    b.set(frame.reached, frame.range);
                    let range = b.array_get_at(place, none).assume();
                    b.set(frame.range, range);
                    let next = b.array_get_at(place, one).assume();
                    b.set(frame.next, next);
                    let children = b.array_get_at(kept, none).assume();
                    b.set(frame.children, children);
                    let key = b.array_get_at(kept, one).assume();
                    b.set(frame.key, key);
                    let two = b.uint(2);
                    let last = b.array_get_at(kept, two).assume();
                    b.set(frame.last, last);
                },
            );
        });
    }
}
