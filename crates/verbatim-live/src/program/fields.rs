//! The program that reads one range of a text with its controls and formatting:
//! the walk the readers make by calls (`verbatim-reader-rules-rewrite`,
//! `execute/formatted/walk.rs` and `stretch.rs`), as one loop with a stack of
//! its own (`docs/design/rewrite/text-with-formatting.md`, "The remote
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

use verbatim_model::MAX_CHUNK_BYTES;
use verbatim_uia_rops::{Builder, Comparison, NavigationDirection, Reg, TypeTest, kind};
use verbatim_windows_calls::api::program::{
    FieldPiece, Fields, FieldsEnd, FieldsFrom, FieldsPlace, Spot,
};
use windows::Win32::UI::Accessibility::{
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character,
    TextUnit_Format, TextUnit_Word, UIA_ControlTypePropertyId, UIA_RuntimeIdPropertyId,
};

type Range = Reg<kind::TextRange>;
type Element = Reg<kind::Element>;
type Flag = Reg<kind::Bool>;
type Number = Reg<kind::Int>;
type Count = Reg<kind::Uint>;
type List = Reg<kind::Array>;
/// An element's runtime id as text.
type Key = Reg<kind::Str>;

/// What a piece is: a run of text, whose text and format are the next of their
/// lists.
const RUN: i32 = 0;
/// The innermost control ends. Those around the range are not ended.
const END: i32 = 1;
/// A control starts, its element the next of the elements; [`EARLIER`],
/// [`LEAF`], [`EMPTY`] and [`LATER`] are added to it.
const START: i32 = 16;
/// It had started before the range.
const EARLIER: i32 = 1;
/// It has no child but itself.
const LEAF: i32 = 2;
/// Its range is empty.
const EMPTY: i32 = 4;
/// It goes on past the range.
const LATER: i32 = 8;

/// The range was read to its end.
const WHOLE: i32 = 0;
/// There was no room for more: another run can go on.
const NO_ROOM: i32 = 1;
/// A control gives no runtime id, by which the program knows one.
const NO_RUNTIME_ID: i32 = 2;
/// There was no room for the controls around the range.
const TOO_DEEP: i32 = 3;

/// What the code of an end says, none for one the program does not write.
#[must_use]
pub const fn end(code: i32) -> Option<FieldsEnd> {
    Some(match code {
        WHOLE => FieldsEnd::Whole,
        NO_ROOM => FieldsEnd::NoRoom,
        NO_RUNTIME_ID => FieldsEnd::NoRuntimeId,
        TOO_DEEP => FieldsEnd::TooDeep,
        _ => return None,
    })
}

/// What the code of a piece says, none for one the program does not write.
#[must_use]
pub fn piece(code: i32) -> Option<FieldPiece> {
    Some(match code {
        RUN => FieldPiece::Run,
        END => FieldPiece::End,
        _ => {
            let flags = code.checked_sub(START)?;
            if !(0..=EARLIER | LEAF | EMPTY | LATER).contains(&flags) {
                return None;
            }
            FieldPiece::Start {
                earlier: flags & EARLIER != 0,
                leaf: flags & LEAF != 0,
                empty: flags & EMPTY != 0,
                later: flags & LATER != 0,
            }
        }
    })
}

/// The units a stretch of mixed formatting is split by, in turn.
const UNITS: [i32; 3] = [TextUnit_Format.0, TextUnit_Word.0, TextUnit_Character.0];

/// What the parts of the program execute at most, which it is charged: the
/// matrix holds the sum charged to what a run is counted to execute.
mod cost {
    /// A control around the range, found and started.
    pub(super) const ABOVE: i32 = 63;
    /// The parts outside the loops, but for a property each in the request.
    pub(super) const ONCE: i32 = 125;
    /// A child met.
    pub(super) const CHILD: i32 = 25;
    /// One that is in none of those open.
    pub(super) const NEW: i32 = 10;
    /// One in the range, cut to it, with the text before it.
    pub(super) const PLACED: i32 = 35;
    /// A child gone into, left again, and read again at the end.
    pub(super) const ENTER: i32 = 52;
    /// The read of its one child's id.
    pub(super) const ALONE: i32 = 13;
    /// A child with children of its own, whose end comes later.
    pub(super) const FRAME: i32 = 36;
    /// The end of a range's children.
    pub(super) const REST: i32 = 26;
    /// A run of text, but for its attributes.
    pub(super) const TEXT: i32 = 32;
    /// One attribute of it.
    pub(super) const ATTRIBUTE: i32 = 9;
    /// A range taken up again from the run before.
    pub(super) const RESUMED: i32 = 28;
    /// A control open in it, but for each number of its runtime id.
    pub(super) const OPEN: i32 = 6;
    /// A step of a split to the next unit, with the end of the split.
    pub(super) const PIECE: i32 = 40;
}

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
    request: Reg<kind::CacheRequest>,
    /// The keys of the text's element and of the controls open.
    open: Reg<kind::StringMap>,
    stopped: Flag,
    /// Where a split that stopped had got to, as [`Registers::reached`].
    at: Range,
}

/// What a read is charged outside its loops.
fn once(asked: &Fields) -> i32 {
    let count = |many: usize| i32::try_from(many).unwrap_or(i32::MAX);
    let mut most = cost::ONCE.saturating_add(count(asked.properties.len()).saturating_mul(2));
    if let FieldsFrom::Stopped(place) = &asked.from {
        most = most.saturating_add(count(place.frames.len()).saturating_mul(cost::RESUMED));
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
    once(asked).saturating_add(cost::ABOVE + cost::ALONE)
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
    let [pieces, elements, texts, formats, frames] = [(); 5].map(|()| b.new_array());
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
        texts: b.add_to_results(texts),
        formats: b.add_to_results(formats),
        reached: b.add_to_results(reached),
        frames: b.add_to_results(frames),
    };
    let request = b.new_cache_request();
    for property in &asked.properties {
        b.cache_request_add_property(request, property.0);
    }
    let walk = Walk {
        asked,
        out,
        start,
        end,
        zero: b.int(0),
        null: b.new_null(),
        pattern,
        request,
        open: b.new_string_map(),
        stopped: b.new_bool(false),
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
    walk.finish(b);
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
}

impl Walk<'_> {
    fn charge(&self, b: &mut Builder, instructions: i32) {
        let cost = b.int(instructions);
        b.subtract_assign(self.out.left, cost);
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
        let attributes = i32::try_from(self.asked.attributes.len()).unwrap_or(i32::MAX);
        cost::TEXT.saturating_add(attributes.saturating_mul(cost::ATTRIBUTE))
    }

    /// Room for a step of a split, which any room asked for after a split is
    /// at least: so none is left after a split that stopped.
    fn piece_room(&self) -> i32 {
        self.text_cost()
            .saturating_add(cost::PIECE + cost::PIECE + cost::PIECE + cost::FRAME)
    }

    /// An element's key. One with no runtime id has none, which stops the run:
    /// the calls compare such elements in another way.
    fn key(&self, b: &mut Builder, element: Element) -> Key {
        let id = b.property(element, UIA_RuntimeIdPropertyId.0);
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
            reached: b.text_range_clone(self.out.reached),
            key: b.new_string(""),
        };
        let kept = place.frames.iter().zip(ranges).zip(inner);
        for (depth, ((was, range), key)) in kept.enumerate() {
            if depth > 0 {
                self.push(b, frame, stack);
            }
            let children = b.text_range_get_children(*range);
            let size = b.array_size(children);
            let before = b.uint(was.size);
            let other = b.not_equal(size, before);
            // Another list, in which a place says nothing.
            b.if_(other, |b| self.stop(b, NO_ROOM));
            let next = b.new_uint(was.next);
            b.set(frame.range, *range);
            b.set(frame.children, children);
            b.set(frame.next, next);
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
        b.array_append(stack, kept);
    }

    fn inside(&self, b: &mut Builder, range: Range, key: Key) -> Inside {
        let children = b.new_array();
        let failed = b.new_int(0);
        b.try_catch(
            |b| {
                let found = b.text_range_get_children(range);
                b.set(children, found);
            },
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
                        self.charge(b, cost::ABOVE);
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
                                    cost::ABOVE + cost::ALONE,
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
        b.populate_cache(next, self.request);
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
            reached: b.text_range_clone(self.out.reached),
            key: b.new_string(""),
        };
        b.if_(first.leaf, |b| {
            let no = b.bool(false);
            b.set(going, no);
            self.with_room(
                b,
                self.text_cost(),
                |b| self.leaf(b, range, first.failed),
                |b| self.stop(b, NO_ROOM),
            );
            b.set(frame.reached, self.at);
        });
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
                let between = b.text_range_clone(child.range);
                b.text_range_move_endpoint_by_range(between, self.start, frame.reached, self.end);
                b.text_range_move_endpoint_by_range(between, self.end, child.range, self.start);
                self.formatted(b, between, &UNITS);
                self.got_to(b, frame, between);
            });
            let most = (cost::ENTER + cost::ALONE + cost::FRAME)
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

    /// Emits the range of a child, and whether it is in `frame` at all.
    fn place(
        &self,
        b: &mut Builder,
        frame: Frame,
        (element, key): (Element, Key),
    ) -> (Placed, Flag) {
        let range = b.text_pattern_range_from_child(self.pattern, element);
        let before = b.text_range_compare_endpoints(range, self.end, frame.range, self.start);
        let past = b.text_range_compare_endpoints(range, self.start, frame.range, self.end);
        let after_start = b.compare(before, self.zero, Comparison::GreaterThan);
        let before_end = b.compare(past, self.zero, Comparison::LessThan);
        let within = b.and(after_start, before_end);
        let child = Placed {
            element,
            key,
            range,
            starts: b.new_int(START),
            from: b.new_int(0),
        };
        (child, within)
    }

    /// Cuts a child to what is left of `frame`, and fills its cache.
    fn cut(&self, b: &mut Builder, frame: Frame, child: Placed) {
        let (start, end, range) = (self.start, self.end, child.range);
        let over = b.text_range_compare_endpoints(range, end, frame.range, end);
        let is_over = b.compare(over, self.zero, Comparison::GreaterThan);
        b.if_(is_over, |b| {
            let later = b.int(LATER);
            b.add_assign(child.starts, later);
            b.text_range_move_endpoint_by_range(range, end, frame.range, end);
        });
        let from = b.text_range_compare_endpoints(range, start, frame.reached, end);
        b.set(child.from, from);
        let is_early = b.compare(from, self.zero, Comparison::LessThan);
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
        b.populate_cache(child.element, self.request);
    }

    /// Emits a child placed: read as a leaf, or gone into as a new frame, as is a
    /// leaf whose split stopped.
    fn enter(&self, b: &mut Builder, frame: Frame, stack: List, child: Placed) {
        self.charge(b, cost::ENTER);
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
            self.charge(b, cost::FRAME);
            self.push(b, frame, stack);
            b.set(frame.range, range);
            b.set(frame.children, inside.children);
            let first = b.new_uint(0);
            b.set(frame.next, first);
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
                },
            );
        });
    }

    /// Emits the text of a range with no child, whole, or split while its
    /// formatting is mixed; one whose children failed to be read, `failed` not
    /// zero, with that code for its formatting.
    fn leaf(&self, b: &mut Builder, range: Range, failed: Number) {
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

    /// One attempt at a run of text: its attributes, then the run or its split
    /// by the first of `units`.
    fn formatted(&self, b: &mut Builder, range: Range, units: &[i32]) {
        self.charge(b, self.text_cost());
        // The values, or the code their read failed with.
        let format = b.new_null();
        let mixed = b.new_bool(false);
        b.try_catch(
            |b| {
                let values = b.new_array();
                b.set(format.assume(), values);
                for attribute in &self.asked.attributes {
                    let attribute = b.int(attribute.0);
                    let value = b.text_range_get_attribute_value(range, attribute);
                    let several = b.is(TypeTest::MixedAttribute, value);
                    b.or_assign(mixed, several);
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
        match units.split_first() {
            Some((unit, further)) => b.if_else(
                mixed,
                |b| self.split(b, range, *unit, further),
                |b| self.run(b, range, format),
            ),
            None => (self.run(b, range, format), ()),
        };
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

    /// The last work: each element answered read again, with null for one that
    /// has gone.
    fn finish(&self, b: &mut Builder) {
        let out = self.out;
        let one = b.uint(1);
        let at = b.new_uint(0);
        let count = b.array_size(out.elements);
        b.while_(
            |b| b.compare(at, count, Comparison::LessThan),
            |b| {
                // One caught read for all, taken up again after one that fails.
                b.try_catch(
                    |b| {
                        b.while_(
                            |b| b.compare(at, count, Comparison::LessThan),
                            |b| {
                                let element = b.array_get_at(out.elements, at).assume();
                                let _ = b.property(element, UIA_ControlTypePropertyId.0);
                                b.add_assign(at, one);
                            },
                        );
                    },
                    |b, _| {
                        b.array_set_at(out.elements, at, self.null);
                        b.add_assign(at, one);
                    },
                );
            },
        );
    }
}
