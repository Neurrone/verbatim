//! The answers one judgement has.

use std::collections::BTreeMap;

use verbatim_model::{ProgramVersion, Role, StateSet};
use verbatim_rule_types::{ControlType, OneStep, Pattern, Presentation, Text};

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
/// question. A `keyed` fact is one of several of its kind.
macro_rules! facts {
    (
        $($(#[doc = $doc:literal])+ $ask:ident, $field:ident: $answer:ty, $price:ident;)+
        keyed
        $($(#[doc = $keyed_doc:literal])+ $keyed:ident($key:ty), $keyed_field:ident: $value:ty;)+
    ) => {
        /// A fact of one control.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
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
                    // Each asks whether the element has the pattern, which
                    // its other facts do not come with.
                    Self::Supports(Pattern::Selection | Pattern::Table) => Price::Nearby,
                    $(Self::$ask => Price::$price,)+
                    $(Self::$keyed(_) => Price::Own,)+
                }
            }
        }
    };
}

facts! {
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
    /// Its window's control id, 0 for none.
    WindowControlId, window_control_id: i32, Own;
    /// Its role.
    Role, role: Role, Own;
    /// Its states.
    States, states: StateSet, Own;
    /// What it is there for.
    Presentation, presentation: Presentation, Own;
    /// Whether it fills its window.
    IsWindowContent, is_window_content: bool, Own;
    /// UI Automation's type of it.
    ControlType, control_type: ControlType, Own;
    /// Its `IAccessible2` attributes, by their names.
    Attributes, attributes: BTreeMap<String, String>, Own;
    /// Whether it is the committed focus.
    IsCurrentFocus, is_current_focus: bool, Own;
    /// Whether the committed focus is in its window.
    InCurrentFocusWindow, in_current_focus_window: bool, Own;
    /// Whether its window has the keyboard focus of its own thread.
    WindowFocused, window_focused: bool, Own;
    /// Whether it says that something inside it has the focus.
    FocusInside, focus_inside: bool, Nearby;
    /// The version of the program that owns its window, if it has one.
    ApplicationVersion, application_version: Option<ProgramVersion>, Version;

    keyed

    /// One of its texts.
    Text(Text), texts: Option<String>;
    /// Whether it offers this UI Automation pattern.
    Supports(Pattern), supports: bool;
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

/// Where a way to one control led.
#[derive(Clone, Copy, Debug)]
pub(super) enum Led {
    /// To this one.
    To(ControlNumber),
    /// To none.
    Nowhere,
}

impl Led {
    fn from(found: Option<ControlNumber>) -> Self {
        found.map_or(Self::Nowhere, Self::To)
    }

    const fn control(self) -> Option<ControlNumber> {
        match self {
            Self::To(control) => Some(control),
            Self::Nowhere => None,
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
    many: BTreeMap<Many, List>,
}

/// The answers, without what tells one control from another.
#[derive(Clone, Debug)]
pub(super) struct Known {
    pub(super) windows_build: u32,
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

    pub(super) fn many(&self, of: ControlNumber, many: Many) -> Option<&List> {
        let lists = &self.control(of).many;
        match many {
            Many::Ancestors | Many::Children => lists.get(&many),
            // The whole list serves as well.
            Many::ChildrenToActive | Many::ChildrenPast(_) => {
                lists.get(&Many::Children).or_else(|| lists.get(&many))
            }
        }
    }
}

/// The answers one judgement has, for all the rules judged in it. It is dropped
/// with the judgement, since a fact kept for a later one may have changed.
///
/// `I` is what tells one control from another, so that a control reached twice
/// is asked once.
#[derive(Clone, Debug)]
pub struct Table<I> {
    known: Known,
    /// Of each control, by its number.
    identities: Vec<I>,
    same: fn(&I, &I) -> bool,
}

impl<I> Table<I> {
    /// A table of the control or window judged, with nothing known of it.
    /// `focus` is the control that has the focus now, if there is one. `same`
    /// is false for a control that nothing tells from another, itself included.
    pub fn new(windows_build: u32, same: fn(&I, &I) -> bool, own: I, focus: Option<I>) -> Self {
        let mut table = Self {
            known: Known {
                windows_build,
                focus: None,
                controls: Vec::new(),
                nothing: Control::default(),
            },
            identities: Vec::new(),
            same,
        };
        table.add(own);
        table.known.focus = focus.map(|focus| table.number(focus));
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

    /// Adds a control that is not in the table.
    fn add(&mut self, identity: I) -> ControlNumber {
        let number = ControlNumber(self.identities.len());
        self.identities.push(identity);
        self.known.controls.push(Control::default());
        number
    }

    /// The number of a control, one of the first `among`, or a new one.
    fn number_among(&mut self, among: usize, identity: I) -> ControlNumber {
        let mut known = self.identities.iter().take(among);
        match known.position(|known| (self.same)(known, &identity)) {
            Some(number) => ControlNumber(number),
            None => self.add(identity),
        }
    }

    fn number(&mut self, identity: I) -> ControlNumber {
        self.number_among(self.identities.len(), identity)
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

    /// Answers a [`Way::One`]: the control there, or `None` if there is none
    /// or the step failed. Gives its number, for its facts.
    pub fn reach(
        &mut self,
        from: ControlNumber,
        step: OneStep,
        found: Option<I>,
    ) -> Option<ControlNumber> {
        let found = found.map(|found| self.number(found));
        let control = self.known.controls.get_mut(from.0)?;
        let led = control.one.entry(step).or_insert(Led::from(found));
        led.control()
    }

    /// Answers a [`Way::Named`]: the child the control names with that child's
    /// parent, or `None` if it names none. Gives the child's number, for its
    /// facts, or `None` if its parent is another control, when it counts for
    /// nothing.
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
        let own = own.map(|found| self.number(found.child));
        let control = self.known.controls.get_mut(from.0)?;
        let led = control.named.entry(by).or_insert(Led::from(own));
        led.control()
    }

    /// Answers a [`Way::Many`], in its order; no control is in `found` twice.
    /// Gives each one's number, for its facts.
    pub fn list(
        &mut self,
        from: ControlNumber,
        many: Many,
        found: impl IntoIterator<Item = I>,
        end: End,
    ) -> Vec<ControlNumber> {
        // Not compared with each other, which for a list of 1,000 would be half
        // a million times.
        let before = self.identities.len();
        let found = found.into_iter();
        let controls: Vec<ControlNumber> =
            found.map(|one| self.number_among(before, one)).collect();
        if many == Many::Ancestors {
            self.parents(from, &controls, end);
        }
        let Some(control) = self.known.controls.get_mut(from.0) else {
            return Vec::new();
        };
        let list = List { controls, end };
        control.many.entry(many).or_insert(list).controls.clone()
    }

    /// The parent of a control and of each of its ancestors, as their list
    /// gives them.
    fn parents(&mut self, from: ControlNumber, ancestors: &[ControlNumber], end: End) {
        let below = std::iter::once(&from).chain(ancestors);
        let last = (end == End::Whole).then_some(Led::Nowhere);
        let above = ancestors.iter().copied().map(Led::To).chain(last);
        for (below, above) in below.zip(above) {
            if let Some(control) = self.known.controls.get_mut(below.0) {
                control.one.entry(OneStep::Parent).or_insert(above);
            }
        }
    }

    /// Ends a round: what of `asked` has no answer gets none, so that nothing is
    /// asked twice. A fact is unreadable, and a way leads nowhere.
    pub fn settle(&mut self, asked: &Questions) {
        for question in asked.iter() {
            match question {
                Question::Fact(of, ask) => self.tell(of, Told::unreadable(ask)),
                Question::Way(from, Way::One(step)) => {
                    self.reach(from, step, None);
                }
                Question::Way(from, Way::Named(by)) => {
                    self.name(from, by, None);
                }
                Question::Way(from, Way::Many(many)) => {
                    self.list(from, many, [], End::Unread);
                }
                Question::There(from, way, ask) => {
                    for of in self.led_to(from, way) {
                        self.tell(of, Told::unreadable(ask));
                    }
                }
            }
        }
    }

    /// The controls a way that was answered led to.
    fn led_to(&self, from: ControlNumber, way: Way) -> Vec<ControlNumber> {
        let one = match way {
            Way::One(step) => self.known.one(from, step),
            Way::Named(by) => self.known.named(from, by),
            Way::Many(many) => {
                let list = self.known.many(from, many);
                return list.map_or_else(Vec::new, |list| list.controls.clone());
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
