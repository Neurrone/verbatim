//! The program that reads one range of a text with its controls and formatting:
//! the walk the readers make by calls (`verbatim-reader-rules-rewrite`,
//! `execute/formatted/walk.rs` and `stretch.rs`), as one loop with a stack of
//! its own (`docs/design/rewrite/text-with-formatting.md`, "The remote
//! program"). It is not part of a step's program yet: the matrix runs it alone.
//!
//! It charges itself for what each pass executes, and stops before one that
//! could take the program past the instructions it is lent. It then says how
//! many pieces it had read at the last place strictly inside the innermost open
//! control, and the text from there on, from where another run goes on.
//!
//! A text of Word's is not for it: its cells' rules are the calls' alone.

use verbatim_model::MAX_CHUNK_BYTES;
use verbatim_uia_rops::{Builder, Comparison, NavigationDirection, Reg, TypeTest, kind};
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

/// What a piece is: a run of text, whose text and format are the next of their
/// lists.
pub const RUN: i32 = 0;
/// A control ends, and does not go on past the range.
pub const END_HERE: i32 = 1;
/// A control ends, and goes on past the range.
pub const END_LATER: i32 = 2;
/// A control starts, its element the next of the elements; [`EARLIER`],
/// [`LEAF`] and [`EMPTY`] are added to it.
pub const START: i32 = 8;
/// It had started before the range.
pub const EARLIER: i32 = 1;
/// It has no child but itself.
pub const LEAF: i32 = 2;
/// Its range is empty.
pub const EMPTY: i32 = 4;

/// The units a stretch of mixed formatting is split by, in turn.
const UNITS: [i32; 3] = [TextUnit_Format.0, TextUnit_Word.0, TextUnit_Character.0];

/// The most controls one range is in, and the most items a runtime id has, that
/// the program follows; past either it stops as with no room.
const MOST: u32 = 16;

/// What the parts of the program execute at most, which it is charged: the
/// matrix holds the sum charged to what a run is counted to execute.
mod cost {
    /// One item of two runtime ids compared.
    pub(super) const ITEM: i32 = 14;
    /// Two runtime ids compared, but for their items.
    pub(super) const ID: i32 = 14;
    /// A control around the range.
    pub(super) const ABOVE: i32 = 50;
    /// The parts outside the loops, but for a property each in the request.
    pub(super) const ONCE: i32 = 150;
    /// A child met, and the text before it.
    pub(super) const CHILD: i32 = 95;
    /// A child gone into, and left.
    pub(super) const ENTER: i32 = 125;
    /// The end of a range's children.
    pub(super) const REST: i32 = 75;
    /// An element of the answer, read again.
    pub(super) const AGAIN: i32 = 16;
    /// A run of text, but for its attributes.
    pub(super) const TEXT: i32 = 45;
    /// One attribute of it.
    pub(super) const ATTRIBUTE: i32 = 9;
    /// A step of a split to the next unit.
    pub(super) const PIECE: i32 = 35;
    /// The most a pass can take before what it splits is charged for.
    pub(super) const PASS: i32 = 900;
}

/// What is asked of each control and each run of text.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    /// The properties each control's element is answered with in its cache.
    pub properties: &'a [i32],
    /// The text attributes of each run.
    pub attributes: &'a [i32],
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
    /// What is left from that place, or the whole range; and its text, null
    /// when the range was read to its end.
    pub rest: Range,
    /// See `rest`.
    pub rest_text: Reg<kind::Str>,
}

/// The state of the walk, each a register that changes.
struct Walk<'a> {
    asked: Asked<'a>,
    out: Registers,
    start: Number,
    end: Number,
    zero: Number,
    pattern: Reg<kind::TextPattern>,
    request: Reg<kind::CacheRequest>,
    /// The runtime ids of the text's element and of the controls open.
    open: List,
    stopped: Flag,
    /// Whether text was read directly in what is being read.
    passed: Flag,
}

/// Emits the read of `range`, in the text of `root`, for at most `lent`
/// instructions.
pub fn walk(
    b: &mut Builder,
    (root, pattern): (Element, Reg<kind::TextPattern>),
    range: Range,
    asked: Asked<'_>,
    lent: i32,
) -> Registers {
    let whole = b.new_bool(true);
    let budget = b.new_int(lent);
    let [pieces, elements, texts, formats, open] = [(); 5].map(|()| b.new_array());
    let clean = b.new_uint(0);
    let rest = b.text_range_clone(range);
    let rest_text = b.new_null().assume::<kind::Str>();
    let out = Registers {
        whole: b.add_to_results(whole),
        left: b.add_to_results(budget),
        pieces: b.add_to_results(pieces),
        elements: b.add_to_results(elements),
        texts: b.add_to_results(texts),
        formats: b.add_to_results(formats),
        clean: b.add_to_results(clean),
        rest: b.add_to_results(rest),
        rest_text: b.add_to_results(rest_text),
    };
    let request = b.new_cache_request();
    for property in asked.properties {
        b.cache_request_add_property(request, *property);
    }
    let walk = Walk {
        asked,
        out,
        start: b.int(TextPatternRangeEndpoint_Start.0),
        end: b.int(TextPatternRangeEndpoint_End.0),
        zero: b.int(0),
        pattern,
        request,
        open,
        stopped: b.new_bool(false),
        passed: b.new_bool(false),
    };
    let once = i32::try_from(asked.properties.len()).unwrap_or(i32::MAX);
    walk.charge(b, cost::ONCE.saturating_add(once.saturating_mul(2)));
    let id = b.property(root, UIA_RuntimeIdPropertyId.0).assume();
    b.array_append(open, id);
    walk.read(b, range, id);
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
    /// Where the read has got to, an empty range.
    reached: Range,
    /// The piece its control ends with.
    ends: Number,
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
        let yes = b.bool(true);
        b.if_else(room, body, |b| b.set(self.stopped, yes));
    }

    /// Emits whether two runtime ids are one, compared from the last item,
    /// where those of one application differ.
    fn same(&self, b: &mut Builder, one: List, other: List) -> Flag {
        self.charge(b, cost::ID);
        let same = b.new_bool(false);
        let size = b.array_size(one);
        let other_size = b.array_size(other);
        let as_long = b.equal(size, other_size);
        let most = b.uint(MOST);
        let short = b.compare(size, most, Comparison::LessThanOrEqual);
        let yes = b.bool(true);
        b.if_else(
            short,
            |b| b.set(same, as_long),
            |b| b.set(self.stopped, yes),
        );
        let none = b.uint(0);
        let at = b.new_uint(0);
        b.set(at, size);
        b.while_(
            |b| {
                let more = b.compare(at, none, Comparison::GreaterThan);
                b.and(same, more)
            },
            |b| {
                self.charge(b, cost::ITEM);
                let one_less = b.uint(1);
                let before = b.subtract(at, one_less);
                b.set(at, before);
                let mine = b.array_get_at(one, at).assume::<kind::Int>();
                let theirs = b.array_get_at(other, at).assume::<kind::Int>();
                let equal = b.equal(mine, theirs);
                b.set(same, equal);
            },
        );
        same
    }

    /// Emits an empty range at an end of `range`.
    fn at(&self, b: &mut Builder, range: Range, end: Number) -> Range {
        let at = b.text_range_clone(range);
        let other = if end.id() == self.start.id() {
            self.end
        } else {
            self.start
        };
        b.text_range_move_endpoint_by_range(at, other, range, end);
        at
    }

    /// Notes the empty range `at` as a place to go on from, when text was read
    /// before it in what it is directly in.
    fn note_clean(&self, b: &mut Builder, at: Range) {
        b.if_(self.passed, |b| {
            let count = b.array_size(self.out.pieces);
            b.set(self.out.clean, count);
            b.text_range_move_endpoint_by_range(self.out.rest, self.start, at, self.start);
        });
    }

    fn inside(&self, b: &mut Builder, range: Range, id: List) -> Inside {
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
        let one = b.uint(1);
        let none = b.uint(0);
        let leaf = b.equal(size, none);
        let itself = b.new_bool(false);
        let alone = b.equal(size, one);
        b.if_(alone, |b| {
            let only = b.array_get_at(children, none).assume::<kind::Element>();
            let of = b.new_array();
            b.try_catch(
                |b| {
                    let read = b.property(only, UIA_RuntimeIdPropertyId.0);
                    b.set(of, read.assume());
                },
                |_, _| {},
            );
            let same = self.same(b, of, id);
            b.set(itself, same);
        });
        Inside {
            children,
            leaf: b.or(leaf, itself),
            itself,
            failed,
        }
    }

    /// A control starts, `code` its piece without whether it is a leaf.
    fn start_control(
        &self,
        b: &mut Builder,
        (element, id): (Element, List),
        code: Number,
        leaf: Flag,
    ) {
        self.charge(b, cost::AGAIN);
        let piece = b.new_int(0);
        b.set(piece, code);
        b.if_(leaf, |b| {
            let leaf = b.int(LEAF);
            let with = b.add(code, leaf);
            b.set(piece, with);
        });
        b.array_append(self.out.pieces, piece);
        b.array_append(self.out.elements, element);
        b.array_append(self.open, id);
        let no = b.bool(false);
        b.set(self.passed, no);
    }

    /// Emits the walk up from `range`: the controls around it, innermost first,
    /// each a list of its element, its id, its start and its end. As by calls,
    /// one that ends before the text's own element leaves its last control out.
    fn above(&self, b: &mut Builder, range: Range, root: List) -> List {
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
                        let id = b.property(next, UIA_RuntimeIdPropertyId.0).assume();
                        let is_root = self.same(b, id, root);
                        b.if_else(
                            is_root,
                            |b| {
                                b.set(met, yes);
                                b.set(going, no);
                            },
                            |b| {
                                b.populate_cache(next, self.request);
                                let control = b.new_array();
                                let outer = b.text_pattern_range_from_child(self.pattern, next);
                                let starts = b.text_range_compare_endpoints(
                                    range, self.start, outer, self.start,
                                );
                                let ends = b
                                    .text_range_compare_endpoints(range, self.end, outer, self.end);
                                let code = self.code(
                                    b,
                                    starts,
                                    Comparison::GreaterThan,
                                    (START, START + EARLIER),
                                );
                                let edge =
                                    self.code(b, ends, Comparison::LessThan, (END_HERE, END_LATER));
                                // A range past its control's end by as much as
                                // its start is a provider's fault.
                                let alike = b.equal(starts, ends);
                                let past = b.compare(ends, self.zero, Comparison::GreaterThan);
                                let faulty = b.and(alike, past);
                                let later = b.int(END_LATER);
                                b.if_(faulty, |b| b.set(edge, later));
                                let kept = b.new_null_element();
                                b.set(kept, next);
                                b.array_append(control, kept);
                                b.array_append(control, id);
                                b.array_append(control, code);
                                b.array_append(control, edge);
                                b.array_append(above, control);
                                let count = b.array_size(above);
                                let most = b.uint(MOST);
                                let many = b.compare(count, most, Comparison::GreaterThanOrEqual);
                                b.if_(many, |b| {
                                    b.set(self.stopped, yes);
                                    b.set(going, no);
                                });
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

    /// Emits the second of two codes when `order` is as `test` says to zero,
    /// else the first.
    fn code(
        &self,
        b: &mut Builder,
        order: Number,
        test: Comparison,
        (plain, cut): (i32, i32),
    ) -> Number {
        let code = b.new_int(plain);
        let is_cut = b.compare(order, self.zero, test);
        let cut = b.int(cut);
        b.if_(is_cut, |b| b.set(code, cut));
        code
    }

    fn read(&self, b: &mut Builder, range: Range, root: List) {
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
                let (element, id, code) = (
                    b.array_get_at(control, none).assume(),
                    b.array_get_at(control, one).assume(),
                    b.uint(2),
                );
                let code = b.array_get_at(control, code).assume();
                self.start_control(b, (element, id), code, leaf);
            },
        );

        let frame = Frame {
            range: b.text_range_clone(range),
            children: first.children,
            next: b.new_uint(0),
            reached: self.at(b, range, self.start),
            ends: b.new_int(RUN),
        };
        // The child next gone into, once the text before it is read.
        let placed = b.new_bool(false);
        let child = b.new_null_element();
        let child_id = b.new_array();
        let child_range = b.new_null().assume::<kind::TextRange>();
        let (child_start, child_end) = (b.new_int(0), b.new_int(0));
        let stack = b.new_array();
        let going = b.new_bool(true);
        b.if_(first.leaf, |b| {
            self.stretch(b, range, first.failed);
            b.set(going, no);
        });
        b.while_(
            |b| {
                let on = b.not(self.stopped);
                b.and(going, on)
            },
            |b| {
                self.with_room(b, cost::PASS, |b| {
                    b.if_else(
                        placed,
                        |b| {
                            b.set(placed, no);
                            self.enter(
                                b,
                                frame,
                                stack,
                                (child, child_id),
                                (child_range, child_start, child_end),
                            );
                        },
                        |b| {
                            let size = b.array_size(frame.children);
                            let more = b.compare(frame.next, size, Comparison::LessThan);
                            b.if_else(
                                more,
                                |b| {
                                    self.child(
                                        b,
                                        frame,
                                        placed,
                                        (child, child_id),
                                        (child_range, child_start, child_end),
                                    );
                                },
                                |b| self.rest(b, frame, stack, going),
                            );
                        },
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
                    let next = b.add(ended, one);
                    b.set(ended, next);
                },
            );
        });
    }

    /// Emits the next child of `frame`: skipped, or cut to what is left of the
    /// frame, with the text before it.
    fn child(
        &self,
        b: &mut Builder,
        frame: Frame,
        placed: Flag,
        (child, child_id): (Element, List),
        (kept, starts, ends): (Range, Number, Number),
    ) {
        self.charge(b, cost::CHILD);
        let (start, end) = (self.start, self.end);
        let one = b.uint(1);
        let yes = b.bool(true);
        let next = b
            .array_get_at(frame.children, frame.next)
            .assume::<kind::Element>();
        let after = b.add(frame.next, one);
        b.set(frame.next, after);
        b.try_catch(
            |b| {
                let id = b.property(next, UIA_RuntimeIdPropertyId.0).assume();
                let new = b.new_bool(true);
                let at = b.new_uint(0);
                let open = b.array_size(self.open);
                b.while_(
                    |b| {
                        let more = b.compare(at, open, Comparison::LessThan);
                        b.and(new, more)
                    },
                    |b| {
                        self.charge(b, cost::ITEM);
                        let other = b.array_get_at(self.open, at).assume();
                        let same = self.same(b, id, other);
                        let differs = b.not(same);
                        b.set(new, differs);
                        let next = b.add(at, one);
                        b.set(at, next);
                    },
                );
                b.if_(new, |b| {
                    let range = b.text_pattern_range_from_child(self.pattern, next);
                    let before = b.text_range_compare_endpoints(range, end, frame.range, start);
                    let past = b.text_range_compare_endpoints(range, start, frame.range, end);
                    let after_start = b.compare(before, self.zero, Comparison::GreaterThan);
                    let before_end = b.compare(past, self.zero, Comparison::LessThan);
                    let within = b.and(after_start, before_end);
                    b.if_(within, |b| {
                        let over = b.text_range_compare_endpoints(range, end, frame.range, end);
                        let edge =
                            self.code(b, over, Comparison::GreaterThan, (END_HERE, END_LATER));
                        let is_over = b.compare(over, self.zero, Comparison::GreaterThan);
                        b.if_(is_over, |b| {
                            b.text_range_move_endpoint_by_range(range, end, frame.range, end);
                        });
                        let from =
                            b.text_range_compare_endpoints(range, start, frame.reached, start);
                        let is_early = b.compare(from, self.zero, Comparison::LessThan);
                        b.if_(is_early, |b| {
                            b.text_range_move_endpoint_by_range(range, start, frame.reached, start);
                        });
                        let code =
                            self.code(b, from, Comparison::LessThan, (START, START + EARLIER));
                        let order = b.text_range_compare_endpoints(range, start, range, end);
                        let empty = b.compare(order, self.zero, Comparison::GreaterThanOrEqual);
                        b.if_(empty, |b| {
                            let empty = b.int(EMPTY);
                            let with = b.add(code, empty);
                            b.set(code, with);
                        });
                        b.populate_cache(next, self.request);
                        b.set(child, next);
                        b.set(child_id, id);
                        b.set(kept, range);
                        b.set(starts, code);
                        b.set(ends, edge);
                        b.set(placed, yes);
                    });
                });
            },
            |_, _| {},
        );
        b.if_(placed, |b| {
            let from = b.text_range_compare_endpoints(kept, start, frame.reached, start);
            let text = b.compare(from, self.zero, Comparison::GreaterThan);
            b.if_(text, |b| {
                let between = b.text_range_clone(frame.reached);
                b.text_range_move_endpoint_by_range(between, end, kept, start);
                self.stretch(b, between, self.zero);
            });
        });
    }

    /// Emits the child placed: gone into as a new frame, or read as a leaf.
    fn enter(
        &self,
        b: &mut Builder,
        frame: Frame,
        stack: List,
        (child, id): (Element, List),
        (range, code, ends): (Range, Number, Number),
    ) {
        self.charge(b, cost::ENTER);
        let at = self.at(b, range, self.end);
        b.set(frame.reached, at);
        let empty = b.int(START + EMPTY);
        let full = b.compare(code, empty, Comparison::LessThan);
        b.if_(full, |b| {
            let at = self.at(b, range, self.start);
            self.note_clean(b, at);
        });
        let around = b.new_bool(false);
        b.set(around, self.passed);
        let inside = self.inside(b, range, id);
        self.start_control(b, (child, id), code, inside.itself);
        b.if_else(
            inside.leaf,
            |b| {
                self.stretch(b, range, inside.failed);
                b.array_append(self.out.pieces, ends);
                self.close(b, around);
            },
            |b| {
                let saved = b.new_array();
                b.array_append(saved, frame.range);
                b.array_append(saved, frame.children);
                b.array_append(saved, frame.next);
                b.array_append(saved, frame.reached);
                b.array_append(saved, frame.ends);
                b.array_append(saved, around);
                b.array_append(stack, saved);
                b.set(frame.range, range);
                b.set(frame.children, inside.children);
                let first = b.new_uint(0);
                b.set(frame.next, first);
                let at = self.at(b, range, self.start);
                b.set(frame.reached, at);
                b.set(frame.ends, ends);
                let deep = b.array_size(stack);
                let most = b.uint(MOST);
                let deep = b.compare(deep, most, Comparison::GreaterThanOrEqual);
                let yes = b.bool(true);
                b.if_(deep, |b| b.set(self.stopped, yes));
            },
        );
    }

    /// The innermost control is closed; `around` says whether what it is in had
    /// text before it.
    fn close(&self, b: &mut Builder, around: Flag) {
        let one = b.uint(1);
        let count = b.array_size(self.open);
        let last = b.subtract(count, one);
        let _ = b.array_remove_at(self.open, last);
        let passed = b.or(self.passed, around);
        b.set(self.passed, passed);
    }

    /// Emits the text past the last child of `frame`, its control's end, and the
    /// frame it is in taken up again, or the end of the read.
    fn rest(&self, b: &mut Builder, frame: Frame, stack: List, going: Flag) {
        self.charge(b, cost::REST);
        let order =
            b.text_range_compare_endpoints(frame.reached, self.start, frame.range, self.end);
        let left = b.compare(order, self.zero, Comparison::LessThan);
        b.if_(left, |b| {
            let rest = b.text_range_clone(frame.reached);
            b.text_range_move_endpoint_by_range(rest, self.end, frame.range, self.end);
            self.stretch(b, rest, self.zero);
        });
        let depth = b.array_size(stack);
        let none = b.uint(0);
        let outermost = b.equal(depth, none);
        let no = b.bool(false);
        b.if_else(
            outermost,
            |b| b.set(going, no),
            |b| {
                b.array_append(self.out.pieces, frame.ends);
                let one = b.uint(1);
                let last = b.subtract(depth, one);
                let saved = b.array_remove_at(stack, last).assume::<kind::Array>();
                let field = |b: &mut Builder, at: u32| {
                    let at = b.uint(at);
                    b.array_get_at(saved, at)
                };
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
                let around = field(b, 5).assume();
                self.close(b, around);
            },
        );
    }

    /// Emits a stretch of text with no control in it, whole, or split while its
    /// formatting is mixed; one whose children failed to be read, `failed` not
    /// zero, with that code for its formatting.
    fn stretch(&self, b: &mut Builder, range: Range, failed: Number) {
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
        let attributes = i32::try_from(self.asked.attributes.len()).unwrap_or(i32::MAX);
        self.charge(
            b,
            cost::TEXT.saturating_add(attributes.saturating_mul(cost::ATTRIBUTE)),
        );
        let values = b.new_array();
        // The values, or the code their read failed with.
        let held = b.new_array();
        b.array_append(held, values);
        let first = b.uint(0);
        let mixed = b.new_bool(false);
        b.try_catch(
            |b| {
                for attribute in self.asked.attributes {
                    let attribute = b.int(*attribute);
                    let value = b.text_range_get_attribute_value(range, attribute);
                    let several = b.is(TypeTest::MixedAttribute, value);
                    let lacks = b.is(TypeTest::NotSupported, value);
                    b.or_assign(mixed, several);
                    let no_value = b.or(several, lacks);
                    let null = b.new_null();
                    b.if_(no_value, |b| b.set(value, null));
                    b.array_append(values, value);
                }
            },
            |b, status| {
                b.array_set_at(held, first, status);
                let no = b.bool(false);
                b.set(mixed, no);
            },
        );
        let format = b.array_get_at(held, first);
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
        let at = self.at(b, range, self.start);
        self.note_clean(b, at);
        let most = b.int(i32::try_from(MAX_CHUNK_BYTES.saturating_add(1)).unwrap_or(-1));
        let text = b.text_range_get_text(range, most);
        // A piece is a value of its own, so that no later change reaches it.
        let run = b.new_int(RUN);
        b.array_append(self.out.pieces, run);
        b.array_append(self.out.texts, text);
        b.array_append(self.out.formats, format);
        let none = b.is_null(text);
        let some = b.not(none);
        b.if_(some, |b| {
            let size = b.string_size(text);
            let nothing = b.uint(0);
            let some = b.not_equal(size, nothing);
            let passed = b.or(self.passed, some);
            b.set(self.passed, passed);
        });
    }

    /// Emits `range` by `unit`, each piece split by the `further` units when it
    /// is mixed still, as the calls split it (`stretch.rs`, `split`).
    fn split(&self, b: &mut Builder, range: Range, unit: i32, further: &[i32]) {
        let (start, end) = (self.start, self.end);
        let no = b.bool(false);
        let (unit, one) = (b.int(unit), b.int(1));
        let at = self.at(b, range, start);
        let left = b.text_range_clone(range);
        let (going, stuck) = (b.new_bool(true), b.new_bool(false));
        let attributes = i32::try_from(self.asked.attributes.len()).unwrap_or(i32::MAX);
        let most = attributes
            .saturating_mul(cost::ATTRIBUTE)
            .saturating_add(cost::TEXT + cost::PIECE * 2 + cost::REST);
        b.while_(
            |b| {
                let on = b.not(self.stopped);
                b.and(going, on)
            },
            |b| {
                self.with_room(b, most, |b| {
                    self.charge(b, cost::PIECE);
                    let moved = b.text_range_move(at, unit, one);
                    let last = b.compare(moved, self.zero, Comparison::LessThanOrEqual);
                    let order = b.text_range_compare_endpoints(at, start, range, end);
                    let past = b.compare(order, self.zero, Comparison::GreaterThanOrEqual);
                    let last = b.or(last, past);
                    let order = b.text_range_compare_endpoints(at, start, left, start);
                    let same = b.compare(order, self.zero, Comparison::LessThanOrEqual);
                    // A unit answered twice in turn: the rest is one piece.
                    let twice = b.and(same, stuck);
                    let last = b.or(last, twice);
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

    /// The last work: the text left by a read that stopped, and each element
    /// answered read again, with null for one that has gone.
    fn finish(&self, b: &mut Builder, range: Range) {
        let out = self.out;
        let part = b.not(out.whole);
        b.if_(part, |b| {
            let most = b.int(i32::try_from(MAX_CHUNK_BYTES.saturating_add(1)).unwrap_or(-1));
            b.text_range_move_endpoint_by_range(out.rest, self.end, range, self.end);
            let text = b.text_range_get_text(out.rest, most);
            b.set(out.rest_text, text);
        });
        let at = b.new_uint(0);
        let count = b.array_size(out.elements);
        b.while_(
            |b| b.compare(at, count, Comparison::LessThan),
            |b| {
                let element = b.array_get_at(out.elements, at).assume::<kind::Element>();
                b.try_catch(
                    |b| {
                        let _ = b.property(element, UIA_ControlTypePropertyId.0);
                    },
                    |b, _| {
                        let none = b.new_null();
                        b.array_set_at(out.elements, at, none);
                    },
                );
                let one = b.uint(1);
                let next = b.add(at, one);
                b.set(at, next);
            },
        );
    }
}
