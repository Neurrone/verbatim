//! The judging of one rule: the facts of a control, the steps to others, and
//! the limit of how many of those it looks at.

use verbatim_model::State;
use verbatim_rule_types::{
    ChildCount, ControlPath, MOST_CONTROLS_SEEN, OneOrMore, Origin, Relative, Text, TextTest,
};

use super::Unjudged;
use super::holds::Holds;
use super::question::{ControlNumber, Many, NamedBy, Price, Question, Questions, Way};
use super::table::{Answer, Ask, End, Facts, Known, Led, Listed};
use super::truth::{Open, OpenSoFar, Paths, Truth, every};
use super::values::Passes as _;

/// The control a fact is of.
#[derive(Clone, Copy, Debug)]
pub(super) enum Subject {
    /// This one.
    Here(ControlNumber),
    /// Whatever a way that is not answered yet leads to, of which a rule can only
    /// say what it will ask.
    There(ControlNumber, Way),
}

impl Subject {
    const fn ask(self, ask: Ask) -> Question {
        match self {
            Self::Here(of) => Question::Fact(of, ask),
            Self::There(from, way) => Question::There(from, way, ask),
        }
    }
}

/// Holds of every control, for a step that needs only that there is one.
struct Anything;

impl Holds<Subject> for Anything {
    fn holds(&self, _: &mut Judging<'_>, _: Subject) -> Truth {
        Truth::of(true)
    }

    fn price(&self) -> Price {
        Price::Own
    }
}

/// Holds of a control whose text could be read, missing or not.
struct Readable(Text);

impl Holds<Subject> for Readable {
    fn holds(&self, judging: &mut Judging<'_>, of: Subject) -> Truth {
        judging.text(of, self.0, |_| true)
    }

    fn price(&self) -> Price {
        Ask::Text(self.0).price()
    }
}

/// One rule being judged.
pub(super) struct Judging<'a> {
    pub(super) known: &'a Known,
    /// The control, or the window, it is judged for.
    of: ControlNumber,
    /// Whose rule it is.
    pub(super) origin: Origin,
    /// Whether it looked at each control, by its number, as far as it did.
    looked: Vec<bool>,
    /// How many others than its own it looked at.
    others: u16,
}

impl<'a> Judging<'a> {
    pub(super) const fn new(known: &'a Known, of: ControlNumber, origin: Origin) -> Self {
        Self {
            known,
            of,
            origin,
            looked: Vec::new(),
            others: 0,
        }
    }

    /// What the rule is judged for.
    pub(super) const fn own(&self) -> Subject {
        Subject::Here(self.of)
    }

    /// Whether a fact passes `test`. `get` takes it from what is known of a
    /// control.
    pub(super) fn told<T: 'a>(
        &self,
        of: Subject,
        ask: Ask,
        get: impl FnOnce(&'a Facts) -> Option<&'a Answer<T>>,
        test: impl FnOnce(&'a T) -> bool,
    ) -> Truth {
        let answer = match of {
            Subject::Here(of) => get(self.known.facts(of)),
            Subject::There(..) => None,
        };
        match answer {
            Some(Answer::Is(value)) => Truth::of(test(value)),
            Some(Answer::Unreadable) => Truth::No,
            None => Truth::open(ask.price(), of.ask(ask)),
        }
    }

    pub(super) fn yes(
        &self,
        of: Subject,
        ask: Ask,
        get: impl FnOnce(&'a Facts) -> Option<&'a Answer<bool>>,
    ) -> Truth {
        self.told(of, ask, get, |is| *is)
    }

    pub(super) fn text(
        &self,
        of: Subject,
        text: Text,
        test: impl FnOnce(Option<&'a str>) -> bool,
    ) -> Truth {
        let get = |facts: &'a Facts| facts.texts.get(&text);
        self.told(of, Ask::Text(text), get, |is| test(is.as_deref()))
    }

    pub(super) fn raw_window_class(&self, of: Subject, tests: &OneOrMore<TextTest>) -> Truth {
        let get = |facts: &'a Facts| facts.raw_window_class.as_ref();
        self.told(of, Ask::RawWindowClass, get, |raw| tests.passes(raw))
    }

    /// Whether what Windows tells of itself passes `test`.
    pub(super) fn of_windows<T: 'a>(
        &self,
        get: impl FnOnce(&'a Known) -> &'a Answer<T>,
        test: impl FnOnce(&'a T) -> bool,
    ) -> Truth {
        match get(self.known) {
            Answer::Is(value) => Truth::of(test(value)),
            Answer::Unreadable => Truth::No,
        }
    }

    /// Counts a control as looked at.
    fn look(&mut self, at: ControlNumber) -> Truth<ControlNumber> {
        if self.looked.len() <= at.0 {
            self.looked.resize(at.0.saturating_add(1), false);
        }
        if let Some(is_looked) = self.looked.get_mut(at.0)
            && !*is_looked
            && at != self.of
        {
            *is_looked = true;
            self.others = self.others.saturating_add(1);
        }
        if self.others > MOST_CONTROLS_SEEN {
            Truth::Unjudged(Unjudged::OverLimit)
        } else {
            Truth::Yes(at)
        }
    }

    /// Asks where a way leads, with what `wanted` asks first of a control there.
    fn ask<T>(&mut self, from: ControlNumber, way: Way, wanted: &dyn Holds<Subject>) -> Truth<T> {
        let mut questions = Questions::one(Question::Way(from, way));
        match wanted.holds(self, Subject::There(from, way)) {
            // The version waits until everything else is known.
            Truth::Open(first) if first.price < Price::Version => {
                questions = questions.and(first.questions);
            }
            Truth::Yes(_) | Truth::No | Truth::Open(_) | Truth::Unjudged(_) => {}
        }
        Truth::Open(Open {
            price: Price::Nearby,
            questions,
        })
    }

    /// The control to go on from. What a way leads to that is not answered yet
    /// is asked for first.
    fn here(of: Subject) -> Truth<ControlNumber> {
        match of {
            Subject::Here(from) => Truth::Yes(from),
            Subject::There(from, way) => Truth::open(Price::Nearby, Question::Way(from, way)),
        }
    }

    /// Whether `matcher` holds of the control at `relative`: for an ancestor or
    /// child, of any.
    pub(super) fn step(
        &mut self,
        of: Subject,
        relative: Relative,
        matcher: &dyn Holds<Subject>,
    ) -> Truth {
        let found = Self::here(of).then(|from| match relative {
            Relative::Ancestor => self.first_above(from, matcher, matcher),
            Relative::Child => self.first(from, Many::Children, matcher, matcher),
            Relative::One(_) | Relative::ActiveChild => {
                self.to(from, relative, matcher).then(|at| match at {
                    Some(at) => {
                        let within = matcher.holds(self, Subject::Here(at));
                        within.map(|paths| Some((at, paths)))
                    }
                    None => Truth::Yes(None),
                })
            }
        });
        let found = found.then(there);
        found.no_cheaper_than(Price::Nearby).map(|(at, paths)| {
            let below = paths.into_iter().map(|(mut path, at)| {
                path.insert(0, relative);
                (path, at)
            });
            below.chain([(vec![relative], at)]).collect()
        })
    }

    /// Whether there is no control at `relative`.
    pub(super) fn is_missing(&mut self, of: Subject, relative: Relative) -> Truth {
        let found = Self::here(of).then(|from| self.to(from, relative, &Anything));
        found.then(|at| Truth::of(at.is_none()))
    }

    /// The control at `relative`, the first of several, or `None` where there is
    /// none. It is false if `from` no longer answers, when no test of it is true,
    /// for its absence included. `wanted` says what to ask with it.
    fn to(
        &mut self,
        from: ControlNumber,
        relative: Relative,
        wanted: &dyn Holds<Subject>,
    ) -> Truth<Option<ControlNumber>> {
        match relative {
            Relative::One(step) => match self.known.one(from, step) {
                None => self.ask(from, Way::One(step), wanted),
                Some(Led::Unreadable) => Truth::No,
                Some(Led::Nowhere) => Truth::Yes(None),
                Some(Led::To(at)) => self.look(at).map(Some),
            },
            Relative::Ancestor => {
                let first = self.first_above(from, &Anything, wanted);
                first.map(control_of)
            }
            Relative::Child => {
                let first = self.first(from, Many::Children, &Anything, wanted);
                first.map(control_of)
            }
            Relative::ActiveChild => self.active_child(from, wanted),
        }
    }

    /// The first of a list of which `matcher` holds, or `None` where there is
    /// none, and false if `from` no longer answers. `wanted` says what to ask with
    /// the list.
    fn first(
        &mut self,
        from: ControlNumber,
        many: Many,
        matcher: &dyn Holds<Subject>,
        wanted: &dyn Holds<Subject>,
    ) -> Truth<Option<(ControlNumber, Paths)>> {
        let list = match self.known.many(from, many) {
            None => return self.ask(from, Way::Many(many), wanted),
            Some(Listed::Unreadable) => {
                return if many == Many::AncestorsPastEdge {
                    Truth::Unjudged(Unjudged::WindowUnread)
                } else {
                    Truth::No
                };
            }
            Some(Listed::To(list)) => list,
        };
        let mut open = OpenSoFar::default();
        for at in &list.controls {
            let is_it = self.look(*at);
            match is_it.then(|at| matcher.holds(self, Subject::Here(at))) {
                Truth::No => {}
                // An earlier one that is open may be it instead.
                Truth::Yes(paths) => return open.or(Truth::Yes(Some((*at, paths)))),
                Truth::Open(more) => open.add(more),
                Truth::Unjudged(why) => return open.or(Truth::Unjudged(why)),
            }
        }
        open.or(match list.end {
            // A window above that could not be read may be it.
            End::Unread if many == Many::AncestorsPastEdge => {
                Truth::Unjudged(Unjudged::WindowUnread)
            }
            End::Whole | End::Unread => Truth::Yes(None),
            End::More => Truth::Unjudged(Unjudged::OverLimit),
        })
    }

    /// The first above `from` of which `matcher` holds: one of its own program's, or
    /// else, only once none of those is it, a window past the edge of that program.
    fn first_above(
        &mut self,
        from: ControlNumber,
        matcher: &dyn Holds<Subject>,
        wanted: &dyn Holds<Subject>,
    ) -> Truth<Option<(ControlNumber, Paths)>> {
        let own = self.first(from, Many::Ancestors, matcher, wanted);
        own.then(|found| match (found, self.known.top(from)) {
            (None, Some(top)) => self.first(top, Many::AncestorsPastEdge, matcher, wanted),
            (found, _) => Truth::Yes(found),
        })
    }

    /// The child that is focused or selected: one that the control names, or
    /// else the first in its list ("Actions" in
    /// `docs/design/extension-rules.md`).
    fn active_child(
        &mut self,
        from: ControlNumber,
        wanted: &dyn Holds<Subject>,
    ) -> Truth<Option<ControlNumber>> {
        let wanted = ActiveAnd(wanted);
        let mut open = OpenSoFar::default();
        for by in [NamedBy::Focus, NamedBy::Selection] {
            let named = match self.known.named(from, by) {
                None => self.ask(from, Way::Named(by), &wanted),
                Some(Led::Nowhere | Led::Unreadable) => Truth::No,
                Some(Led::To(at)) => self.look(at).then(|at| {
                    let is_active = Active.holds(self, Subject::Here(at));
                    is_active.map(|_| at)
                }),
            };
            match named {
                Truth::No => {}
                Truth::Yes(at) => return open.or(Truth::Yes(Some(at))),
                Truth::Open(more) => open.add(more),
                Truth::Unjudged(why) => return open.or(Truth::Unjudged(why)),
            }
        }
        match open.or(Truth::No) {
            Truth::No => {
                let first = self.first(from, Many::ChildrenToActive, &Active, &wanted);
                first.map(control_of)
            }
            other @ (Truth::Yes(_) | Truth::Open(_) | Truth::Unjudged(_)) => other,
        }
    }

    /// Whether there are exactly this many children.
    pub(super) fn has_children(&mut self, of: Subject, count: ChildCount) -> Truth {
        Self::here(of).then(|from| self.counts(from, count))
    }

    fn counts(&mut self, from: ControlNumber, count: ChildCount) -> Truth {
        let past = Many::ChildrenPast(count);
        let list = match self.known.many(from, past) {
            None => return Truth::open(Price::Nearby, Question::Way(from, Way::Many(past))),
            Some(Listed::Unreadable) => return Truth::No,
            Some(Listed::To(list)) => list,
        };
        let count = usize::from(count.get());
        for at in list.controls.iter().take(count.saturating_add(1)) {
            if let Truth::Unjudged(why) = self.look(*at) {
                return Truth::Unjudged(why);
            }
        }
        match list.end {
            // Those left out of it were as many as a rule may look at.
            End::More if list.controls.len() <= count => Truth::Unjudged(Unjudged::OverLimit),
            End::Whole => Truth::of(list.controls.len() == count),
            End::More | End::Unread => Truth::No,
        }
    }

    /// The control an action names by `path`: what the match found there, if
    /// it did, or else the control there. `wanted` says what to ask with the
    /// last.
    fn along(
        &mut self,
        path: &ControlPath,
        found: &Paths,
        wanted: &dyn Holds<Subject>,
    ) -> Truth<ControlNumber> {
        let last = path.steps().count();
        let mut so_far = Vec::new();
        let mut at = self.of;
        for step in path.steps() {
            so_far.push(step);
            at = if let Some(found) = found.get(&so_far) {
                *found
            } else {
                let wanted = if so_far.len() == last {
                    wanted
                } else {
                    &Anything
                };
                match self.to(at, step, wanted).then(there) {
                    Truth::Yes(at) => at,
                    other @ (Truth::No | Truth::Open(_) | Truth::Unjudged(_)) => return other,
                }
            };
        }
        Truth::Yes(at)
    }

    /// The control an action gives the focus to.
    pub(super) fn target(&mut self, path: &ControlPath, found: &Paths) -> Truth<ControlNumber> {
        self.along(path, found, &Anything)
    }

    /// A text an action copies, `None` for a missing one. It is of the control
    /// at `path`, or of the rule's own.
    pub(super) fn copied(
        &mut self,
        path: Option<&ControlPath>,
        text: Text,
        found: &Paths,
    ) -> Truth<Option<String>> {
        let readable = Readable(text);
        let at = match path {
            Some(path) => self.along(path, found, &readable),
            None => Truth::Yes(self.of),
        };
        at.then(|at| {
            let is_read = readable.holds(self, Subject::Here(at));
            is_read.then(|_| match self.known.facts(at).texts.get(&text) {
                Some(Answer::Is(text)) => Truth::Yes(text.clone()),
                Some(Answer::Unreadable) | None => Truth::No,
            })
        })
    }
}

/// The control of what a list gave.
fn control_of(first: Option<(ControlNumber, Paths)>) -> Option<ControlNumber> {
    first.map(|(at, _)| at)
}

/// What a way led to, for what holds only of a control that is there.
fn there<T>(found: Option<T>) -> Truth<T> {
    found.map_or(Truth::No, Truth::Yes)
}

/// Holds of a control that is focused or selected.
struct Active;

impl Holds<Subject> for Active {
    fn holds(&self, judging: &mut Judging<'_>, of: Subject) -> Truth {
        judging.told(
            of,
            Ask::States,
            |facts| facts.states.as_ref(),
            |states| states.contains(State::Focused) || states.contains(State::Selected),
        )
    }

    fn price(&self) -> Price {
        Ask::States.price()
    }
}

/// [`Active`] with something else to ask at once.
struct ActiveAnd<'a>(&'a dyn Holds<Subject>);

impl Holds<Subject> for ActiveAnd<'_> {
    fn holds(&self, judging: &mut Judging<'_>, of: Subject) -> Truth {
        let parts: [&dyn Holds<Subject>; 2] = [&Active, self.0];
        every(parts.into_iter().map(|part| part.holds(judging, of)))
    }

    fn price(&self) -> Price {
        self.0.price()
    }
}
