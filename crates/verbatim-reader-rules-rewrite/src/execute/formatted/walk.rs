//! The walk of a range's controls: NVDA's `_getTextWithFieldsForUIARange`
//! (`NVDAObjects/UIA/__init__.py` 726 to 1035), without its recursion, since a
//! page may be deeper than a thread's stack.

use verbatim_log::{self as log, Category};
use verbatim_model::objects::ElementKey;
use verbatim_protocol::peer::batch::{EndEdge, Inner, StartEdge};
use verbatim_protocol::peer::{AppFailure, NodeWindow, PropertyReads, Time};
use verbatim_windows_calls::api::uia::{Endpoint, TreeStep, UiaAttributeId};

use super::list::{Full, List, Start};
use crate::arena::Node;
use crate::node::{AnswerPrograms, place};
use crate::platform::{Access, Apis, Call, CallError, Condition, Platform, Value, cached};
use crate::values::{self, ControlReads, alone, own_window, uia};
use verbatim_model::FormatSet;

/// `UIA_DataItemControlTypeId`, a table's cell.
const DATA_ITEM: i32 = 50029;

/// How the automation id of a page of Word's starts.
const WORD_PAGE: &str = "UIA_AutomationId_Word_Page_";

/// Why the walk of a unit stopped before its end.
#[derive(Debug)]
pub(super) enum Stop {
    /// The list is full.
    Full,
    /// Half the time the request had is gone.
    Short,
    /// A read of the text itself failed.
    Failed(AppFailure),
    /// The step's own failure: a call not made, or a defect.
    Step(CallError),
}

impl From<Full> for Stop {
    fn from(_: Full) -> Self {
        Self::Full
    }
}

impl From<CallError> for Stop {
    fn from(error: CallError) -> Self {
        match alone(Err::<(), _>(error)) {
            Err(CallError::Failed(why)) => Self::Failed(why),
            Err(
                CallError::Gone(_) | CallError::Refused | CallError::Defect | CallError::Missed(_),
            )
            | Ok(()) => Self::Step(error),
        }
    }
}

type Walked<T> = Result<T, Stop>;

/// `read`, whose failure in the application is taken as `taken` says.
fn unless_failed<T>(read: Walked<T>, taken: &'static str) -> Walked<Result<T, AppFailure>> {
    match read {
        Ok(read) => Ok(Ok(read)),
        Err(Stop::Failed(why)) => {
            log::handled!(
                Category::Uia,
                ?why,
                taken,
                "a call of a text's controls failed"
            );
            Ok(Err(why))
        }
        Err(stop @ (Stop::Full | Stop::Short | Stop::Step(_))) => Err(stop),
    }
}

/// A control as it was read.
#[derive(Debug)]
pub(super) struct Control<P: Apis> {
    pub(super) node: Node<P>,
    pub(super) values: PropertyReads,
}

/// What one read of a text's units shares.
#[derive(Debug)]
pub(super) struct Walk<'a, P: Apis> {
    pub(super) platform: &'a mut Platform<P>,
    pub(super) programs: &'a mut AnswerPrograms,
    /// The text's own element, and its text pattern, read once, for the first
    /// control met.
    pub(super) root: Known<P::Element>,
    pub(super) pattern: Option<Result<P::Pattern, AppFailure>>,
    /// The window the text is in.
    pub(super) window: NodeWindow,
    /// Whether it is Word's document.
    pub(super) word: bool,
    /// When half the time the request had is gone, none without a due.
    pub(super) half: Option<Time>,
    pub(super) controls: ControlReads,
    pub(super) asked: FormatSet,
    pub(super) attributes: Vec<UiaAttributeId>,
    /// The last language read, by its locale.
    pub(super) language: Option<(i32, Option<String>)>,
    /// What is read of the unit.
    pub(super) list: List<Control<P>>,
    /// The controls open, outermost first, each with the window it is in.
    pub(super) open: Vec<(Known<P::Element>, NodeWindow)>,
}

/// An element, with its runtime id when it gives one.
#[derive(Clone, Debug)]
pub(super) struct Known<E> {
    pub(super) element: E,
    pub(super) key: Option<ElementKey>,
}

/// A control around a range, and how the range cuts it.
struct Above<E> {
    control: Known<E>,
    start: StartEdge,
    end: EndEdge,
}

/// A range whose children are being read.
struct Frame<P: Apis> {
    range: P::Range,
    /// Where the read of it has got to: this range's endpoint.
    reached: (P::Range, Endpoint),
    children: std::vec::IntoIter<P::Element>,
    /// Whether it is a table's cell.
    cell: bool,
    /// How the control whose range it is ends, none for the unit's.
    end: Option<EndEdge>,
}

/// A child in the range its parent has there.
struct Placed<R> {
    range: R,
    /// Whether text lies between where the read has got to and it.
    after_text: bool,
    start: StartEdge,
    end: EndEdge,
    empty: bool,
}

/// Where a child lies by the range it was answered for.
enum Lies<R> {
    /// Before it: it only touches the start.
    Before,
    /// Past its end, so no later child is in it.
    Past,
    In(Placed<R>),
}

/// What is read of a range: its children, or that it is a leaf.
enum Inside<E> {
    Children(Vec<E>),
    /// The one child is the element itself: NVDA's embedded child, on whose
    /// range a further call only answers it again.
    Itself,
    /// Its children could not be read.
    Unread(AppFailure),
}

impl<P: Apis> Walk<'_, P> {
    /// The platform, for one call more, unless half the time is gone.
    pub(super) fn on(&mut self) -> Walked<&mut Platform<P>> {
        if self.out_of_time()? {
            return Err(Stop::Short);
        }
        Ok(self.platform)
    }

    fn pattern(&mut self) -> Walked<P::Pattern> {
        if let Some(pattern) = &self.pattern {
            return pattern.clone().map_err(Stop::Failed);
        }
        let root = self.root.element.clone();
        let read = self.on()?.text_pattern(&root).map_err(Stop::from);
        let read = match read {
            Ok(read) => read.ok_or(AppFailure::Unreadable),
            Err(Stop::Failed(why)) => Err(why),
            Err(stop) => return Err(stop),
        };
        self.pattern.insert(read).clone().map_err(Stop::Failed)
    }

    /// Whether half the time the request had is gone.
    pub(super) fn out_of_time(&mut self) -> Call<bool> {
        let Some(half) = self.half else {
            return Ok(false);
        };
        let now = self.platform.now().map_err(Into::into)?;
        Ok(now > half)
    }

    /// Reads `range`, a unit whose text is `plain`, into the list.
    pub(super) fn unit(&mut self, range: &P::Range, plain: &[u16]) -> Walked<()> {
        let root = self.root.clone();
        let inside = self.inside(range, &root)?;
        let above = self.above(range)?;
        // A text is no cell's own, and its element's cache is another read's.
        let cell = match above.first() {
            Some(above) => self.is_cell(&above.control.element)?,
            None => false,
        };
        for (place, above) in above.iter().enumerate().rev() {
            let inner = match inside {
                Inside::Itself if place == 0 => Inner::LeafText,
                Inside::Itself | Inside::Children(_) | Inside::Unread(_) => Inner::Contents,
            };
            self.start(&above.control, above.start, inner, false)?;
        }
        if let Some(frame) = self.enter(range, inside, Some(plain), (cell, None))? {
            self.frames(frame)?;
        }
        for above in &above {
            self.end(above.end);
        }
        Ok(())
    }

    /// Reads a range's children, each cut to it, with the text between them.
    fn frames(&mut self, first: Frame<P>) -> Walked<()> {
        let mut frames = vec![first];
        while let Some(frame) = frames.last_mut() {
            let Some(child) = frame.children.next() else {
                self.rest(frame)?;
                if let Some(edge) = frame.end {
                    self.end(edge);
                }
                frames.pop();
                continue;
            };
            let mut child = self.known(child)?;
            if self.is_open(&child)? {
                continue;
            }
            let lies = self.lies(frame, &child.element);
            let placed = match unless_failed(lies, "the child is skipped")? {
                Ok(Lies::In(placed)) => placed,
                Ok(Lies::Before)
                | Err(AppFailure::Code(_) | AppFailure::TimedOut | AppFailure::Unreadable) => {
                    continue;
                }
                Ok(Lies::Past) => {
                    frame.children = Vec::new().into_iter();
                    continue;
                }
            };
            let cache = self.controls.cache.clone();
            let filled = self
                .on()
                .and_then(|platform| Ok(platform.refresh(&child.element, &cache)?));
            let Ok(filled) = unless_failed(filled, "the child is skipped")? else {
                continue;
            };
            child.element = filled;
            if self.is_page_in_cell(frame, &child.element)? {
                continue;
            }
            if placed.after_text {
                let between = self.between(frame, (&placed.range, Endpoint::Start))?;
                self.list.note_clean();
                self.stretch(&between, None)?;
            }
            frame.reached = (placed.range.clone(), Endpoint::End);
            if !placed.empty {
                self.list.note_clean();
            }
            let inside = self.inside(&placed.range, &child)?;
            let inner = match inside {
                Inside::Itself => Inner::LeafText,
                Inside::Children(_) | Inside::Unread(_) => Inner::Contents,
            };
            self.start(&child, placed.start, inner, placed.empty)?;
            let cell = self.is_cell(&child.element)?;
            let within = (cell, Some(placed.end));
            match self.enter(&placed.range, inside, None, within)? {
                Some(within) => frames.push(within),
                None => self.end(placed.end),
            }
        }
        Ok(())
    }

    /// Goes into `range`: a frame of its children, or none when it has none
    /// and its text is read.
    fn enter(
        &mut self,
        range: &P::Range,
        inside: Inside<P::Element>,
        plain: Option<&[u16]>,
        (cell, end): (bool, Option<EndEdge>),
    ) -> Walked<Option<Frame<P>>> {
        match inside {
            Inside::Children(children) if !children.is_empty() => {
                return Ok(Some(Frame {
                    range: range.clone(),
                    reached: (range.clone(), Endpoint::Start),
                    children: children.into_iter(),
                    cell,
                    end,
                }));
            }
            Inside::Children(_) | Inside::Itself => self.stretch(range, plain)?,
            Inside::Unread(why) => self.plain(range, plain, why)?,
        }
        Ok(None)
    }

    /// The text of a frame past its last child.
    fn rest(&mut self, frame: &Frame<P>) -> Walked<()> {
        let (at, end) = &frame.reached;
        let past = self.on()?.compare(at, *end, &frame.range, Endpoint::End)?;
        if past < 0 {
            let rest = self.between(frame, (&frame.range, Endpoint::End))?;
            self.list.note_clean();
            self.stretch(&rest, None)?;
        }
        Ok(())
    }

    /// The range from where a frame's read has got to, to `to`'s endpoint.
    fn between(&mut self, frame: &Frame<P>, to: (&P::Range, Endpoint)) -> Walked<P::Range> {
        let (at, end) = &frame.reached;
        let range = &frame.range;
        let cut = self.on()?.set_end(range, Endpoint::End, to.0, to.1)?;
        if *end == Endpoint::Start {
            // Nothing of it is read, so it starts where the frame does.
            return Ok(cut);
        }
        Ok(self.on()?.set_end(&cut, Endpoint::Start, at, *end)?)
    }

    /// Where `child` lies in `frame`, cut to what is left of it.
    fn lies(&mut self, frame: &Frame<P>, child: &P::Element) -> Walked<Lies<P::Range>> {
        let (start, end) = (Endpoint::Start, Endpoint::End);
        let within = &frame.range;
        let pattern = self.pattern()?;
        let range = self.on()?.range_of_child(&pattern, child)?;
        let Some(mut range) = range else {
            return Err(Stop::Failed(AppFailure::Unreadable));
        };
        if self.on()?.compare(&range, end, within, start)? <= 0 {
            return Ok(Lies::Before);
        }
        if self.on()?.compare(&range, start, within, end)? >= 0 {
            return Ok(Lies::Past);
        }
        let mut edges = (StartEdge::Here, EndEdge::Here);
        if self.on()?.compare(&range, end, within, end)? > 0 {
            range = self.on()?.set_end(&range, end, within, end)?;
            edges.1 = EndEdge::Later;
        }
        let (at, at_end) = &frame.reached;
        let from = self.on()?.compare(&range, start, at, *at_end)?;
        if from < 0 {
            range = self.on()?.set_end(&range, start, at, *at_end)?;
            edges.0 = StartEdge::Earlier;
        }
        let empty = self.on()?.compare(&range, start, &range, end)? >= 0;
        if from < 0 && empty {
            log::handled!(
                Category::Uia,
                "a text's child lies before one answered earlier"
            );
        }
        Ok(Lies::In(Placed {
            range,
            after_text: from > 0,
            start: edges.0,
            end: edges.1,
            empty,
        }))
    }

    /// The children of `range`, which is `of`'s.
    fn inside(&mut self, range: &P::Range, of: &Known<P::Element>) -> Walked<Inside<P::Element>> {
        let children = self
            .on()
            .and_then(|platform| Ok(platform.children_in_range(range)?));
        let children = match unless_failed(children, "its text is read plain")? {
            Ok(children) => children,
            Err(why) => return Ok(Inside::Unread(why)),
        };
        if let [only] = children.as_slice() {
            let only = self.known(only.clone())?;
            if self.is(&only, of)? {
                return Ok(Inside::Itself);
            }
        }
        Ok(Inside::Children(children))
    }

    /// The controls around `range` below the text's own element, innermost
    /// first. A call that fails ends the walk up, and the last control found
    /// is then left out all the same, as NVDA leaves it out for the text's own
    /// (825).
    fn above(&mut self, range: &P::Range) -> Walked<Vec<Above<P::Element>>> {
        let cache = self.controls.cache.clone();
        let mut above: Vec<Above<P::Element>> = Vec::new();
        let enclosing = self.on().and_then(|platform| {
            let enclosing = platform.enclosing_element(range, &cache)?;
            Ok(enclosing)
        });
        let ended = "the walk up from a text ends";
        let mut next = unless_failed(enclosing, ended)?.unwrap_or(None);
        while let Some(element) = next {
            let control = self.known(element)?;
            let mut met = self.is(&control, &self.root.clone())?;
            for reached in &above {
                met = met || self.is(&control, &reached.control)?;
            }
            if met {
                return Ok(above);
            }
            let cut = self.cut(range, &control.element);
            let Ok(Some((start, end))) = unless_failed(cut, ended)? else {
                break;
            };
            let parent = self.on().and_then(|platform| {
                let step = TreeStep::Parent;
                Ok(platform.walk(&control.element, step, &Condition::Raw, &cache)?)
            });
            next = unless_failed(parent, ended)?.unwrap_or(None);
            above.push(Above {
                control,
                start,
                end,
            });
        }
        above.pop();
        Ok(above)
    }

    /// How `range` cuts `element`, a control around it; `None` for one with no
    /// range.
    fn cut(
        &mut self,
        range: &P::Range,
        element: &P::Element,
    ) -> Walked<Option<(StartEdge, EndEdge)>> {
        let pattern = self.pattern()?;
        let Some(outer) = self.on()?.range_of_child(&pattern, element)? else {
            return Ok(None);
        };
        let start = self.on()?;
        let start = start.compare(range, Endpoint::Start, &outer, Endpoint::Start)?;
        let end = self.on()?;
        let end = end.compare(range, Endpoint::End, &outer, Endpoint::End)?;
        // A range past its control's end by as much as its start is a
        // provider's fault, taken as one the control goes on beyond (798).
        let later = end < 0 || (end == start && end > 0);
        Ok(Some((
            if start > 0 {
                StartEdge::Earlier
            } else {
                StartEdge::Here
            },
            if later { EndEdge::Later } else { EndEdge::Here },
        )))
    }

    /// A control starts: its properties are read from its cache.
    fn start(
        &mut self,
        control: &Known<P::Element>,
        edge: StartEdge,
        inner: Inner,
        empty: bool,
    ) -> Walked<()> {
        let element = &control.element;
        let window = self.window_of(element)?;
        self.on()?;
        let read = self.controls.read(self.platform, element, window.handle);
        let values = unless_failed(read.map_err(Stop::from), "the control is left out")?;
        self.list.start(values.ok().map(|values| Start {
            control: Control {
                node: Node::lent(element.clone(), window.clone()),
                values,
            },
            edge,
            inner,
            empty,
        }))?;
        self.open.push((control.clone(), window));
        Ok(())
    }

    fn end(&mut self, edge: EndEdge) {
        self.open.pop();
        self.list.end(edge);
    }

    /// The nearest window of a control: its own, else that of what it is in.
    /// NVDA takes the text's for every one (828).
    fn window_of(&mut self, element: &P::Element) -> Walked<NodeWindow> {
        let around = self.open.last().map_or(&self.window, |(_, window)| window);
        let own = own_window(self.platform.api(), element).map_err(CallError::Missed)?;
        let Some(own) = own.filter(|own| *own != around.handle) else {
            return Ok(around.clone());
        };
        let around = around.clone();
        let placed = place(self.platform, self.programs, own).map_err(Stop::from);
        let placed = unless_failed(placed, "the window around it is taken")?;
        Ok(placed.map_or(around, |(window, _)| window))
    }

    /// Whether `element` is one the read is already in, or the text's own,
    /// which NVDA tests of the nearest alone (889): a faulty tree would be
    /// walked round for ever.
    fn is_open(&mut self, element: &Known<P::Element>) -> Walked<bool> {
        for place in (0..self.open.len()).rev() {
            if let Some((open, _)) = self.open.get(place).cloned()
                && self.is(element, &open)?
            {
                return Ok(true);
            }
        }
        self.is(element, &self.root.clone())
    }

    /// Whether two elements are one: by their runtime ids, which no call into
    /// the application gives, else as UI Automation compares them. One it
    /// cannot compare is another.
    fn is(&mut self, one: &Known<P::Element>, other: &Known<P::Element>) -> Walked<bool> {
        if let (Some(one), Some(other)) = (&one.key, &other.key) {
            return Ok(one == other);
        }
        let same = self
            .on()
            .and_then(|platform| Ok(platform.same(&one.element, &other.element)?));
        Ok(unless_failed(same, "they are taken as two")?.unwrap_or(false))
    }

    fn known(&mut self, element: P::Element) -> Walked<Known<P::Element>> {
        let key = self.platform.runtime_id(&element).map_err(Stop::from);
        let key = unless_failed(key, "elements are compared by a call")?.ok();
        Ok(Known { element, key })
    }

    fn is_cell(&mut self, element: &P::Element) -> Walked<bool> {
        let api = self.platform.api();
        let kind = cached(api, element, uia::CONTROL_TYPE, Access::IgnoreDefault);
        Ok(kind.or_unset()? == Value::I4(DATA_ITEM))
    }

    /// Whether `child` is the page a cell of Word's is on, which Word can
    /// answer as the cell's child (897).
    fn is_page_in_cell(&mut self, frame: &Frame<P>, child: &P::Element) -> Walked<bool> {
        if !frame.cell {
            return Ok(false);
        }
        let api = self.platform.api();
        let id = cached(api, child, uia::AUTOMATION_ID, Access::IgnoreDefault);
        Ok(values::text_of(id.or_unset()?).starts_with(WORD_PAGE))
    }
}
