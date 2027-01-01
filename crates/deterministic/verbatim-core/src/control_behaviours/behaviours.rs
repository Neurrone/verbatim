//! A control's behaviours: NVDA's overlay classes that define handlers,
//! scripts or property overrides, as named values
//! (ADR 0007, "The rewrite", "How the source is organized"). The general
//! ones are here, as `NVDAObjects/behaviors.py` holds them; each API's
//! overlays and its part of the choice are in its own module, as NVDA's
//! `NVDAObjects/IAccessible/`, `UIA/` and `window/` hold theirs
//! ([`iaccessible`](super::iaccessible), [`uia`](super::uia),
//! [`window`](super::window)). [`choose`] decides them from what was read of
//! the control, the rules on a control add or remove some ([`changed`]), and each
//! present behaviour brings those it needs, as an NVDA class brings its bases. A
//! control of the focus ancestry keeps them, with their facts, in its
//! [`Composed`]; any other control's are a value of its event, [`Judged`].

use verbatim_model::objects::EventIds;
use verbatim_model::{Role, State};
use verbatim_protocol::peer::{AppFailure, Identity, NodeApi};
use verbatim_rule_matcher::SeenClass;
use verbatim_rule_types::{Behaviour, Change};

use super::iaccessible::web;
use super::{iaccessible, uia, window};
use crate::features::announcement::Presented;
use crate::features::{FocusRead, own_program};
use crate::machinery::jobs::failure::OrEmpty as _;

/// Declares [`Is`] and makes [`Is::ALL`] from the same lines.
macro_rules! behaviours {
    ($($(#[$doc:meta])* $is:ident = $number:literal,)+) => {
        /// A behaviour, by its number in Core's saved form. A new one is placed
        /// in [`Is::needs`] and in `Is::half`, for which the compiler
        /// asks, and in [`choose`]; one that a rule may name has its word in
        /// [`Is::named`].
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Is {
            $($(#[$doc])* $is = $number,)+
        }

        impl Is {
            /// Every behaviour, in the order they are declared.
            pub const ALL: [Self; [$(Self::$is,)+].len()] = [$(Self::$is,)+];
        }
    };
}

behaviours! {
    /// Editable text with a caret: `EditableTextWithAutoSelectDetection`
    /// and its bases (`NVDAObjects/behaviors.py` 239 to 360,
    /// `editableText.py`).
    EditableText = 0,
    /// Editable text whose caret events tell a change of its selection:
    /// `EditableTextWithAutoSelectDetection` (`NVDAObjects/behaviors.py` 325
    /// to 360).
    SelectionDetected = 10,
    /// A text read through MSAA that is not yet an edit field here, as NVDA chooses
    /// `EditableTextWithAutoSelectDetection` or `UnidentifiedEdit` for it
    /// (`control_behaviours::iaccessible`): what it tells of its value is its content, of which
    /// nothing is said (`event_valueChange`, `NVDAObjects/IAccessible/__init__.py` 2019
    /// to 2023).
    // TODO(port): both as edit fields; and an MSAA edit field with neither
    // `IAccessible2` nor a caret of its own (`UnidentifiedEdit`), whose value
    // NVDA says.
    UnportedText = 14,
    /// An item of a Win32 tree view (`NVDAObjects/IAccessible/sysTreeView32.py`
    /// 46 to 226).
    TreeViewItem = 1,
    /// A progress bar, NVDA's `ProgressBar` (`NVDAObjects/behaviors.py` 40 to
    /// 86).
    ProgressBar = 12,
    /// The desktop window, NVDA's `Desktop` (`NVDAObjects/window/__init__.py`
    /// 409 to 413).
    Desktop = 2,
    /// A dialog, NVDA's `Dialog` (`NVDAObjects/behaviors.py` 89 to 202):
    /// its description is its text when it has none of its own, read as the
    /// commit enters it (`features::announcement::dialog`), and it has no
    /// value.
    Dialog = 3,
    /// A generic client with no children, NVDA's `ContentGenericClient`
    /// (`NVDAObjects/IAccessible/__init__.py` 760 to 777, 2288 to 2291):
    /// its role is unknown. Its content presentation is not ported, since an
    /// object with no children is never an entered ancestor, where alone
    /// Verbatim judges a presentation.
    // TODO(port): its display-model text (2289), once Verbatim has a
    // display model.
    GenericClient = 4,
    /// An object of a web page, NVDA's `Ia2Web`
    /// (`NVDAObjects/IAccessible/ia2Web.py` 103 to 255), of which its row's
    /// presentation is ported (`features::announcement::presentation`).
    PageObject = 7,
    /// A named region of a web page, NVDA's `Region`
    /// (`NVDAObjects/IAccessible/ia2Web.py` 280 and 281), which browsers say is
    /// a landmark.
    Region = 8,
    /// A switch of a web page, NVDA's `Switch`
    /// (`NVDAObjects/IAccessible/ia2Web.py` 458 to 471): on or off, where
    /// browsers say a toggle button that is checked or not.
    Switch = 6,
    /// An item of a list of suggestions or a context menu, NVDA's
    /// `SuggestionListItem` (`NVDAObjects/UIA/__init__.py` 2885 to 2891):
    /// a list item, whatever its control type.
    SuggestionItem = 9,
    /// A popup menu of Verbatim's own program, its tray menu, which NVDA names
    /// as it makes the object (`event_NVDAObject_init`, `appModules/nvda.py` 198
    /// to 202; [`own_program`]).
    OwnMenu = 13,
}

impl Is {
    /// The behaviours this one brings, as an NVDA class brings its bases. That a kind of
    /// text has another for its base is said by `Text::is`.
    #[must_use]
    pub const fn needs(self) -> &'static [Self] {
        match self {
            Self::EditableText
            | Self::SelectionDetected
            | Self::UnportedText
            | Self::TreeViewItem
            | Self::ProgressBar
            | Self::Desktop
            | Self::Dialog
            | Self::GenericClient
            | Self::PageObject
            | Self::SuggestionItem
            | Self::OwnMenu => &[],
            Self::Region | Self::Switch => &[Self::PageObject],
        }
    }

    /// The behaviour that a rule names by `word`, with those it needs; `None` for one
    /// that Core does not have yet, which is refused as its file loads.
    pub(crate) const fn named(word: Behaviour) -> Option<NamedBehaviour> {
        let is = match word {
            Behaviour::EditableText => Self::SelectionDetected,
            Behaviour::EditableTextWithoutSelectionEvents => Self::EditableText,
            Behaviour::Dialog => Self::Dialog,
            Behaviour::TreeViewItem => Self::TreeViewItem,
            Behaviour::ProgressBar => Self::ProgressBar,
            // TODO(port): each of these, in the step that builds it.
            Behaviour::RowNavigation
            | Behaviour::ValueFromSelection
            | Behaviour::ValueAfterListSelection
            | Behaviour::PositionInDescription
            | Behaviour::SpokenWhenShown
            | Behaviour::ValueAfterKeys => return None,
        };
        Some(NamedBehaviour { word, is })
    }

    /// Where a [`Set`] holds it.
    const fn half(self) -> Half {
        match self {
            Self::GenericClient => Half::GenericClient,
            Self::UnportedText => Half::Text(Text::Unported),
            Self::EditableText => Half::Text(Text::Edit(())),
            Self::SelectionDetected => Half::Text(Text::DetectedEdit(())),
            Self::TreeViewItem
            | Self::ProgressBar
            | Self::Desktop
            | Self::Dialog
            | Self::PageObject
            | Self::Region
            | Self::Switch
            | Self::SuggestionItem
            | Self::OwnMenu => Half::Other(self.bit()),
        }
    }

    /// Its bit, in [`Others`] and in what is saved: its number where it is declared.
    #[expect(
        clippy::as_conversions,
        reason = "a variant's number has no other conversion"
    )]
    const fn bit(self) -> u64 {
        1 << self as u64
    }
}

/// A behaviour that a rule may name and that Core has: the rule's word for it, and it.
/// [`Is::named`] alone makes one, a saved one too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "Behaviour", into = "Behaviour")]
pub(crate) struct NamedBehaviour {
    word: Behaviour,
    is: Is,
}

impl NamedBehaviour {
    /// The rule's word.
    pub(crate) const fn word(self) -> Behaviour {
        self.word
    }

    /// The behaviour.
    pub(crate) const fn is(self) -> Is {
        self.is
    }
}

impl TryFrom<Behaviour> for NamedBehaviour {
    type Error = &'static str;
    fn try_from(word: Behaviour) -> Result<Self, Self::Error> {
        Is::named(word).ok_or("a behaviour that Core does not have")
    }
}

impl From<NamedBehaviour> for Behaviour {
    fn from(named: NamedBehaviour) -> Self {
        named.word
    }
}

/// The kind of text that a control is, of which it is one at most, with the facts `F`
/// that an edit field keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Text<F = ()> {
    /// [`Is::UnportedText`].
    Unported,
    /// [`Is::EditableText`] alone.
    Edit(F),
    /// The same and [`Is::SelectionDetected`], whose class has the other for a base.
    DetectedEdit(F),
}

impl<F> Text<F> {
    /// Whether it is `kind`. An edit field that tells its selection is an edit field.
    const fn is(&self, kind: Text) -> bool {
        match kind {
            Text::Unported => matches!(self, Self::Unported),
            Text::Edit(()) => matches!(self, Self::Edit(_) | Self::DetectedEdit(_)),
            Text::DetectedEdit(()) => matches!(self, Self::DetectedEdit(_)),
        }
    }
}

/// Where a [`Set`] holds a behaviour.
enum Half {
    /// It is [`Is::GenericClient`], which is the whole of a set.
    GenericClient,
    /// It is a kind of text.
    Text(Text),
    /// It is none, and this is its bit in [`Others`].
    Other(u64),
}

/// The behaviours that are neither [`Is::GenericClient`] nor a kind of text, each by its
/// [`Is::bit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Others(u64);

/// The behaviours of a control, with the facts `F` that an edit field keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Set<F = ()> {
    /// [`Is::GenericClient`], which is a control that nothing else is known of.
    GenericClient,
    /// Any others, or none.
    Of {
        text: Option<Text<F>>,
        others: Others,
    },
}

impl<F> Set<F> {
    /// Whether `is` is in the set.
    const fn has(&self, is: Is) -> bool {
        match (is.half(), self) {
            (Half::GenericClient, Self::GenericClient) => true,
            (
                Half::Text(kind),
                Self::Of {
                    text: Some(text), ..
                },
            ) => text.is(kind),
            (Half::Other(bit), Self::Of { others, .. }) => others.0 & bit != 0,
            (Half::GenericClient, Self::Of { .. })
            | (Half::Text(_), Self::Of { text: None, .. })
            | (Half::Text(_) | Half::Other(_), Self::GenericClient) => false,
        }
    }
}

/// A set of behaviours: what [`choose`] answers and the rules on a control
/// change. Saved as the bits of all it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "u64", into = "u64")]
pub struct Behaviours(Set);

impl Behaviours {
    /// No behaviour.
    pub const NONE: Self = Self(Set::Of {
        text: None,
        others: Others(0),
    });

    /// Whether `is` is in the set.
    #[must_use]
    pub const fn has(self, is: Is) -> bool {
        self.0.has(is)
    }

    /// Adds `is`. A kind of text takes the place of another, but that an edit field that
    /// tells its selection stays one. Any takes that of [`Is::GenericClient`], which joins
    /// no other.
    pub const fn add(&mut self, is: Is) {
        let (text, others) = match self.0 {
            Set::GenericClient => (None, Others(0)),
            Set::Of { text, others } => (text, others),
        };
        self.0 = match is.half() {
            Half::GenericClient if text.is_none() && others.0 == 0 => Set::GenericClient,
            Half::Text(kind) if !self.has(is) => Set::Of {
                text: Some(kind),
                others,
            },
            Half::Other(bit) => Set::Of {
                text,
                others: Others(others.0 | bit),
            },
            Half::GenericClient | Half::Text(_) => return,
        };
    }

    /// Removes `is`. The kinds of text are one to this, so any takes away the one there.
    pub const fn remove(&mut self, is: Is) {
        match (is.half(), &mut self.0) {
            (Half::GenericClient, Set::GenericClient) => *self = Self::NONE,
            (Half::Text(_), Set::Of { text, .. }) => *text = None,
            (Half::Other(bit), Set::Of { others, .. }) => others.0 &= !bit,
            (Half::GenericClient, Set::Of { .. })
            | (Half::Text(_) | Half::Other(_), Set::GenericClient) => {}
        }
    }

    /// The behaviours in the set, in [`Is::ALL`]'s order.
    pub fn iter(self) -> impl Iterator<Item = Is> {
        Is::ALL.into_iter().filter(move |is| self.has(*is))
    }
}

impl From<Behaviours> for u64 {
    fn from(set: Behaviours) -> Self {
        set.iter().fold(0, |bits, is| bits | is.bit())
    }
}

impl TryFrom<u64> for Behaviours {
    type Error = &'static str;
    fn try_from(bits: u64) -> Result<Self, Self::Error> {
        let named = Is::ALL.into_iter().filter(|is| bits & is.bit() != 0);
        let set: Self = named.collect();
        let is_whole = u64::from(set) == bits;
        is_whole.then_some(set).ok_or("no set of behaviours")
    }
}

impl FromIterator<Is> for Behaviours {
    fn from_iter<I: IntoIterator<Item = Is>>(behaviours: I) -> Self {
        let mut set = Self::NONE;
        behaviours.into_iter().for_each(|is| set.add(is));
        set
    }
}

/// A focus-ancestry control's behaviours, with the facts of each behaviour that
/// keeps any, made once at the commit that brings the control into the
/// ancestry. A behaviour with facts is present exactly when its facts are.
#[derive(Clone, Debug)]
pub struct Composed(Set<EditFacts>);

/// What an edit field keeps: its feature's facts, which [`Composed::edit`]
/// lends. It keeps none of its own yet: its presence is what the hook's view
/// reads (`features::focus_text`).
#[derive(Clone, Debug)]
pub struct EditFacts {}

impl Composed {
    /// The behaviours `chosen`, with the facts of each that keeps any.
    #[must_use]
    pub fn new(chosen: Behaviours) -> Self {
        Self(match chosen.0 {
            Set::GenericClient => Set::GenericClient,
            Set::Of { text, others } => Set::Of {
                text: text.map(|text| match text {
                    Text::Unported => Text::Unported,
                    Text::Edit(()) => Text::Edit(EditFacts {}),
                    Text::DetectedEdit(()) => Text::DetectedEdit(EditFacts {}),
                }),
                others,
            },
        })
    }

    /// Whether the control has `is`.
    #[must_use]
    pub const fn has(&self, is: Is) -> bool {
        self.0.has(is)
    }

    /// Its behaviours, as a set.
    #[must_use]
    pub const fn behaviours(&self) -> Behaviours {
        Behaviours(match &self.0 {
            Set::GenericClient => Set::GenericClient,
            Set::Of { text, others } => Set::Of {
                text: match text {
                    None => None,
                    Some(Text::Unported) => Some(Text::Unported),
                    Some(Text::Edit(_)) => Some(Text::Edit(())),
                    Some(Text::DetectedEdit(_)) => Some(Text::DetectedEdit(())),
                },
                others: *others,
            },
        })
    }

    /// An edit field's facts, when it is one.
    #[must_use]
    pub const fn edit(&self) -> Option<&EditFacts> {
        match &self.0 {
            Set::Of {
                text: Some(Text::Edit(facts) | Text::DetectedEdit(facts)),
                ..
            } => Some(facts),
            Set::GenericClient
            | Set::Of {
                text: Some(Text::Unported) | None,
                ..
            } => None,
        }
    }
}

/// What NVDA's predicates read of a control to choose its behaviours: the one
/// input of [`of`], made from a read's parts or from the values cached with a
/// tell, and not kept, since each part has its own holder. Each field but the
/// facts is `None` when the control has none. A new fact is a field here and is
/// given by each function that makes one, or, for one known only after the
/// read, by a function of its own, as [`ClassRead::under`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassRead {
    /// What nothing else holds of it.
    facts: ClassFacts,
    /// Its role.
    role: Option<Role>,
    /// Whether it says that it is editable, `false` where its states were not read.
    is_editable: bool,
    /// The MSAA object it is, as its identity holds it: `None` for an element,
    /// or an object with no address.
    msaa: Option<EventIds>,
    /// The first of the ARIA roles its page gives it, `IAccessible2`'s
    /// attribute `xml-roles`: `None` for a control with none.
    aria_role: Option<String>,
    /// Its parent's automation id, the next control's up in the focus ancestry
    /// or an event's own read of it ([`ClassRead::under`]).
    parent_automation_id: Option<String>,
    /// Whether Core's own process serves its window
    /// ([`ClassRead::in_own_program`]): `None` for a control whose process was
    /// not compared.
    own_program: Option<bool>,
}

/// What was read of a control that its behaviours are chosen from and that
/// nothing else holds, with which the focus ancestry keeps it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClassFacts {
    /// The API its node was read through, with what only that API answers.
    through: Through,
    /// The class its nearest window is seen as by the rules of extensions, `None`
    /// where its real one was not read.
    window_class: Option<SeenClass>,
}

/// The API a control was read through, with what only that API answers of it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Through {
    /// UI Automation.
    Uia(UiaFacts),
    /// MSAA.
    Msaa {
        /// A generic client's count of children, as the reader reads
        /// [`props::ClientChildCount`](verbatim_model::property::props::ClientChildCount):
        /// `None` for any other control, or one whose count was not read.
        client_children: Option<u32>,
    },
    /// `IAccessible2`, whose object takes no class of its window's
    /// (`NVDAObjects/IAccessible/__init__.py` 760 to 768).
    Ia2,
    /// No API: a plain window.
    Window,
}

/// What only UI Automation answers of a control. A flag is `None` when it was
/// not read, or failed; a text is as its read answered, which a report tells
/// ([`UiaFacts::automation_id_if_read`] is what a choice takes).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UiaFacts {
    /// Whether it has a text pattern.
    text_pattern: Option<bool>,
    /// Whether it has a window of its own.
    has_window: Option<bool>,
    /// Whether its text can be selected, asked of a focus alone, and only where
    /// its role does not say ([`ClassFacts::with_text_selection`]).
    text_can_be_selected: Option<bool>,
    /// The class name the element itself has, not its window's.
    class_name: Result<Option<String>, AppFailure>,
    /// Its automation id.
    automation_id: Result<Option<String>, AppFailure>,
    /// The framework it is made with.
    framework: Result<Option<String>, AppFailure>,
}

impl UiaFacts {
    /// Whether it has a text pattern, `None` where that was not read.
    pub(crate) const fn text_pattern(&self) -> Option<bool> {
        self.text_pattern
    }

    /// Whether it has a window of its own, `None` where that was not read.
    pub(crate) const fn has_window(&self) -> Option<bool> {
        self.has_window
    }

    /// An element of which none was read.
    const NONE: Self = Self::new(None, None, Ok(None), Ok(None), Ok(None));

    /// Those of an element, in the order of the fields: whether its text can be
    /// selected is told of a focus alone ([`ClassFacts::with_text_selection`]).
    pub(crate) const fn new(
        text_pattern: Option<bool>,
        has_window: Option<bool>,
        class_name: Result<Option<String>, AppFailure>,
        automation_id: Result<Option<String>, AppFailure>,
        framework: Result<Option<String>, AppFailure>,
    ) -> Self {
        Self {
            text_pattern,
            has_window,
            text_can_be_selected: None,
            class_name,
            automation_id,
            framework,
        }
    }

    /// Whether an element has a window of its own, by its read: one that failed has none.
    pub(crate) fn has_own_window<T, E>(window: Result<Option<T>, E>) -> bool {
        window.is_ok_and(|window| window.is_some())
    }

    /// Its class name, as its read answered.
    pub(crate) const fn class_name(&self) -> &Result<Option<String>, AppFailure> {
        &self.class_name
    }

    /// Its automation id, as its read answered.
    pub(crate) const fn automation_id(&self) -> &Result<Option<String>, AppFailure> {
        &self.automation_id
    }

    /// The framework it is made with, as its read answered.
    pub(crate) const fn framework(&self) -> &Result<Option<String>, AppFailure> {
        &self.framework
    }

    /// Its class name, none for one that failed.
    fn class_name_if_read(&self) -> Option<&str> {
        if_read(&self.class_name)
    }

    /// Its automation id, none for one that failed.
    fn automation_id_if_read(&self) -> Option<&str> {
        if_read(&self.automation_id)
    }
}

/// The text `read`, none for a read that failed, as NVDA's getters answer.
fn if_read(read: &Result<Option<String>, AppFailure>) -> Option<&str> {
    let read = read.as_ref().map_err(|why| *why);
    read.map(Option::as_deref).or_empty()
}

impl ClassFacts {
    /// Those of a control read as `through` has it, in a window seen as
    /// `window_class`.
    pub(crate) const fn new(through: Through, window_class: Option<SeenClass>) -> Self {
        Self {
            through,
            window_class,
        }
    }

    /// Those of a control read through `api`, of which none was read.
    const fn unread(api: NodeApi) -> Self {
        let through = match api {
            NodeApi::Uia => Through::Uia(UiaFacts::NONE),
            NodeApi::Msaa => Through::Msaa {
                client_children: None,
            },
            NodeApi::Ia2 => Through::Ia2,
            NodeApi::Window => Through::Window,
        };
        Self::new(through, None)
    }

    /// The API its node was read through, with what only that API answers.
    pub(crate) const fn through(&self) -> &Through {
        &self.through
    }

    /// The API its node was read through.
    pub(crate) const fn api(&self) -> NodeApi {
        match self.through {
            Through::Uia(_) => NodeApi::Uia,
            Through::Msaa { .. } => NodeApi::Msaa,
            Through::Ia2 => NodeApi::Ia2,
            Through::Window => NodeApi::Window,
        }
    }

    /// The class its nearest window is seen as.
    pub(crate) fn window_class(&self) -> Option<&str> {
        self.window_class.as_ref()?.name()
    }

    /// What UI Automation alone answers of it, `None` for another API's.
    pub(crate) const fn uia(&self) -> Option<&UiaFacts> {
        match &self.through {
            Through::Uia(facts) => Some(facts),
            Through::Msaa { .. } | Through::Ia2 | Through::Window => None,
        }
    }

    /// Its automation id, none for one that failed or another API's control.
    pub(crate) fn automation_id_if_read(&self) -> Option<&str> {
        self.uia()?.automation_id_if_read()
    }

    /// The same control, a focus, whose own read says whether its text can be
    /// selected, which is asked of no other: NVDA asks as it makes any object,
    /// and an event's object outside the focus is given no caret key.
    pub(crate) fn with_text_selection(mut self, can_be: Option<bool>) -> Self {
        if let Through::Uia(facts) = &mut self.through {
            facts.text_can_be_selected = can_be;
        }
        self
    }
}

impl ClassRead {
    /// A control of the focus ancestry or an event's, of which `facts` and `read`
    /// were read, with the identity `identity`.
    pub(crate) fn of_control(
        facts: &ClassFacts,
        read: &FocusRead,
        identity: Option<&Identity>,
    ) -> Self {
        Self {
            facts: facts.clone(),
            role: read.role().or_empty().copied(),
            is_editable: (read.states().or_empty())
                .is_some_and(|states| states.contains(State::Editable)),
            msaa: identity.and_then(Identity::event_ids),
            aria_role: read
                .ia2_attributes()
                .or_empty()
                .and_then(|it| it.text("xml-roles")?.split(' ').next())
                .map(str::to_owned),
            parent_automation_id: None,
            own_program: None,
        }
    }

    /// An element of `role`, whose window is seen as `window_class`, and of which
    /// UI Automation answered `facts`: it has no MSAA ids and no attributes of
    /// `IAccessible2`.
    pub(crate) const fn of_element(
        role: Option<Role>,
        window_class: Option<SeenClass>,
        facts: UiaFacts,
    ) -> Self {
        let facts = ClassFacts::new(Through::Uia(facts), window_class);
        Self::of_facts(facts, role)
    }

    /// A control read through `api`, of which only the role was read.
    pub(crate) const fn of_role(api: NodeApi, role: Option<Role>) -> Self {
        Self::of_facts(ClassFacts::unread(api), role)
    }

    /// A control of which only `facts` and the role are known.
    const fn of_facts(facts: ClassFacts, role: Option<Role>) -> Self {
        Self {
            facts,
            role,
            is_editable: false,
            msaa: None,
            aria_role: None,
            parent_automation_id: None,
            own_program: None,
        }
    }

    /// The same control, below a parent with the automation id `parent`, which
    /// only UI Automation has it choose by.
    pub(crate) fn under(mut self, parent: Option<&str>) -> Self {
        if self.facts.uia().is_some() {
            self.parent_automation_id = parent.map(str::to_owned);
        }
        self
    }

    /// The same control, in a window that Core's own process serves when `own`,
    /// which its read tells with the control's window, not of the control.
    pub(crate) const fn in_own_program(mut self, own: bool) -> Self {
        self.own_program = Some(own);
        self
    }

    /// Whether its text can be selected, as far as it was asked.
    pub(super) fn text_can_be_selected(&self) -> bool {
        (self.facts.uia()).is_some_and(|uia| uia.text_can_be_selected == Some(true))
    }

    /// Its parent's automation id.
    pub(super) fn parent_automation_id(&self) -> Option<&str> {
        self.parent_automation_id.as_deref()
    }

    /// Its role.
    pub(super) const fn role(&self) -> Option<Role> {
        self.role
    }

    /// Whether it says that it is editable.
    pub(super) const fn is_editable(&self) -> bool {
        self.is_editable
    }

    /// The API it was read through.
    pub(super) const fn api(&self) -> NodeApi {
        self.facts.api()
    }

    /// The class its nearest window is seen as.
    pub(crate) fn window_class(&self) -> Option<&str> {
        self.facts.window_class()
    }

    /// Whether it has a UI Automation text pattern.
    pub(super) fn text_pattern(&self) -> Option<bool> {
        self.facts.uia()?.text_pattern
    }

    /// Whether NVDA chooses `WordDocument` for it
    /// (`NVDAObjects/UIA/__init__.py` 1264 to 1273): an element that offers the
    /// text pattern, whose class name or window's class is `_WwG` or whose
    /// automation id starts with `UIA_AutomationId_Word_Content`, with the
    /// document role. A read that failed matches nothing, as NVDA's cached
    /// read that raises leaves the class unchosen.
    pub(crate) fn is_word_document(&self) -> bool {
        const WORD: Option<&str> = Some("_WwG");
        let content = self.facts.automation_id_if_read();
        let named = self.class_name() == WORD
            || self.window_class() == WORD
            || content.is_some_and(|id| id.starts_with("UIA_AutomationId_Word_Content"));
        self.text_pattern() == Some(true) && named && self.role == Some(Role::Document)
    }

    /// Whether NVDA's class for it takes the text's own change events: a
    /// document of that kind, a console or a terminal, whose words for a
    /// changed selection turn on them (`NVDAObjects/UIA/__init__.py` 1264 to
    /// 1273 and 1452 to 1474).
    pub(super) fn takes_text_changes(&self) -> bool {
        self.is_word_document()
            || self.window_class() == Some("ConsoleWindowClass")
            || matches!(self.class_name(), Some("TermControl" | "WPFTermControl"))
    }

    /// The class name UI Automation gives the element itself.
    fn class_name(&self) -> Option<&str> {
        self.facts.uia()?.class_name_if_read()
    }

    /// The MSAA object it is.
    pub(super) const fn msaa(&self) -> Option<EventIds> {
        self.msaa
    }

    /// A generic client's count of children.
    pub(super) const fn client_children(&self) -> Option<u32> {
        match self.facts.through {
            Through::Msaa { client_children } => client_children,
            Through::Uia(_) | Through::Ia2 | Through::Window => None,
        }
    }

    /// The first of the ARIA roles its page gives it.
    pub(super) fn aria_role(&self) -> Option<&str> {
        self.aria_role.as_deref()
    }

    /// Whether it is an `IAccessible2` object.
    pub(super) const fn is_ia2(&self) -> bool {
        matches!(self.facts.through, Through::Ia2)
    }
}

/// An event's control's behaviours, as its list's behaviour entries judge
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Judged(Judgement);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Judgement {
    /// A focus-ancestry entry's, kept since its commit, or another control's,
    /// chosen from what was read or cached of it.
    Chosen(Behaviours),
    /// Nothing they are chosen from was read or cached, as for an MSAA
    /// event about a control outside the focus ancestry, whose tell caches no
    /// value: no behaviour's entry runs.
    // TODO(port): a read of the control, once such a list has a behaviour's
    // entry.
    Unread,
}

impl Judged {
    /// Nothing they are chosen from was read or cached, as for an MSAA
    /// event about a control outside the focus ancestry, whose tell caches no
    /// value: no behaviour's entry runs.
    pub const UNREAD: Self = Self(Judgement::Unread);

    /// `behaviours`, chosen or kept.
    #[must_use]
    pub const fn chosen(behaviours: Behaviours) -> Self {
        Self(Judgement::Chosen(behaviours))
    }

    /// The behaviours, `None` when they are unread.
    #[must_use]
    pub const fn known(self) -> Option<Behaviours> {
        match self.0 {
            Judgement::Chosen(behaviours) => Some(behaviours),
            Judgement::Unread => None,
        }
    }
}

/// The behaviours of a control read as `read`: [`choose`], then each one's needs.
#[must_use]
pub fn of(read: &ClassRead) -> Behaviours {
    needs(choose(read))
}

/// The behaviours NVDA's overlay classes give a control read as `read`: each
/// API's `findOverlayClasses`, then the window's, in NVDA's order of
/// predicates (`NVDAObjects/UIA/__init__.py` 1221 to 1497,
/// `NVDAObjects/IAccessible/__init__.py` 581 to 777,
/// `NVDAObjects/window/__init__.py` 123 to 151). Each adds to a set, so
/// only the generic client, chosen when nothing else is, depends on the
/// order, and MSAA's choice, which makes it, is last. The rules come after all of it,
/// and what they add ends it ([`changed`]).
#[must_use]
pub fn choose(read: &ClassRead) -> Behaviours {
    let mut chosen = Behaviours::NONE;
    let window_class = read.window_class();
    uia::choose(read, &mut chosen);
    if is_dialog(read.role) {
        chosen.add(Is::Dialog);
    }
    // The desktop window, whatever reads it.
    // By the role in both APIs (`IAccessible/__init__.py` 2856 and 2887,
    // `UIA/__init__.py` 1363).
    if read.role == Some(Role::ProgressBar) {
        chosen.add(Is::ProgressBar);
    }
    // Verbatim's own module's (`appModules/nvda.py` 184 to 202).
    if read.own_program == Some(true) && read.role == Some(Role::Menu) {
        chosen.add(Is::OwnMenu);
    }
    window::choose(window_class, &mut chosen);
    iaccessible::choose(read, window_class, &mut chosen);
    chosen
}

/// Whether NVDA makes the control a `Dialog` by its role: a dialog, an alert
/// or a property page (`_staticMap`, `IAccessible/__init__.py` 2847 to
/// 2849), which for UI Automation is the dialog role its reader gives an
/// element whose `IsDialog` holds (`UIA/__init__.py` 1407 to 1412). A window with a
/// dialog's class, by either interface, is one by a built-in rule.
const fn is_dialog(role: Option<Role>) -> bool {
    matches!(role, Some(Role::Dialog | Role::Alert | Role::PropertyPage))
}

/// `chosen`, as the rules' `changes` have it, in their order, and then with what each
/// behaviour needs: one that a rule took away comes back with another that needs it, as
/// a class that an NVDA module leaves out is still there as another's base. An added kind
/// of text takes the place of the one there, whichever that is.
pub(crate) fn changed(
    chosen: Behaviours,
    changes: impl Iterator<Item = (Is, Change)>,
) -> Behaviours {
    let mut set = chosen;
    for (is, change) in changes {
        set.remove(is);
        match change {
            Change::Add => set.add(is),
            Change::Remove => {}
        }
    }
    needs(set)
}

/// `chosen`, with every behaviour a present one needs, and those they need.
#[must_use]
pub fn needs(chosen: Behaviours) -> Behaviours {
    needs_by(chosen, Is::needs)
}

fn needs_by(chosen: Behaviours, needs: fn(Is) -> &'static [Is]) -> Behaviours {
    let mut set = chosen;
    loop {
        let wider: Behaviours = set
            .iter()
            .flat_map(needs)
            .copied()
            .chain(set.iter())
            .collect();
        if wider == set {
            return set;
        }
        set = wider;
    }
}

/// A behaviour's property override.
pub type Override = fn(&mut Presented);

/// Every behaviour's property overrides, applied top to bottom to a control
/// that has the behaviour, so a later entry wins: the more specific class is
/// written lower, as it shadows the general one in NVDA's order
/// (`NVDAObjects/__init__.py` 180 to 185).
pub const PRESENT: &[(Is, Override)] = &[
    (Is::Desktop, window::desktop),
    (Is::Dialog, dialog),
    (Is::GenericClient, iaccessible::generic_client),
    (Is::Region, web::region),
    (Is::Switch, web::switch),
    (Is::SuggestionItem, uia::suggestion_item),
    // A program's module changes an object after its classes made it.
    (Is::OwnMenu, own_program::menu),
];

/// NVDA's `Dialog.value = None` (`NVDAObjects/behaviors.py` 193).
fn dialog(presented: &mut Presented) {
    presented.set_value(None);
}

/// `presented`, with the overrides of `list` that `behaviours` has, top to
/// bottom.
pub(crate) fn present_by(
    presented: &mut Presented,
    behaviours: Behaviours,
    list: &[(Is, Override)],
) {
    for (is, change) in list {
        if behaviours.has(*is) {
            change(presented);
        }
    }
}

#[cfg(test)]
mod tests;
