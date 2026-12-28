//! A rule as it is applied. Every type here holds only what the load checks
//! allow; what no type can say, a field's or variant's docs do.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use verbatim_model::Backend;
use verbatim_model::class::NonEmptyString;

use crate::event::{Event, FocusEvent};
use crate::names::{
    Behaviour, ControlType, Fact, Pattern, Presentation, Property, Relative, SpokenText, Text,
    Transform,
};
use crate::planned::{RoleName, StateName};
use crate::refusal::Parsed;
use crate::values::{NumberTest, TextTest, VersionTest};

/// A list that is never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OneOrMore<T> {
    // Boxed, so that a matcher can hold matchers.
    first: Box<T>,
    rest: Vec<T>,
}

impl<T> OneOrMore<T> {
    /// The list, or `None` if there is nothing to hold.
    pub(crate) fn new(items: impl IntoIterator<Item = T>) -> Option<Self> {
        let mut items = items.into_iter();
        let first = Box::new(items.next()?);
        Some(Self {
            first,
            rest: items.collect(),
        })
    }

    /// The list of this alone.
    pub(crate) fn one(item: T) -> Self {
        Self {
            first: Box::new(item),
            rest: Vec::new(),
        }
    }

    /// Every item through `read`, each one's mistake recorded.
    pub(crate) fn parse<U>(self, mut read: impl FnMut(T) -> Parsed<U>) -> Parsed<OneOrMore<U>> {
        let first = read(*self.first);
        let rest: Vec<Parsed<U>> = self.rest.into_iter().map(read).collect();
        Ok(OneOrMore {
            first: Box::new(first?),
            rest: rest.into_iter().collect::<Parsed<_>>()?,
        })
    }

    pub(crate) fn into_first(self) -> T {
        *self.first
    }

    /// Each of them: a list's in the file's order, and the facts of one table by
    /// their names' alphabetical order, since `toml` keeps no other.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        std::iter::once(&*self.first).chain(&self.rest)
    }
}

/// One rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// Its name, once in its file.
    pub id: NonEmptyString,
    /// What it is about and does.
    pub about: About,
}

/// What a rule is about, which its action says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    /// A window, before anything is read from it.
    Window(WindowRule),
    /// An event.
    Event(EventRule),
    /// A control.
    Control {
        /// The interfaces it is judged for.
        backends: Backends,
        /// The controls it changes. It names a fact that only one
        /// interface has only if `backends` is that one.
        when: Matcher<RuleFact>,
        /// What it changes, copying a text that only UI Automation has only
        /// if `backends` is that one.
        changes: Box<Changes>,
    },
}

/// The interfaces a rule covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backends {
    /// The one it names.
    Only(Backend),
    /// UI Automation and MSAA, for a rule that names none; never one
    /// Verbatim adds later.
    Both,
}

impl Backends {
    /// Each of them.
    #[must_use]
    pub const fn each(self) -> &'static [Backend] {
        match self {
            Self::Only(Backend::Uia) => &[Backend::Uia],
            Self::Only(Backend::Msaa) => &[Backend::Msaa],
            Self::Both => &[Backend::Uia, Backend::Msaa],
        }
    }
}

/// Facts that must hold together. A question that cannot be answered, or a
/// control that no longer answers, makes its [`Matcher::Fact`] false, and so
/// a [`Matcher::Not`] around it true. A rule that looks at more than
/// [`MOST_CONTROLS_SEEN`] controls has no answer at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Matcher<F> {
    /// This one.
    Fact(F),
    /// Every one of these.
    All(OneOrMore<Self>),
    /// At least one of these.
    Any(OneOrMore<Self>),
    /// Not this.
    Not(Box<Self>),
}

/// A rule on a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowRule {
    /// Read the window through this interface.
    ReadWith {
        /// The interface.
        backend: Backend,
        /// The windows.
        when: Matcher<WindowFact>,
    },
    /// Take a part of the real class as the class.
    TakePart {
        /// The part.
        part: ClassPart,
        /// The real class.
        when: Matcher<OneOrMore<TextTest>>,
    },
    /// See another class in place of the window's.
    Rename {
        /// The class to see.
        class: NonEmptyString,
        /// Which name [`RenameFact::Class`] tests, every one in `when`; there
        /// is always at least one.
        step: ClassStep,
        /// The windows.
        when: Matcher<RenameFact>,
    },
}

/// The part of a class name to take: from the first place `after` occurs,
/// to the last place `before` occurs in what follows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClassPart {
    /// What follows this.
    After(NonEmptyString),
    /// What is before this.
    Before(NonEmptyString),
    /// What is between them.
    Between {
        /// The mark before the part.
        after: NonEmptyString,
        /// The mark behind it.
        before: NonEmptyString,
    },
}

/// Which name a [`WindowRule::Rename`] tests, and so when it is judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassStep {
    /// The real name, before any part is taken.
    Raw,
    /// The name after a part is taken, or the real one if none was.
    Unwrapped,
}

/// Which window's class a fact is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowClass {
    /// The window's own, after the rules that rename it.
    Own,
    /// Its real one.
    Raw,
    /// Its parent window's, after the rules that rename it.
    Parent,
    /// Its top-level window's, after the rules that rename it.
    TopLevel,
}

/// A fact Windows gives of a window without asking the application. Every
/// test of one value must hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowFact {
    /// A class.
    Class(WindowClass, OneOrMore<TextTest>),
    /// There is no parent window.
    MissingParentClass,
    /// The window's control id, 0 for a window without one.
    ControlId(OneOrMore<NumberTest>),
    /// Windows' build.
    WindowsVersion(OneOrMore<NumberTest>),
    /// The program's version; a program with none matches no test.
    ApplicationVersion(OneOrMore<VersionTest>),
    /// The program has no version.
    MissingApplicationVersion,
}

/// What a [`WindowRule::Rename`] can test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameFact {
    /// The name its [`ClassStep`] says.
    Class(OneOrMore<TextTest>),
    /// See [`WindowFact::ControlId`].
    ControlId(OneOrMore<NumberTest>),
    /// See [`WindowFact::WindowsVersion`].
    WindowsVersion(OneOrMore<NumberTest>),
    /// See [`WindowFact::ApplicationVersion`].
    ApplicationVersion(OneOrMore<VersionTest>),
    /// See [`WindowFact::MissingApplicationVersion`].
    MissingApplicationVersion,
}

/// A test of a fact that holds several names at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetTest<T> {
    /// It holds at least one of these.
    AnyOf(OneOrMore<T>),
    /// It holds every one of these.
    AllOf(OneOrMore<T>),
}

/// A fact of one `IAccessible2` attribute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributeFact {
    /// The attribute, whose names are open.
    pub name: String,
    /// What must hold of it.
    pub test: AttributeTest,
}

/// A test of an attribute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttributeTest {
    /// Its text passes every one of these; one that is not there passes
    /// none.
    Text(OneOrMore<TextTest>),
    /// The control does not have it.
    Missing,
    /// It is missing, empty, or only Unicode white space.
    Blank,
}

/// How many other controls a rule may look at when it is judged, whichever
/// steps lead to them, and its action's among them. A rule that needs more
/// does nothing, whatever `not` stands around it, and the log names the rule
/// and the control.
pub const MOST_CONTROLS_SEEN: u16 = 1000;

/// How many children a control has, as a rule tests it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChildCount(u16);

impl ChildCount {
    /// This count, or `None` for one that the children seen cannot prove: a
    /// control with [`MOST_CONTROLS_SEEN`] of them may have more.
    pub(crate) fn new(count: i64) -> Option<Self> {
        let count = u16::try_from(count).ok()?;
        (count < MOST_CONTROLS_SEEN).then_some(Self(count))
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

/// A fact of one control, or of its window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjectFact {
    /// One of its window's.
    Window(WindowFact),
    /// Its role is one of these.
    Role(OneOrMore<RoleName>),
    /// Its states.
    States(OneOrMore<SetTest<StateName>>),
    /// One of its texts.
    Text(Text, OneOrMore<TextTest>),
    /// It has no such text. A name or description is only ever missing in
    /// MSAA.
    Missing(SpokenText),
    /// The text is missing, empty, or only Unicode white space.
    Blank(Text),
    /// What it is there for.
    Presentation(OneOrMore<Presentation>),
    /// It fills its window.
    IsWindowContent,
    /// It has exactly this many of the children [`Relative::Child`] looks
    /// at. None matches when they cannot be read.
    ChildCount(ChildCount),
    /// UI Automation's control type is one of these.
    ControlType(OneOrMore<ControlType>),
    /// The UI Automation patterns it offers.
    Supports(OneOrMore<SetTest<Pattern>>),
    /// One of its `IAccessible2` attributes.
    Attribute(AttributeFact),
}

/// A nearby control, whose facts are an `F`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step<F> {
    /// There is one, and this holds of it: for an ancestor or child, of any
    /// one of them.
    Is(Relative, Box<Matcher<F>>),
    /// There is none.
    Missing(Relative),
}

/// A fact of a nearby control, from which one step more is allowed, to a
/// control whose facts are an `F`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NearFact<F> {
    /// One of the control itself.
    Object(ObjectFact),
    /// One of a control near it.
    Step(Step<F>),
}

/// A fact of a control one step away, from which two steps more are
/// allowed: three in all.
pub type FirstStepFact = NearFact<NearFact<ObjectFact>>;

/// What a rule on a control can test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleFact {
    /// A fact of the control itself.
    Object(ObjectFact),
    /// One of a control near it.
    Step(Step<FirstStepFact>),
    /// One of the control that has the focus now.
    CurrentFocus(FocusTest),
}

/// A test of the control that has the focus now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FocusTest {
    /// There is one, and this holds of it.
    Is(Box<Matcher<ObjectFact>>),
    /// There is none.
    Missing,
}

/// What a rule on an event can test. The event's kind is in its
/// [`EventAction`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventRuleFact {
    /// A fact of the event's control.
    Control(RuleFact),
    /// One the event carries beside its control's.
    Event(EventFact),
    /// The object is the committed focus.
    IsCurrentFocus,
    /// The committed focus is in the object's window.
    InCurrentFocusWindow,
    /// The object says that something inside it has the focus.
    FocusInside,
    /// The object's window has the keyboard focus of its own thread.
    WindowFocused,
}

/// A fact only an event has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventFact {
    /// The property that changed is one of these.
    Property(OneOrMore<Property>),
    /// A notification's activity.
    Activity(OneOrMore<TextTest>),
    /// The activity is empty or only white space.
    BlankActivity,
    /// The MSAA object id, -4 for an event about the window itself.
    ObjectId(OneOrMore<NumberTest>),
    /// The MSAA child id.
    ChildId(OneOrMore<NumberTest>),
}

/// A rule on an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventRule {
    /// What it does, to which events.
    pub action: EventAction,
    /// What must hold of them, or `None` for a rule on every one. It names
    /// only facts every one of those events has when the rule is judged
    /// ([`Rule::moments`]), so one that only a single backend has only if
    /// they are all of that backend.
    pub when: Option<Matcher<EventRuleFact>>,
}

/// What a rule does to an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventAction {
    /// The event never happened.
    Refuse(OneOrMore<Event>),
    /// It is taken although Verbatim leaves out others like it.
    Accept(OneOrMore<Event>),
    /// How a new focus is taken.
    Focus(FocusAction, OneOrMore<FocusEvent>),
    /// For an MSAA focus: the content of a window inside the control's
    /// takes its place if that window has the keyboard focus.
    UseInnerWindow,
}

/// What a rule does to an event that moves the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusAction {
    /// The focus moves, and the control itself is not announced.
    Silent,
    /// The same, but braille shows the control.
    SilentInSpeech,
    /// It need not say that it is focused.
    TrustFocus,
    /// The same ids do not make it a repeat.
    AllowRepeat,
}

/// What a rule changes of a control. Only [`load`](crate::load) makes one,
/// with at least one change; a copy that a caller alters is not checked
/// again.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Changes {
    /// Its name, value and description.
    pub texts: BTreeMap<SpokenText, TextChange>,
    /// Its role; a [`RoleName::Planned`] is one a rule may name before
    /// Verbatim can speak it.
    pub role: Option<RoleName>,
    /// What it is there for.
    pub presentation: Option<Presentation>,
    /// Its level.
    pub level: Option<LevelChange>,
    /// Whether it is announced when the focus enters it.
    pub announced_as_container: Option<bool>,
    /// Whether its position, "2 of 5", is left out.
    pub clears_position: bool,
    /// Its states.
    pub states: BTreeMap<StateName, Change>,
    /// Its behaviours; never both kinds of editable text added.
    pub behaviours: BTreeMap<Behaviour, Change>,
    /// The control a focus on it goes to instead; it stays if there is none.
    pub redirect_focus: Option<ControlPath>,
}

impl Changes {
    /// No change yet, for the parser to add to.
    pub(crate) const fn none() -> Self {
        Self {
            texts: BTreeMap::new(),
            role: None,
            presentation: None,
            level: None,
            announced_as_container: None,
            clears_position: false,
            states: BTreeMap::new(),
            behaviours: BTreeMap::new(),
            redirect_focus: None,
        }
    }
}

/// Another control, as an action names it: from one to three steps. A
/// [`Relative::Ancestor`] or [`Relative::Child`] in it is the one the match
/// found, the nearest ancestor or the first child of which all its
/// conditions hold: the match names that path exactly once, outside `not`
/// and `any-of`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlPath(pub(crate) OneOrMore<Relative>);

impl ControlPath {
    /// The steps, from the rule's control on.
    pub fn steps(&self) -> impl Iterator<Item = Relative> {
        self.0.iter().copied()
    }
}

/// Whether a rule adds something or takes it away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// It is there, whatever the application said.
    Add,
    /// It is not.
    Remove,
}

/// What a rule makes of one text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextChange {
    /// Nothing to say.
    Clear,
    /// The application's own text, tidied.
    Transform(Transform),
    /// Another text, then tidied if the rule says so.
    Set(TextSource, Option<Transform>),
}

/// Where a new text comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextSource {
    /// The rule itself, whatever the user's language.
    Written(NonEmptyString),
    /// Another text of the same control, never the one being set.
    Own(Text),
    /// A text of the control at this path.
    Of(ControlPath, Text),
}

/// What a rule makes the level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LevelChange {
    /// This number.
    To(NonZeroU64),
    /// The number this raw name or value is, if it is one.
    From(TextSource),
}

/// Something a rule asks of a control or event, for the checks and for
/// what the rule costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Used {
    Fact(Fact),
    Pattern(Pattern),
    Relative(Relative),
    CurrentFocus,
}

/// What a fact asks for, everything inside it included.
pub(crate) trait Uses {
    fn uses(&self, see: &mut dyn FnMut(Used));
}

impl<F: Uses> Uses for Matcher<F> {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        match self {
            Self::Fact(fact) => fact.uses(see),
            Self::All(each) | Self::Any(each) => each.iter().for_each(|one| one.uses(see)),
            Self::Not(inner) => inner.uses(see),
        }
    }
}

impl Uses for WindowFact {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        see(Used::Fact(match self {
            Self::Class(WindowClass::Own, _) => Fact::WindowClass,
            Self::Class(WindowClass::Raw, _) => Fact::RawWindowClass,
            Self::Class(WindowClass::Parent, _) | Self::MissingParentClass => {
                Fact::ParentWindowClass
            }
            Self::Class(WindowClass::TopLevel, _) => Fact::TopLevelWindowClass,
            Self::ControlId(_) => Fact::ControlId,
            Self::WindowsVersion(_) => Fact::WindowsVersion,
            Self::ApplicationVersion(_) | Self::MissingApplicationVersion => {
                Fact::ApplicationVersion
            }
        }));
    }
}

impl Uses for ObjectFact {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        see(Used::Fact(match self {
            Self::Window(fact) => return fact.uses(see),
            Self::Supports(tests) => {
                for test in tests.iter() {
                    let (SetTest::AnyOf(patterns) | SetTest::AllOf(patterns)) = test;
                    patterns.iter().for_each(|each| see(Used::Pattern(*each)));
                }
                return;
            }
            Self::Role(_) => Fact::Role,
            Self::States(_) => Fact::States,
            Self::Text(text, _) | Self::Blank(text) => text.fact(),
            Self::Missing(text) => Text::from(*text).fact(),
            Self::Presentation(_) => Fact::Presentation,
            Self::IsWindowContent => Fact::IsWindowContent,
            Self::ChildCount(_) => Fact::ChildCount,
            Self::ControlType(_) => Fact::ControlType,
            Self::Attribute(_) => Fact::Attributes,
        }));
    }
}

impl<F: Uses> Uses for Step<F> {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        match self {
            Self::Is(relative, matcher) => {
                see(Used::Relative(*relative));
                matcher.uses(see);
            }
            Self::Missing(relative) => see(Used::Relative(*relative)),
        }
    }
}

impl<F: Uses> Uses for NearFact<F> {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        match self {
            Self::Object(fact) => fact.uses(see),
            Self::Step(step) => step.uses(see),
        }
    }
}

impl Uses for RuleFact {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        match self {
            Self::Object(fact) => fact.uses(see),
            Self::Step(step) => step.uses(see),
            Self::CurrentFocus(test) => {
                see(Used::CurrentFocus);
                match test {
                    FocusTest::Is(matcher) => matcher.uses(see),
                    FocusTest::Missing => {}
                }
            }
        }
    }
}

impl Uses for EventRuleFact {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        see(Used::Fact(match self {
            Self::Control(fact) => return fact.uses(see),
            Self::Event(EventFact::Property(_)) => Fact::Property,
            Self::Event(EventFact::Activity(_) | EventFact::BlankActivity) => Fact::Activity,
            Self::Event(EventFact::ObjectId(_)) => Fact::ObjectId,
            Self::Event(EventFact::ChildId(_)) => Fact::ChildId,
            Self::IsCurrentFocus => Fact::IsCurrentFocus,
            Self::InCurrentFocusWindow => Fact::InCurrentFocusWindow,
            Self::FocusInside => Fact::FocusInside,
            Self::WindowFocused => Fact::WindowFocused,
        }));
    }
}
