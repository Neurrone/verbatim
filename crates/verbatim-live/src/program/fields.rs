//! The program that reads one range of a text with its controls and formatting:
//! the walk the readers make by calls (`verbatim-reader-rules-rewrite`,
//! `execute/formatted/walk.rs` and `stretch.rs`), as one loop with a stack of
//! its own (`docs/design/rewrite/text-with-formatting.md`, "The remote
//! program").
//!
//! It charges itself for what each pass executes, and stops before one that
//! could take the program past the instructions it is lent. It then says how
//! many pieces it had read at the last place strictly inside the innermost open
//! control, and the range from there on, from where another run goes on.
//!
//! An element is known by its runtime id as text, which a map finds among the
//! controls open in one instruction, however many there are.

use verbatim_model::MAX_CHUNK_BYTES;
use verbatim_uia_rops::{Builder, Comparison, NavigationDirection, Reg, TypeTest, kind};
use verbatim_windows_calls::api::program::{FieldPiece, Fields};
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
/// A control ends, and does not go on past the range.
const END_HERE: i32 = 1;
/// A control ends, and goes on past the range.
const END_LATER: i32 = 2;
/// A control starts, its element the next of the elements; [`EARLIER`],
/// [`LEAF`] and [`EMPTY`] are added to it.
const START: i32 = 8;
/// It had started before the range.
const EARLIER: i32 = 1;
/// It has no child but itself.
const LEAF: i32 = 2;
/// Its range is empty.
const EMPTY: i32 = 4;

/// What the code of a piece says, none for one the program does not write.
#[must_use]
pub fn piece(code: i32) -> Option<FieldPiece> {
    Some(match code {
        RUN => FieldPiece::Run,
        END_HERE => FieldPiece::End { later: false },
        END_LATER => FieldPiece::End { later: true },
        _ => {
            let flags = code.checked_sub(START)?;
            if !(0..=EARLIER | LEAF | EMPTY).contains(&flags) {
                return None;
            }
            FieldPiece::Start {
                earlier: flags & EARLIER != 0,
                leaf: flags & LEAF != 0,
                empty: flags & EMPTY != 0,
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
    /// A step of a split to the next unit, with the end of the split.
    pub(super) const PIECE: i32 = 40;
}

/// The registers the answer is read from.
#[derive(Clone, Copy, Debug)]
pub struct Registers {
    /// Whether the range was read to its end.
    pub whole: Flag,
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
    /// How many pieces come before the last clean place, none for no place.
    pub clean: Count,
    /// What is left from that place, or the whole range.
    pub rest: Range,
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
    /// Whether text was read directly in what is being read.
    passed: Flag,
}

/// What a read is charged outside its loops.
fn once(asked: &Fields) -> i32 {
    let properties = i32::try_from(asked.properties.len()).unwrap_or(i32::MAX);
    cost::ONCE.saturating_add(properties.saturating_mul(2))
}

/// The least a program is lent, with which it takes no more than that.
#[must_use]
pub fn least(asked: &Fields) -> i32 {
    once(asked).saturating_add(cost::ABOVE + cost::ALONE)
}

/// Emits the read of `range`, in the text of `root`, for at most the
/// instructions it is lent, which are the [`least`] or more.
pub fn walk(
    b: &mut Builder,
    (root, pattern): (Element, Reg<kind::TextPattern>),
    range: Range,
    asked: &Fields,
) -> Registers {
    let lent = i32::try_from(asked.lent).unwrap_or(i32::MAX);
    let whole = b.new_bool(true);
    let budget = b.new_int(lent);
    let [pieces, elements, texts, formats] = [(); 4].map(|()| b.new_array());
    let clean = b.new_uint(0);
    let rest = b.text_range_clone(range);
    let out = Registers {
        whole: b.add_to_results(whole),
        left: b.add_to_results(budget),
        pieces: b.add_to_results(pieces),
        elements: b.add_to_results(elements),
        texts: b.add_to_results(texts),
        formats: b.add_to_results(formats),
        clean: b.add_to_results(clean),
        rest: b.add_to_results(rest),
    };
    let request = b.new_cache_request();
    for property in &asked.properties {
        b.cache_request_add_property(request, property.0);
    }
    let walk = Walk {
        asked,
        out,
        start: b.int(TextPatternRangeEndpoint_Start.0),
        end: b.int(TextPatternRangeEndpoint_End.0),
        zero: b.int(0),
        null: b.new_null(),
        pattern,
        request,
        open: b.new_string_map(),
        stopped: b.new_bool(false),
        passed: b.new_bool(false),
    };
    walk.charge(b, once(asked));
    walk.check_keys(b);
    let key = walk.key(b, root);
    walk.set_open(b, key);
    walk.read(b, range, key);
    walk.finish(b, range);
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
    /// The piece its control ends with.
    ends: Number,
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
    /// The piece it ends with.
    ends: Number,
    /// Above zero when text is before it.
    from: Number,
    empty: Flag,
}

impl Walk<'_> {
    fn charge(&self, b: &mut Builder, instructions: i32) {
        let cost = b.int(instructions);
        b.subtract_assign(self.out.left, cost);
    }

    /// Emits `body` where there is room for `most` instructions, and the stop
    /// where there is not.
    fn with_room(&self, b: &mut Builder, most: i32, body: impl FnOnce(&mut Builder)) {
        let most = b.int(most);
        let room = b.compare(self.out.left, most, Comparison::GreaterThan);
        b.if_else(room, body, |b| self.stop(b));
    }

    fn stop(&self, b: &mut Builder) {
        let yes = b.bool(true);
        b.set(self.stopped, yes);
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
            .saturating_add(cost::PIECE + cost::PIECE + cost::PIECE)
    }

    /// An element's key. One with no runtime id has none, which stops the run:
    /// the calls compare such elements in another way.
    fn key(&self, b: &mut Builder, element: Element) -> Key {
        let id = b.property(element, UIA_RuntimeIdPropertyId.0);
        let is_id = b.is(TypeTest::Array, id);
        let none = b.not(is_id);
        b.if_(none, |b| self.stop(b));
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
        b.if_(blind, |b| self.stop(b));
    }

    fn set_open(&self, b: &mut Builder, key: Key) {
        let yes = b.bool(true);
        b.map_insert(self.open, key, yes);
    }

    /// Notes the start of `range` as a place to go on from, when text was read
    /// before it in what it is directly in.
    fn note_clean(&self, b: &mut Builder, range: Range) {
        b.if_(self.passed, |b| {
            let count = b.array_size(self.out.pieces);
            b.set(self.out.clean, count);
            b.text_range_move_endpoint_by_range(self.out.rest, self.start, range, self.start);
        });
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
        let no = b.bool(false);
        b.set(self.passed, no);
    }

    /// The innermost control is closed; `around` says whether what it is in had
    /// text before it.
    fn end_control(&self, b: &mut Builder, key: Key, ends: Number, around: Flag) {
        b.array_append(self.out.pieces, ends);
        let _ = b.map_remove(self.open, key);
        b.or_assign(self.passed, around);
    }

    /// Emits the walk up from `range`: the controls around it, innermost first,
    /// each a list of its element, its key, its start and its end. As by calls,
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
                                self.with_room(b, cost::ABOVE + cost::ALONE, |b| b.set(going, yes));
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
        let edge = b.new_int(END_HERE);
        let short = b.compare(ends, self.zero, Comparison::LessThan);
        // A range past its control's end by as much as its start is a
        // provider's fault.
        let alike = b.equal(starts, ends);
        let past = b.compare(ends, self.zero, Comparison::GreaterThan);
        let faulty = b.and(alike, past);
        let later = b.or(short, faulty);
        b.if_(later, |b| {
            let later = b.int(END_LATER);
            b.set(edge, later);
        });
        let control = b.new_array();
        b.array_append(control, next);
        b.array_append(control, key);
        b.array_append(control, code);
        b.array_append(control, edge);
        b.array_append(above, control);
    }

    fn read(&self, b: &mut Builder, range: Range, root: Key) {
        let above = self.above(b, range, root);
        let first = self.inside(b, range, root);
        let (none, one) = (b.uint(0), b.uint(1));
        let no = b.bool(false);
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

        let reached = b.text_range_clone(range);
        b.text_range_move_endpoint_by_range(reached, self.end, range, self.start);
        let frame = Frame {
            range: b.text_range_clone(range),
            children: first.children,
            next: b.new_uint(0),
            reached,
            ends: b.new_int(RUN),
            key: b.new_string(""),
        };
        let stack = b.new_array();
        let going = b.new_bool(true);
        b.if_(first.leaf, |b| {
            b.set(going, no);
            self.with_room(b, self.text_cost(), |b| {
                self.leaf(b, range, first.failed);
            });
        });
        let child = cost::CHILD + cost::NEW + cost::PLACED + cost::REST;
        b.while_(
            |b| {
                let on = b.not(self.stopped);
                b.and(going, on)
            },
            |b| {
                self.with_room(b, self.text_cost().saturating_add(child), |b| {
                    let size = b.array_size(frame.children);
                    let more = b.compare(frame.next, size, Comparison::LessThan);
                    b.if_else(
                        more,
                        |b| self.child(b, frame, stack),
                        |b| self.rest(b, frame, stack, going),
                    );
                });
            },
        );
        b.if_(self.stopped, |b| b.set(self.out.whole, no));
        // Those around the range end, innermost first.
        let ended = b.new_uint(0);
        b.if_(self.out.whole, |b| {
            b.while_(
                |b| b.compare(ended, count, Comparison::LessThan),
                |b| {
                    let control = b.array_get_at(above, ended).assume();
                    let edge = b.uint(3);
                    let edge = b.array_get_at(control, edge);
                    b.array_append(self.out.pieces, edge);
                    b.add_assign(ended, one);
                },
            );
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
            });
            let full = b.not(child.empty);
            b.if_(full, |b| self.note_clean(b, child.range));
            let most = (cost::ENTER + cost::ALONE + cost::FRAME)
                .saturating_add(self.text_cost())
                .max(self.piece_room());
            self.with_room(b, most, |b| self.enter(b, frame, stack, child));
        });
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
            ends: b.new_int(END_HERE),
            from: b.new_int(0),
            empty: b.new_bool(false),
        };
        (child, within)
    }

    /// Cuts a child to what is left of `frame`, and fills its cache.
    fn cut(&self, b: &mut Builder, frame: Frame, child: Placed) {
        let (start, end, range) = (self.start, self.end, child.range);
        let over = b.text_range_compare_endpoints(range, end, frame.range, end);
        let is_over = b.compare(over, self.zero, Comparison::GreaterThan);
        b.if_(is_over, |b| {
            let later = b.int(END_LATER);
            b.set(child.ends, later);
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
            let yes = b.bool(true);
            b.set(child.empty, yes);
        });
        b.populate_cache(child.element, self.request);
    }

    /// Emits a child placed: gone into as a new frame, or read as a leaf.
    fn enter(&self, b: &mut Builder, frame: Frame, stack: List, child: Placed) {
        self.charge(b, cost::ENTER);
        let range = child.range;
        b.set(frame.reached, range);
        let around = b.new_bool(false);
        b.set(around, self.passed);
        let inside = self.inside(b, range, child.key);
        self.start_control(b, (child.element, child.key), child.starts, inside.itself);
        b.if_else(
            inside.leaf,
            |b| {
                self.leaf(b, range, inside.failed);
                self.end_control(b, child.key, child.ends, around);
            },
            |b| {
                self.charge(b, cost::FRAME);
                let saved = b.new_array();
                b.array_append(saved, frame.range);
                b.array_append(saved, frame.children);
                b.array_append(saved, frame.next);
                b.array_append(saved, frame.reached);
                b.array_append(saved, frame.ends);
                b.array_append(saved, frame.key);
                b.array_append(saved, around);
                b.array_append(stack, saved);
                b.set(frame.range, range);
                b.set(frame.children, inside.children);
                let first = b.new_uint(0);
                b.set(frame.next, first);
                let at = b.text_range_clone(range);
                b.text_range_move_endpoint_by_range(at, self.end, range, self.start);
                b.set(frame.reached, at);
                b.set(frame.ends, child.ends);
                b.set(frame.key, child.key);
            },
        );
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
                    let saved = b.array_remove_at(stack, last).assume::<kind::Array>();
                    let field = |b: &mut Builder, at: u32| {
                        let at = b.uint(at);
                        b.array_get_at(saved, at)
                    };
                    let around = field(b, 6).assume();
                    self.end_control(b, frame.key, frame.ends, around);
                    let range = field(b, 0).assume();
                    b.set(frame.range, range);
                    let children = field(b, 1).assume();
                    b.set(frame.children, children);
                    let next = field(b, 2).assume();
                    b.set(frame.next, next);
                    let reached = field(b, 3).assume();
                    b.set(frame.reached, reached);
                    let ends = field(b, 4).assume();
                    b.set(frame.ends, ends);
                    let key = field(b, 5).assume();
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
        self.note_clean(b, range);
        let most = b.int(i32::try_from(MAX_CHUNK_BYTES.saturating_add(1)).unwrap_or(-1));
        let text = b.text_range_get_text(range, most);
        let run = b.int(RUN);
        b.array_append(self.out.pieces, run);
        b.array_append(self.out.texts, text);
        b.array_append(self.out.formats, format);
        let first = b.not(self.passed);
        b.if_(first, |b| {
            let none = b.is_null(text);
            let some = b.not(none);
            b.if_(some, |b| {
                let size = b.string_size(text);
                let nothing = b.uint(0);
                let some = b.not_equal(size, nothing);
                b.set(self.passed, some);
            });
        });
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
                self.with_room(b, self.piece_room(), |b| {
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
                });
            },
        );
    }

    /// The last work: the end of what a read that stopped left, and each element
    /// answered read again, with null for one that has gone.
    fn finish(&self, b: &mut Builder, range: Range) {
        let out = self.out;
        let part = b.not(out.whole);
        b.if_(part, |b| {
            b.text_range_move_endpoint_by_range(out.rest, self.end, range, self.end);
        });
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
