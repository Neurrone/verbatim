//! A rule as it is applied. Every type here holds only what the load checks
//! allow; what no type can say, a field's or variant's docs do.

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use verbatim_model::Backend;
use verbatim_model::class::NonEmptyString;
use verbatim_model::required::present;

use crate::event::{Event, FocusEvent};
use crate::ids::RuleId;
use crate::list::OneOrMore;
use crate::names::{
    Behaviour, ControlType, MsaaKind, Pattern, Presentation, Property, Relative, SpokenText, Text,
    Transform, UiaKind,
};
use crate::planned::{RoleName, StateName};
use crate::values::{NumberTest, TextTest, VersionTest};

/// One rule, which is about a window, an event or a control: `R` is its
/// [`WindowRule`], [`EventRule`] or [`ControlRule`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule<R> {
    /// Its name, once in its file, whatever the kinds of the others.
    pub id: RuleId,
    /// What it is about and does.
    pub rule: R,
}

/// A rule on a control.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlRule {
    /// The interfaces it is judged for.
    pub backends: Backends,
    /// The controls it changes. It names a fact that only one interface has
    /// only if `backends` is that one.
    pub when: Matcher<RuleFact>,
    /// What it changes, copying a text that only UI Automation has only if
    /// `backends` is that one.
    pub changes: Changes,
}

/// The interfaces a rule covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClassStep {
    /// The real name, before any part is taken.
    Raw,
    /// The name after a part is taken, or the real one if none was.
    Unwrapped,
}

/// Which window's class a fact is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// A fact of a class.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClassFact {
    /// This window's passes every one of these.
    Is(WindowClass, OneOrMore<TextTest>),
    /// There is no parent window.
    MissingParent,
}

/// A fact Windows gives of a window without asking the application. Every
/// test of one value must hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowFact {
    /// One of a class.
    Class(ClassFact),
    /// The window's control id, 0 for a window without one.
    WindowControlId(OneOrMore<NumberTest>),
    /// Windows' build.
    WindowsBuild(OneOrMore<NumberTest>),
    /// The program's version; a program with none matches no test.
    ApplicationVersion(OneOrMore<VersionTest>),
    /// The program has no version.
    MissingApplicationVersion,
}

/// What a [`WindowRule::Rename`] can test.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenameFact {
    /// The name its [`ClassStep`] says.
    Class(OneOrMore<TextTest>),
    /// See [`WindowFact::WindowControlId`].
    WindowControlId(OneOrMore<NumberTest>),
    /// See [`WindowFact::WindowsBuild`].
    WindowsBuild(OneOrMore<NumberTest>),
    /// See [`WindowFact::ApplicationVersion`].
    ApplicationVersion(OneOrMore<VersionTest>),
    /// See [`WindowFact::MissingApplicationVersion`].
    MissingApplicationVersion,
}

/// A test of a fact that holds several names at once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SetTest<T> {
    /// It holds at least one of these.
    AnyOf(OneOrMore<T>),
    /// It holds every one of these.
    AllOf(OneOrMore<T>),
}

/// A fact of one `IAccessible2` attribute.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttributeFact {
    /// The attribute, whose names are open.
    pub name: String,
    /// What must hold of it.
    pub test: AttributeTest,
}

/// A test of an attribute.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct ChildCount(u16);

impl ChildCount {
    /// This count, or `None` for one that the children seen cannot prove: a
    /// control with [`MOST_CONTROLS_SEEN`] of them may have more.
    #[must_use]
    pub fn new(count: u16) -> Option<Self> {
        (count < MOST_CONTROLS_SEEN).then_some(Self(count))
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl TryFrom<u16> for ChildCount {
    type Error = &'static str;

    fn try_from(count: u16) -> Result<Self, Self::Error> {
        Self::new(count).ok_or("more children than a rule can count")
    }
}

impl From<ChildCount> for u16 {
    fn from(count: ChildCount) -> Self {
        count.get()
    }
}

/// A fact of one control, or of its window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step<F> {
    /// There is one, and this holds of it: for an ancestor or child, of any
    /// one of them.
    Is(Relative, Box<Matcher<F>>),
    /// There is none.
    Missing(Relative),
}

/// A fact of a nearby control, from which one step more is allowed, to a
/// control whose facts are an `F`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleFact {
    /// A fact of the control itself.
    Object(ObjectFact),
    /// One of a control near it.
    Step(Step<FirstStepFact>),
    /// One of the control that has the focus now.
    CurrentFocus(FocusTest),
}

/// A test of the control that has the focus now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FocusTest {
    /// There is one, and this holds of it.
    Is(Box<Matcher<ObjectFact>>),
    /// There is none.
    Missing,
}

/// What a rule on an event can test. The event's kind is in its
/// [`EventAction`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRule {
    /// What it does, to which events.
    pub action: EventAction,
    /// What must hold of them, or `None` for a rule on every one. It names
    /// only facts every one of those events has when the rule is judged
    /// (`Judged::moments` in `verbatim-extension-rules`), so one that
    /// only a single backend has only if they are all of that backend.
    #[serde(deserialize_with = "present")]
    pub when: Option<Matcher<EventRuleFact>>,
}

/// What a rule does to an event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventAction {
    /// The event never happened.
    Refuse(OneOrMore<Event>),
    /// It is taken although Verbatim leaves out others like it.
    AllowAnySource(OneOrMore<Event>),
    /// How a new focus is taken.
    Focus(FocusAction, OneOrMore<FocusEvent>),
    /// For an MSAA focus: the content of a window inside the control's
    /// takes its place if that window has the keyboard focus.
    UseInnerWindow,
    /// For a focus these interfaces report: the control at this path takes
    /// it instead. It stays if there is none.
    RedirectFocus(ControlPath, Backends),
}

impl EventAction {
    /// The events it is about.
    #[must_use]
    pub fn events(&self) -> Vec<Event> {
        match self {
            Self::Refuse(events) | Self::AllowAnySource(events) => events.iter().copied().collect(),
            Self::Focus(_, events) => events.iter().map(|event| event.event()).collect(),
            Self::UseInnerWindow => vec![Event::Msaa(MsaaKind::Focus)],
            Self::RedirectFocus(_, backends) => {
                let each = backends.each().iter();
                each.map(|backend| match backend {
                    Backend::Uia => Event::Uia(UiaKind::Focus),
                    Backend::Msaa => Event::Msaa(MsaaKind::Focus),
                })
                .collect()
            }
        }
    }
}

/// What a rule does to an event that moves the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// What a rule changes of a control, before [`Changes::new`] has checked it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changed {
    /// Its name, value and description.
    pub texts: BTreeMap<SpokenText, TextChange>,
    /// Its role; a [`RoleName::Planned`] is one a rule may name before
    /// Verbatim can speak it.
    #[serde(deserialize_with = "present")]
    pub role: Option<RoleName>,
    /// What it is there for.
    #[serde(deserialize_with = "present")]
    pub presentation: Option<Presentation>,
    /// Its level.
    #[serde(deserialize_with = "present")]
    pub level: Option<LevelChange>,
    /// Whether it is announced when the focus enters it.
    #[serde(deserialize_with = "present")]
    pub announced_as_container: Option<bool>,
    /// Whether its position, "2 of 5", is left out.
    pub clears_position: bool,
    /// Its states.
    pub states: BTreeMap<StateName, Change>,
    /// Its behaviours.
    pub behaviours: BTreeMap<Behaviour, Change>,
}

/// What a rule changes of a control: at least one thing, never both kinds of
/// editable text added, and no text set from itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Changed", into = "Changed")]
pub struct Changes(Changed);

/// Why no rule can make some changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoSuchChange {
    /// There is none.
    Nothing,
    /// They add both kinds of editable text.
    BothEditableTexts,
    /// A text is set from itself.
    TextFromItself,
}

/// In words that follow the action's name.
impl fmt::Display for NoSuchChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Nothing => "changes nothing",
            Self::BothEditableTexts => {
                "adds both kinds of `editable-text`; a control has at most one"
            }
            Self::TextFromItself => "sets a text from itself",
        })
    }
}

impl Changes {
    /// These changes.
    ///
    /// # Errors
    ///
    /// Why no rule can make them.
    pub fn new(changed: Changed) -> Result<Self, NoSuchChange> {
        let adds = |behaviour| changed.behaviours.get(behaviour) == Some(&Change::Add);
        let from_itself = |(text, change): (&SpokenText, &TextChange)| matches!(change, TextChange::Set(TextSource::Own(own), _) if *own == Text::from(*text));
        if changed == Changed::default() {
            Err(NoSuchChange::Nothing)
        } else if adds(&Behaviour::EditableText)
            && adds(&Behaviour::EditableTextWithoutSelectionEvents)
        {
            Err(NoSuchChange::BothEditableTexts)
        } else if changed.texts.iter().any(from_itself) {
            Err(NoSuchChange::TextFromItself)
        } else {
            Ok(Self(changed))
        }
    }

    /// Each of them.
    #[must_use]
    pub const fn get(&self) -> &Changed {
        &self.0
    }
}

impl TryFrom<Changed> for Changes {
    type Error = NoSuchChange;

    fn try_from(changed: Changed) -> Result<Self, Self::Error> {
        Self::new(changed)
    }
}

impl From<Changes> for Changed {
    fn from(changes: Changes) -> Self {
        changes.0
    }
}

/// How many steps lead from a rule's control to the farthest it can name.
pub const MOST_STEPS: u8 = 3;

/// Another control, as an action names it: from one to [`MOST_STEPS`] steps. A
/// [`Relative::Ancestor`] or [`Relative::Child`] in it is the one the match
/// found, the nearest ancestor or the first child of which all its
/// conditions hold: the match names that path exactly once, outside `not`
/// and `any-of`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "OneOrMore<Relative>", into = "OneOrMore<Relative>")]
pub struct ControlPath(OneOrMore<Relative>);

impl ControlPath {
    /// The path of these steps, or `None` for too many.
    #[must_use]
    pub fn new(steps: OneOrMore<Relative>) -> Option<Self> {
        (steps.iter().count() <= usize::from(MOST_STEPS)).then_some(Self(steps))
    }

    /// The steps, from the rule's control on.
    pub fn steps(&self) -> impl Iterator<Item = Relative> {
        self.0.iter().copied()
    }
}

impl TryFrom<OneOrMore<Relative>> for ControlPath {
    type Error = &'static str;

    fn try_from(steps: OneOrMore<Relative>) -> Result<Self, Self::Error> {
        Self::new(steps).ok_or("a path of more steps than a rule can name")
    }
}

impl From<ControlPath> for OneOrMore<Relative> {
    fn from(path: ControlPath) -> Self {
        path.0
    }
}

/// Whether a rule adds something or takes it away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Change {
    /// It is there, whatever the application said.
    Add,
    /// It is not.
    Remove,
}

/// What a rule makes of one text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextChange {
    /// Nothing to say.
    Clear,
    /// The application's own text, tidied.
    Transform(Transform),
    /// Another text, then tidied if the rule says so.
    Set(TextSource, Option<Transform>),
}

/// Where a new text comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextSource {
    /// The rule itself, whatever the user's language.
    Written(NonEmptyString),
    /// Another text of the same control, never the one being set.
    Own(Text),
    /// A text of the control at this path.
    Of(ControlPath, Text),
}

/// What a rule makes the level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LevelChange {
    /// This number.
    To(NonZeroU64),
    /// The number this raw name or value is, if it is one.
    From(TextSource),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether this is an `T` on the wire.
    fn reads<T: serde::de::DeserializeOwned>(written: &str) -> bool {
        serde_json::from_str::<T>(written).is_ok()
    }

    #[test]
    fn what_no_rule_can_hold_does_not_decode() {
        assert!(reads::<OneOrMore<u8>>("[1]") && !reads::<OneOrMore<u8>>("[]"));
        assert!(reads::<ChildCount>("999") && !reads::<ChildCount>("1000"));
        assert!(reads::<ControlPath>(r#"["Ancestor", "Child", "Child"]"#));
        assert!(!reads::<ControlPath>(
            r#"["Child", "Child", "Child", "Child"]"#
        ));
        assert!(!reads::<ControlPath>("[]"));
        assert!(reads::<RoleName>(r#""list-item""#) && !reads::<RoleName>(r#""listitem""#));
        // A state the model lacks is one, and never a role.
        assert!(reads::<StateName>(r#""clickable""#) && !reads::<RoleName>(r#""clickable""#));
        assert!(reads::<RuleId>(r#""a""#) && !reads::<RuleId>(r#""""#));
        let word = reads::<crate::Word>;
        assert!(word(r#""a""#) && !word(r#""a b""#) && !word(r#""""#));
        let program = reads::<crate::ProgramName>;
        assert!(program(r#""code""#) && !program(r#""code.exe""#) && !program(r#""any""#));
        // A rule for every event says so.
        let on_every = r#"{"action": "UseInnerWindow", "when": null}"#;
        assert!(reads::<EventRule>(on_every));
        assert!(!reads::<EventRule>(r#"{"action": "UseInnerWindow"}"#));
    }

    #[test]
    fn changes_are_at_least_one_and_agree() {
        let changed = |change: fn(&mut Changed)| {
            let mut changed = Changed::default();
            change(&mut changed);
            let written = serde_json::to_string(&changed).unwrap();
            let is_read = reads::<Changes>(&written);
            assert_eq!(Changes::new(changed).is_ok(), is_read, "{written}");
            is_read
        };
        assert!(!changed(|_| {}));
        assert!(changed(|each| each.clears_position = true));
        assert!(!changed(|each| {
            each.behaviours = [
                Behaviour::EditableText,
                Behaviour::EditableTextWithoutSelectionEvents,
            ]
            .map(|behaviour| (behaviour, Change::Add))
            .into();
        }));
        assert!(!changed(|each| {
            let itself = TextChange::Set(TextSource::Own(Text::Name), None);
            each.texts = [(SpokenText::Name, itself)].into();
        }));
    }
}
