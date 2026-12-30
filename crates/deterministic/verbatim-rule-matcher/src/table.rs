//! The answers one judgement has.

use std::collections::BTreeMap;

use verbatim_model::property::Attribute;
use verbatim_model::{Role, State, StateSet};
use verbatim_rule_types::{
    ControlFlag, ControlType, FocusFlag, OneStep, Pattern, Presentation, Text, window_facts,
};

use super::question::{ControlNumber, Many, NamedBy, Price, Question, Questions, Way};

/// What asking for a fact gave. A fact that can be missing is an `Option`,
/// whose none says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer<T> {
    /// The control has this.
    Is(T),
    /// The control no longer answers, or its interface has no such fact, so
    /// no test of it is true, for its absence included.
    Unreadable,
}

/// A window's class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Class {
    /// Its real one.
    pub raw: String,
    /// The one the rules that rename classes made of it.
    pub seen: String,
}

/// Declares the facts of a control: how each is asked, what answers it and
/// where the table keeps that, so that no answer is of another type than its
/// question. A `keyed` fact is one of several of its kind, and says which of them are
/// read on demand. The rows of [`window_facts`] join the others, but for what
/// Windows tells of itself, which is asked of no control.
macro_rules! facts {
    (
        facts { $($own:tt)* }
        keyed { $($keyed:tt)* }
        Window { $(
            $(#[doc = $doc:literal])+
            $ask:ident = $name:literal: $test:ty, $field:ident: $answer:ty;
        )+ }
        Program { $(
            $(#[doc = $program_doc:literal])+
            $program:ident = $program_name:literal: $program_test:ty,
                $program_field:ident: $program_answer:ty;
        )+ }
        Windows { $($windows:tt)* }
    ) => {
        facts! {
            $($own)*
            $($(#[doc = $doc])+ $ask, $field: $answer, Own;)+
            $($(#[doc = $program_doc])+ $program, $program_field: $program_answer, Version;)+
            keyed
            $($keyed)*
        }
    };
    (
        $($(#[doc = $doc:literal])+ $ask:ident, $field:ident: $answer:ty, $price:ident;)+
        keyed
        $(
            $(#[doc = $keyed_doc:literal])+
            $keyed:ident($of:tt: $key:ty), $keyed_field:ident: $value:ty, $is_on_demand:expr;
        )+
    ) => {
        /// A fact of one control.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Ask {
            $($(#[doc = $doc])+ $ask,)+
            $($(#[doc = $keyed_doc])+ $keyed($key),)+
        }

        /// The answer to an [`Ask`], under its name.
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub enum Told {
            $($(#[doc = $doc])+ $ask(Answer<$answer>),)+
            $($(#[doc = $keyed_doc])+ $keyed($key, Answer<$value>),)+
        }

        impl Told {
            /// That this is not known, and will not be.
            const fn unreadable(ask: Ask) -> Self {
                match ask {
                    $(Ask::$ask => Self::$ask(Answer::Unreadable),)+
                    $(Ask::$keyed(key) => Self::$keyed(key, Answer::Unreadable),)+
                }
            }
        }

        /// What is known of one control, `None` being what was not asked.
        #[derive(Clone, Debug, Default)]
        pub(super) struct Facts {
            $(pub(super) $field: Option<Answer<$answer>>,)+
            $(pub(super) $keyed_field: BTreeMap<$key, Answer<$value>>,)+
        }

        impl Facts {
            /// Keeps an answer unless there is one.
            fn tell(&mut self, told: Told) {
                match told {
                    $(Told::$ask(answer) => {
                        self.$field.get_or_insert(answer);
                    })+
                    $(Told::$keyed(key, answer) => {
                        self.$keyed_field.entry(key).or_insert(answer);
                    })+
                }
            }
        }

        impl Ask {
            pub(super) const fn price(self) -> Price {
                match self {
                    $(Self::$ask => Price::$price,)+
                    $(Self::$keyed($of) => Price::of($is_on_demand),)+
                }
            }
        }
    };
}

window_facts! { facts! { facts {
    /// Its window's real class.
    RawWindowClass, raw_window_class: String, Own;
    /// That after a part is taken of it, which only a rule that renames a class
    /// asks for.
    UnwrappedWindowClass, unwrapped_window_class: String, Own;
    /// Its window's class after the rules that rename it.
    WindowClass, window_class: String, Own;
    /// Its parent window's, if there is one.
    ParentWindowClass, parent_window_class: Option<Class>, Own;
    /// Its top-level window's.
    TopLevelWindowClass, top_level_window_class: Class, Own;
    /// Its role.
    Role, role: Role, Own;
    /// Its states.
    States, states: StateSet, Own;
    /// What it is there for.
    Presentation, presentation: Presentation, Own;
    /// UI Automation's type of it.
    ControlType, control_type: ControlType, Own;
    /// Its `IAccessible2` attributes, by their names.
    Attributes, attributes: BTreeMap<String, Attribute>, Own;
} keyed {
    /// One of its texts.
    Text(_: Text), texts: Option<String>, false;
    /// Whether this is true of it.
    Flag(flag: ControlFlag), flags: bool, flag.says().is_on_demand();
    /// Whether this is true of it as a focus.
    Focus(flag: FocusFlag), focus_flags: bool, flag.says().is_on_demand();
    /// Whether it offers this UI Automation pattern.
    Supports(pattern: Pattern), supports: bool, pattern.is_on_demand();
} } }

/// What a control says it is, as far as a table holds it, for the log. `None` is what no
/// one told the table; any of the three may be told without the others.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct HeldFacts {
    role: Option<Answer<Role>>,
    states: Option<Answer<StateSet>>,
    name: Option<Answer<Option<String>>>,
}

impl HeldFacts {
    /// What it is asked, where that costs no read.
    pub const ASKS: [Ask; 3] = [Ask::Role, Ask::States, Ask::Text(Text::Name)];
}

/// What is held alone, the states by their names.
impl std::fmt::Debug for HeldFacts {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut held = formatter.debug_struct("HeldFacts");
        if let Some(role) = &self.role {
            held.field("role", role);
        }
        if let Some(states) = &self.states {
            let states = match states {
                Answer::Is(states) => Answer::Is(states.iter().collect::<Vec<State>>()),
                Answer::Unreadable => Answer::Unreadable,
            };
            held.field("states", &states);
        }
        if let Some(name) = &self.name {
            held.field("name", name);
        }
        held.finish()
    }
}

/// How a list of controls ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// There are no more.
    Whole,
    /// There are more. A rule that would have to look at them does nothing,
    /// so the list is cut only where its [`Many`] says, or at the most controls a
    /// rule may see ([`MOST_CONTROLS_SEEN`](verbatim_rule_types::MOST_CONTROLS_SEEN)).
    More,
    /// The rest could not be read, so a rule finds none there, and no number of
    /// children is theirs.
    Unread,
}

/// The controls a [`Way::Many`] led to.
#[derive(Clone, Debug)]
pub(super) struct List {
    pub(super) controls: Vec<ControlNumber>,
    pub(super) end: End,
}

/// What became of a [`Way::Many`].
#[derive(Clone, Debug)]
pub(super) enum Listed {
    /// It led to these.
    To(List),
    /// The control no longer answers.
    Unreadable,
}

/// Where a way to one control led.
#[derive(Clone, Copy, Debug)]
pub(super) enum Led {
    /// To this one.
    To(ControlNumber),
    /// To none.
    Nowhere,
    /// The control it starts from no longer answers.
    Unreadable,
}

impl Led {
    fn from(found: Option<ControlNumber>) -> Self {
        found.map_or(Self::Nowhere, Self::To)
    }

    const fn control(self) -> Option<ControlNumber> {
        match self {
            Self::To(control) => Some(control),
            Self::Nowhere | Self::Unreadable => None,
        }
    }
}

/// One control, and where the ways asked of it led.
#[derive(Clone, Debug, Default)]
struct Control {
    facts: Facts,
    one: BTreeMap<OneStep, Led>,
    /// Nowhere for a child of another.
    named: BTreeMap<NamedBy, Led>,
    many: BTreeMap<Many, Listed>,
}

/// The answers, without what tells one control from another.
#[derive(Clone, Debug)]
pub(super) struct Known {
    pub(super) windows_build: Answer<u32>,
    /// The control that has the focus now.
    pub(super) focus: Option<ControlNumber>,
    controls: Vec<Control>,
    /// What is known of a number that another table gave: nothing.
    nothing: Control,
}

impl Known {
    fn control(&self, of: ControlNumber) -> &Control {
        self.controls.get(of.0).unwrap_or(&self.nothing)
    }

    pub(super) fn facts(&self, of: ControlNumber) -> &Facts {
        &self.control(of).facts
    }

    /// The control at a place, or `None` for a step not asked.
    pub(super) fn one(&self, of: ControlNumber, step: OneStep) -> Option<Led> {
        self.control(of).one.get(&step).copied()
    }

    /// The child a control names, or `None` if it was not asked.
    pub(super) fn named(&self, of: ControlNumber, by: NamedBy) -> Option<Led> {
        self.control(of).named.get(&by).copied()
    }

    /// The list a way gave. A whole one that another rule asked for serves
    /// where a shorter one has no answer of its own.
    pub(super) fn many(&self, of: ControlNumber, many: Many) -> Option<&Listed> {
        let lists = &self.control(of).many;
        lists.get(&many).or_else(|| match many {
            Many::Ancestors | Many::AncestorsPastEdge | Many::Children => None,
            Many::ChildrenToActive | Many::ChildrenPast(_) => {
                lists.get(&Many::Children).filter(|listed| match listed {
                    Listed::To(list) => list.end != End::Unread,
                    Listed::Unreadable => false,
                })
            }
        })
    }

    /// The top one of the control's ancestors that its own program shows, or the
    /// control itself where it has none; `None` where that is not known.
    pub(super) fn top(&self, of: ControlNumber) -> Option<ControlNumber> {
        match self.many(of, Many::Ancestors)? {
            Listed::To(List {
                controls,
                end: End::Whole,
            }) => Some(controls.last().copied().unwrap_or(of)),
            Listed::To(_) | Listed::Unreadable => None,
        }
    }
}

/// The answers one judgement has, for all the rules and all the controls judged
/// in it. It is dropped with the judgement, since a fact kept for a later one may
/// have changed.
///
/// `I` is what tells one control from another, so that a control reached twice
/// is asked once, and `K` a part of it to find it by.
#[derive(Clone, Debug)]
pub struct Table<I, K> {
    known: Known,
    /// Of each control, by its number.
    identities: Vec<I>,
    /// Those with each key, in the order of their numbers.
    by_key: BTreeMap<K, Vec<ControlNumber>>,
    keys: fn(&I) -> Vec<K>,
    same: fn(&I, &I) -> bool,
}

impl<I, K: Ord> Table<I, K> {
    /// A table with no control but the one that has the focus now, if there is
    /// one. `same` is false for a control that nothing tells from another, itself
    /// included. Two that are the same share one of their `keys` at least.
    pub fn new(
        windows_build: Answer<u32>,
        keys: fn(&I) -> Vec<K>,
        same: fn(&I, &I) -> bool,
        focus: Option<I>,
    ) -> Self {
        let mut table = Self {
            known: Known {
                windows_build,
                focus: None,
                controls: Vec::new(),
                nothing: Control::default(),
            },
            identities: Vec::new(),
            by_key: BTreeMap::new(),
            keys,
            same,
        };
        table.known.focus = focus.map(|focus| table.control(focus));
        table
    }

    pub(super) const fn known(&self) -> &Known {
        &self.known
    }

    /// The control that has the focus now.
    #[must_use]
    pub const fn focus(&self) -> Option<ControlNumber> {
        self.known.focus
    }

    /// What tells this control from another, or `None` for a number that
    /// another table gave.
    #[must_use]
    pub fn identity(&self, of: ControlNumber) -> Option<&I> {
        self.identities.get(of.0)
    }

    /// What the control says it is, as far as it was told.
    #[must_use]
    pub fn held(&self, of: ControlNumber) -> HeldFacts {
        let facts = self.known.facts(of);
        HeldFacts {
            role: facts.role,
            states: facts.states,
            name: facts.texts.get(&Text::Name).cloned(),
        }
    }

    /// What was told of a text of the control, `None` for one that nothing told.
    #[must_use]
    pub fn text(&self, of: ControlNumber, text: Text) -> Option<&Answer<Option<String>>> {
        self.known.facts(of).texts.get(&text)
    }

    /// The number of a control, or window, to judge rules for. All that are
    /// read together are judged in one table, so that what is near several of
    /// them is asked once.
    pub fn control(&mut self, identity: I) -> ControlNumber {
        self.number_among(self.identities.len(), identity)
    }

    /// The number of a control, one of the first `among`, or a new one.
    fn number_among(&mut self, among: usize, identity: I) -> ControlNumber {
        let keys = (self.keys)(&identity);
        let is_it = |number: &ControlNumber| {
            let known = self.identities.get(number.0);
            number.0 < among && known.is_some_and(|known| (self.same)(known, &identity))
        };
        let by_each = keys.iter().filter_map(|key| {
            let mut found = self.by_key.get(key)?.iter().copied();
            found.find(is_it)
        });
        if let Some(number) = by_each.min() {
            return number;
        }
        let number = ControlNumber(self.identities.len());
        for key in keys {
            self.by_key.entry(key).or_default().push(number);
        }
        self.identities.push(identity);
        self.known.controls.push(Control::default());
        number
    }

    /// The control that a way led to before, if it is the one found now.
    fn again(&self, led: Led, found: Option<&I>) -> Option<ControlNumber> {
        let before = led.control()?;
        let is_it = (self.same)(self.identity(before)?, found?);
        is_it.then_some(before)
    }

    /// Answers a fact of a control. What a call that failed counts as is
    /// settled here, by who tells it ("Missing, empty and unreadable" in
    /// `docs/design/extension-rules.md`). The first answer stays, so that all
    /// rules are judged by one.
    pub fn tell(&mut self, of: ControlNumber, told: Told) {
        if let Some(control) = self.known.controls.get_mut(of.0) {
            control.facts.tell(told);
        }
    }

    /// Answers a [`Way::One`]: the control there, or `None` if there is none,
    /// or the step failed though the control it starts from answers. Gives its
    /// number, for its facts, or `None` if an earlier answer was another control.
    pub fn reach(
        &mut self,
        from: ControlNumber,
        step: OneStep,
        found: Option<I>,
    ) -> Option<ControlNumber> {
        if let Some(led) = self.known.one(from, step) {
            return self.again(led, found.as_ref());
        }
        let found = found.map(|found| self.control(found));
        let control = self.known.controls.get_mut(from.0)?;
        control.one.insert(step, Led::from(found));
        found
    }

    /// Answers a [`Way::Named`]: the child the control names with that child's
    /// parent, or `None` if it names none. Gives the child's number, for its
    /// facts, or `None` if its parent is another control, when it counts for
    /// nothing, or if an earlier answer was another child.
    pub fn name(
        &mut self,
        from: ControlNumber,
        by: NamedBy,
        found: Option<NamedChild<I>>,
    ) -> Option<ControlNumber> {
        let of = self.identities.get(from.0)?;
        let own = found.filter(|found| {
            let parent = found.parent.as_ref();
            parent.is_some_and(|parent| (self.same)(parent, of))
        });
        let own = own.map(|found| found.child);
        if let Some(led) = self.known.named(from, by) {
            return self.again(led, own.as_ref());
        }
        let own = own.map(|child| self.control(child));
        let control = self.known.controls.get_mut(from.0)?;
        control.named.insert(by, Led::from(own));
        own
    }

    /// Answers a [`Way::Many`], in its order; no control is in `found` twice.
    /// Gives each one's number, for its facts, or none if an earlier answer was
    /// another list.
    pub fn list(
        &mut self,
        from: ControlNumber,
        many: Many,
        found: impl IntoIterator<Item = I>,
        end: End,
    ) -> Vec<ControlNumber> {
        let found: Vec<I> = found.into_iter().collect();
        if let Some(listed) = self.known.control(from).many.get(&many) {
            return self.listed_again(listed, &found);
        }
        // Not compared with each other, since they are known to be several.
        let before = self.identities.len();
        let found = found.into_iter();
        let controls: Vec<ControlNumber> =
            found.map(|one| self.number_among(before, one)).collect();
        match many {
            // What is above the last may be another program's.
            Many::Ancestors => self.parents(from, &controls, None),
            Many::AncestorsPastEdge => {
                let top = (end == End::Whole).then_some(Led::Nowhere);
                self.parents(from, &controls, top);
            }
            Many::Children | Many::ChildrenToActive | Many::ChildrenPast(_) => {}
        }
        let Some(control) = self.known.controls.get_mut(from.0) else {
            return Vec::new();
        };
        let list = List {
            controls: controls.clone(),
            end,
        };
        control.many.insert(many, Listed::To(list));
        controls
    }

    /// The controls of an earlier list, if they are those found now.
    fn listed_again(&self, listed: &Listed, found: &[I]) -> Vec<ControlNumber> {
        let Listed::To(List { controls, .. }) = listed else {
            return Vec::new();
        };
        let mut pairs = controls.iter().zip(found);
        let is_same = controls.len() == found.len()
            && pairs.all(|(before, now)| self.again(Led::To(*before), Some(now)).is_some());
        if is_same {
            controls.clone()
        } else {
            Vec::new()
        }
    }

    /// The parent of a control and of each of its ancestors, as their list
    /// gives them, and what is above the last where that is known.
    fn parents(&mut self, from: ControlNumber, ancestors: &[ControlNumber], last: Option<Led>) {
        let below = std::iter::once(&from).chain(ancestors);
        let above = ancestors.iter().copied().map(Led::To).chain(last);
        for (below, above) in below.zip(above) {
            if let Some(control) = self.known.controls.get_mut(below.0) {
                control.one.entry(OneStep::Parent).or_insert(above);
            }
        }
    }

    /// Ends a round: `answer` puts in the answers to all that was asked, for as
    /// many rules and controls as were judged. What it leaves out is unreadable,
    /// since the control no longer answers, so nothing is asked twice.
    pub fn round(&mut self, asked: Questions, answer: impl FnOnce(&mut Self, &Questions)) {
        answer(self, &asked);
        for question in asked {
            self.settle(question);
        }
    }

    /// Makes a question unreadable if it has no answer.
    fn settle(&mut self, asked: Question) {
        let (from, way) = match asked {
            Question::Fact(of, ask) => return self.tell(of, Told::unreadable(ask)),
            Question::Way(from, way) => (from, way),
            Question::There(from, way, ask) => {
                for of in self.led_to(from, way) {
                    self.tell(of, Told::unreadable(ask));
                }
                return;
            }
        };
        // A whole list of children serves as an answer.
        let is_listed = matches!(way, Way::Many(many) if self.known.many(from, many).is_some());
        let Some(control) = self.known.controls.get_mut(from.0) else {
            return;
        };
        match way {
            Way::One(step) => {
                control.one.entry(step).or_insert(Led::Unreadable);
            }
            Way::Named(by) => {
                control.named.entry(by).or_insert(Led::Unreadable);
            }
            Way::Many(many) if !is_listed => {
                control.many.insert(many, Listed::Unreadable);
            }
            Way::Many(_) => {}
        }
    }

    /// The controls that the answer to this way itself led to, and not those of
    /// a longer list that serves in its place, of which nothing was asked.
    fn led_to(&self, from: ControlNumber, way: Way) -> Vec<ControlNumber> {
        let one = match way {
            Way::One(step) => self.known.one(from, step),
            Way::Named(by) => self.known.named(from, by),
            Way::Many(many) => {
                return match self.known.control(from).many.get(&many) {
                    Some(Listed::To(list)) => list.controls.clone(),
                    Some(Listed::Unreadable) | None => Vec::new(),
                };
            }
        };
        one.and_then(Led::control).into_iter().collect()
    }
}

/// A child that a control named.
#[derive(Clone, Debug)]
pub struct NamedChild<I> {
    /// The child.
    pub child: I,
    /// Its own parent, or `None` if it has none or does not say.
    pub parent: Option<I>,
}
