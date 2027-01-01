//! What a control is presented as, and what was last said of it: NVDA's
//! output reasons, the properties an announcement speaks, and its
//! `_speakObjectPropertiesCache`. The default's
//! handlers are in [`default`].

pub mod default;
pub mod dialog;
pub(crate) mod focus_text;
pub(crate) mod presentation;
mod speech;

use std::collections::BTreeMap;

pub use presentation::Shape;
pub use speech::Position;
use speech::{Part, Values};
use verbatim_model::property::{Attributes, Plain};
use verbatim_model::{Landmark, Message, Role, StateSet};

use crate::control_behaviours::behaviours::{self, Behaviours, Is, Judged, PRESENT};
use crate::core::NotSend;
use crate::features::{FocusRead, Placed};
use crate::machinery::commands_and_events::event_data::{
    Announce, Gained, On, kept_behaviours, reported,
};
use crate::machinery::commands_and_events::event_names::ChangedProperty;
use crate::machinery::commands_and_events::speech::{Span, Speech};
use crate::machinery::cx::Cx;
use crate::machinery::focus::rule_rounds::Corrections;
use crate::machinery::jobs::failure::{GaveUp, OrEmpty as _};
use crate::machinery::object::{self, Seen};
use crate::machinery::tracked_controls::ControlNumber;

/// Why a control is spoken, and so which properties are said and cached
/// (NVDA's `OutputReason`, `controlTypes/outputReason.py` 9 to 31). A reason
/// joins with its first caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// It is spoken as a focus is, whole.
    Focus,
    /// The same, but it is the only item selected in its container, so nothing
    /// is said of that (`speech/speech.py` 797 to 816).
    FocusAloneSelected,
    /// The focus entered it, an ancestor of the new focus.
    FocusEntered,
    /// The user asked what it is.
    Query,
    /// This property of it changed, and is said alone.
    Change(ChangedProperty),
}

/// Why a control that an object command names is spoken whole ([`speak_object`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpokenAs {
    /// The navigator went to it, NVDA's `FOCUS`.
    Focus,
    /// The user asked what it is, NVDA's `QUERY`.
    Query,
}

impl Reason {
    /// Whether it is one of NVDA's two reasons of a focus, `FOCUS` and `FOCUSENTERED`.
    const fn is_of_focus(self) -> bool {
        match self {
            Self::Focus | Self::FocusAloneSelected | Self::FocusEntered => true,
            Self::Query | Self::Change(_) => false,
        }
    }
}

/// A control's name as presented: as read, or a phrase of Verbatim's own
/// that a behaviour gives, said in the user's language, as NVDA's
/// `Desktop._get_name` gives `_("Desktop")` (`NVDAObjects/window/__init__.py`
/// 412 to 413).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Name(Named);

/// What a name is.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Named {
    /// As read.
    Read(String),
    /// This phrase.
    Message(Message),
}

impl Name {
    /// A name as read.
    #[must_use]
    pub const fn read(text: String) -> Self {
        Self(Named::Read(text))
    }

    /// A phrase of Verbatim's own.
    #[must_use]
    pub const fn message(message: Message) -> Self {
        Self(Named::Message(message))
    }

    /// Its text as read, `None` for a phrase.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match &self.0 {
            Named::Read(text) => Some(text),
            Named::Message(_) => None,
        }
    }

    /// Its phrase, `None` for a name read.
    #[must_use]
    pub const fn phrase(&self) -> Option<Message> {
        match &self.0 {
            Named::Read(_) => None,
            Named::Message(message) => Some(*message),
        }
    }

    /// Whether it says nothing: read empty, or only spaces.
    pub(crate) fn is_blank(&self) -> bool {
        self.text().is_some_and(|text| text.trim().is_empty())
    }

    /// Whether it was read empty.
    pub(crate) fn is_empty(&self) -> bool {
        self.text().is_some_and(str::is_empty)
    }

    /// Whether it is `text` as read.
    pub(crate) fn is_read(&self, text: &str) -> bool {
        self.text() == Some(text)
    }

    /// It said as a name.
    pub(crate) fn span(&self) -> Span {
        match &self.0 {
            Named::Read(text) => Span::label(text.clone()),
            Named::Message(message) => Span::message(*message),
        }
    }
}

/// What an event presents a control as: what was read of it, with what
/// rules and behaviours override. Computed for each event, never kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Presented {
    name: Option<Name>,
    /// The unknown role where it could not be read or was not told, as NVDA's getter takes
    /// a failed `accRole` for 0 (`NVDAObjects/IAccessible/__init__.py` 1053 to 1057 and
    /// `IAccessibleHandler/__init__.py` 299 to 304).
    role: Role,
    value: Option<String>,
    /// None when it reports none, as NVDA's `NVDAObject.states` is an empty
    /// set.
    states: StateSet,
    /// Its description and whatever else is said plainly, but one with none.
    plain: BTreeMap<Plain, String>,
    shortcut: Option<String>,
    position: Option<Position>,
    level: Option<u32>,
    /// The kind of landmark it is, said before its role (`_get_landmark`,
    /// `NVDAObjects/IAccessible/ia2Web.py` 226 to 234, and `_get_roleText`,
    /// `NVDAObjects/__init__.py` 503 to 511).
    landmark: Option<Landmark>,
    /// What a rule says it is there for, in place of what
    /// [`presentation`] works out.
    presentation: Option<presentation::Presentation>,
    /// Whether a rule has it announced as the focus enters it, whatever it is there for.
    announced_as_container: Option<bool>,
}

/// The landmark of a control with `role`, of the ARIA roles its attributes
/// give: the first of them that makes one, which must be the first of them all
/// but for an object that is a landmark by its role.
fn landmark(role: Option<Role>, attributes: &Attributes) -> Option<Landmark> {
    let mut roles = attributes.text("xml-roles")?.split(' ').enumerate();
    let (at, found) = roles.find_map(|(at, role)| Some((at, Landmark::of_aria_role(role)?)))?;
    (at == 0 || role == Some(Role::Landmark)).then_some(found)
}

/// What was read of the texts of a control in a dialog's text, `None` for one that it does
/// not have or whose read failed, which are the same there.
#[derive(Debug, Default)]
pub(crate) struct ReadTexts {
    name: Option<String>,
    value: Option<String>,
    description: Option<String>,
}

impl ReadTexts {
    /// Its name alone, the others not asked for.
    pub(crate) fn of_name(name: Option<String>) -> Self {
        Self {
            name,
            ..Self::default()
        }
    }

    /// All but its name, which is not asked for.
    pub(crate) const fn but_name(value: Option<String>, description: Option<String>) -> Self {
        Self {
            name: None,
            value,
            description,
        }
    }
}

/// Nothing told of a control, for a test to add to.
#[cfg(test)]
impl Default for Presented {
    fn default() -> Self {
        Self {
            name: None,
            role: Role::Unknown,
            value: None,
            states: StateSet::new(),
            plain: BTreeMap::new(),
            shortcut: None,
            position: None,
            level: None,
            landmark: None,
            presentation: None,
            announced_as_container: None,
        }
    }
}

impl Presented {
    /// What `read`, with what its place `placed` read, presents of a
    /// control with `behaviours`: what was read, described by `text` when it is
    /// a dialog whose text is its description, with each behaviour's
    /// overrides ([`PRESENT`]), then what the rules make of it. A control whose
    /// behaviours are unread is presented with no override.
    pub(crate) fn of(
        read: &FocusRead,
        text: Option<&str>,
        placed: &Placed,
        behaviours: Judged,
        corrections: &Corrections,
    ) -> Self {
        let mut presented = Self::read(read, placed);
        if let Some(text) = text {
            presented.set_description(Some(text.to_owned()));
        }
        if let Some(behaviours) = behaviours.known() {
            behaviours::present_by(&mut presented, behaviours, PRESENT);
        }
        corrections.correct(&mut presented);
        presented
    }

    /// What a control of `role`, with `states` and `texts`, is presented as by its
    /// `behaviours` and what the rules make of it, all else of it not read.
    pub(crate) fn of_descendant(
        (role, states): (Option<Role>, StateSet),
        texts: ReadTexts,
        behaviours: Behaviours,
        corrections: &Corrections,
    ) -> Self {
        let said = |text: Option<String>| text.filter(|text| !text.is_empty());
        let mut presented = Self {
            name: said(texts.name).map(Name::read),
            role: role.unwrap_or(Role::Unknown),
            value: said(texts.value),
            states,
            plain: BTreeMap::new(),
            shortcut: None,
            position: None,
            level: None,
            landmark: None,
            presentation: None,
            announced_as_container: None,
        };
        presented.set_description(said(texts.description));
        behaviours::present_by(&mut presented, behaviours, PRESENT);
        corrections.correct(&mut presented);
        presented
    }

    /// What a control with `behaviours` is presented as of which a tell alone is known,
    /// `read` being what that carried. No rule on a control is judged of it, since nothing of
    /// it is said.
    pub(crate) fn told(read: &FocusRead, behaviours: Judged) -> Self {
        let mut presented = Self::read(read, &Placed::TOLD);
        if let Some(behaviours) = behaviours.known() {
            behaviours::present_by(&mut presented, behaviours, PRESENT);
        }
        presented
    }

    /// What `read`, with what its place `placed` read, says, with nothing
    /// overridden.
    pub(crate) fn read(read: &FocusRead, placed: &Placed) -> Self {
        // A text read empty has nothing to say, as a missing one, so a
        // change between the two is none to a listener.
        let said = |text: Result<Option<&String>, _>| {
            text.or_empty().filter(|text| !text.is_empty()).cloned()
        };
        Self {
            name: said(read.name()).map(Name::read),
            role: read.role().or_empty().copied().unwrap_or(Role::Unknown),
            value: said(read.value()),
            states: read.states().or_empty().copied().unwrap_or_default(),
            plain: read.plain(),
            shortcut: said(Ok(placed.shortcut())),
            position: Position::of(
                read.position_in_set().or_empty().copied(),
                read.set_size().or_empty().copied(),
            ),
            level: placed.level(),
            landmark: read
                .ia2_attributes()
                .or_empty()
                .and_then(|attributes| landmark(read.role().or_empty().copied(), attributes)),
            presentation: None,
            announced_as_container: None,
        }
    }

    /// Overrides its name.
    pub(crate) fn set_name(&mut self, name: Option<Name>) {
        self.name = name;
    }

    /// Overrides its role.
    pub(crate) const fn set_role(&mut self, role: Role) {
        self.role = role;
    }

    /// Overrides its states.
    pub(crate) const fn set_states(&mut self, states: StateSet) {
        self.states = states;
    }

    /// Overrides its value.
    pub(crate) fn set_value(&mut self, value: Option<String>) {
        self.value = value;
    }

    /// Its name.
    #[must_use]
    pub const fn name(&self) -> Option<&Name> {
        self.name.as_ref()
    }

    /// Its role.
    #[must_use]
    pub const fn role(&self) -> Role {
        self.role
    }

    /// Its value.
    #[must_use]
    pub fn value(&self) -> Option<&str> {
        self.value.as_deref()
    }

    /// Its states.
    #[must_use]
    pub const fn states(&self) -> StateSet {
        self.states
    }

    /// Its description.
    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.plain.get(&Plain::Description).map(String::as_str)
    }

    /// Overrides its description.
    pub(crate) fn set_description(&mut self, description: Option<String>) {
        match description {
            Some(description) => self.plain.insert(Plain::Description, description),
            None => self.plain.remove(&Plain::Description),
        };
    }

    /// Overrides its level.
    pub(crate) const fn set_level(&mut self, level: u32) {
        self.level = Some(level);
    }

    /// Leaves out its position.
    pub(crate) const fn clear_position(&mut self) {
        self.position = None;
    }

    /// Overrides what it is there for.
    pub(crate) const fn set_presentation(&mut self, is: verbatim_rule_types::Presentation) {
        use presentation::Presentation::{Content, Layout};
        self.presentation = Some(match is {
            verbatim_rule_types::Presentation::Layout => Layout,
            verbatim_rule_types::Presentation::Content => Content,
        });
    }

    /// Overrides whether it is announced as the focus enters it.
    pub(crate) const fn set_announced_as_container(&mut self, is: bool) {
        self.announced_as_container = Some(is);
    }

    /// Applies a hook's `rewrite`, for this announcement only.
    pub(crate) fn rewrite(&mut self, rewrite: Rewrite) {
        let Rewrite {
            name,
            value,
            states,
            description,
        } = rewrite;
        self.name = match name {
            Change::Keep => self.name.take(),
            Change::To(name) => name.map(Name::read),
        };
        self.value = value.or(self.value.take());
        self.states = states.or(self.states);
        if let Change::To(description) = description {
            self.set_description(description);
        }
    }
}

/// A hook's changes to an event's properties.
#[derive(Clone, Debug)]
pub struct Rewrite {
    name: Change<Option<String>>,
    value: Change<Option<String>>,
    states: Change<StateSet>,
    description: Change<Option<String>>,
}

/// Whether a rewrite changes one property.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Change<T> {
    /// It keeps what was read.
    #[default]
    Keep,
    /// It becomes this.
    To(T),
}

impl<T> Change<T> {
    /// What it becomes, or `kept` when it keeps it.
    pub(crate) fn or(self, kept: T) -> T {
        match self {
            Self::Keep => kept,
            Self::To(new) => new,
        }
    }
}

impl Rewrite {
    /// The changes to the name, value, states and description.
    #[must_use]
    pub const fn new(
        name: Change<Option<String>>,
        value: Change<Option<String>>,
        states: Change<StateSet>,
        description: Change<Option<String>>,
    ) -> Self {
        Self {
            name,
            value,
            states,
            description,
        }
    }
}

/// Whether a value was already said of the control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// It was not: the default says it.
    New,
    /// It was the last said.
    Already,
}

/// What was last said of a control of the table, property by property:
/// NVDA's `_speakObjectPropertiesCache` (`speech/speech.py` 770 to 786).
/// Only this module's speaking functions write it, and only an event's diff
/// shows it to other code.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Reported {
    name: LastReported<Option<Name>>,
    value: LastReported<Option<String>>,
    states: LastReported<StateSet>,
    description: LastReported<Option<String>>,
}

/// One property's last said value.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
enum LastReported<T> {
    /// Nothing was said of it.
    #[default]
    Never,
    /// This was.
    Was(T),
}

impl Reported {
    /// Whether nothing was said of the control: a rule left its announcement out, or a
    /// handler did.
    pub(crate) const fn is_empty(&self) -> bool {
        matches!(
            self,
            Self {
                name: LastReported::Never,
                value: LastReported::Never,
                states: LastReported::Never,
                description: LastReported::Never,
            }
        )
    }
}

impl<T: PartialEq> LastReported<T> {
    fn heard(&self, now: &T) -> Heard {
        match self {
            Self::Was(was) if was == now => Heard::Already,
            Self::Was(_) | Self::Never => Heard::New,
        }
    }
}

/// The states gained and lost since `reported` said them; every state is
/// gained of a control never reported, as of one NVDA has no cache for.
pub(crate) fn states_changed(reported: Option<&Reported>, now: StateSet) -> (StateSet, StateSet) {
    match reported.map(|reported| &reported.states) {
        Some(LastReported::Was(was)) => (difference(now, *was), difference(*was, now)),
        Some(LastReported::Never) | None => (now, StateSet::new()),
    }
}

/// Whether what `now` presents of `changed` was said.
pub(crate) fn heard(
    reported: Option<&Reported>,
    changed: ChangedProperty,
    now: &Presented,
) -> Heard {
    reported.map_or(Heard::New, |reported| match changed {
        ChangedProperty::States => reported.states.heard(&now.states),
        ChangedProperty::Name => reported.name.heard(&now.name),
        ChangedProperty::Value => reported.value.heard(&now.value),
        ChangedProperty::Description => reported
            .description
            .heard(&now.description().map(str::to_owned)),
    })
}

fn difference(of: StateSet, without: StateSet) -> StateSet {
    let mut left = of;
    for state in without.iter() {
        left.remove(state);
    }
    left
}

/// Speaks of `presented`, of the control `on`, what `reason` says, and
/// remembers what it said in the control's `Reported`: NVDA's `speakObject`
/// for a whole object and `speakObjectProperties` for one property
/// (`speech/speech.py` 850 to 934), with no text: [`speak_focus`] says a
/// focus's.
pub fn speak(cx: &mut Cx, on: &On, presented: &Presented, reason: Reason) {
    let text = text_content(cx, on);
    let spans = entry_speech(cx, (on, text), presented, reason);
    utter(cx, on, reason, Speech::from(spans));
}

/// Speaks the focus `focus` of `on` as [`speak`] does for the reason of a
/// focus, then, when its text is read in place of its value, what its text
/// says, read by `Cx::focus_text` before anything is said or cached:
/// NVDA's `speakObject` (`speech/speech.py` 896 to 923). One whose announcement a rule
/// leaves out reads no text and is remembered as saying nothing.
///
/// # Errors
///
/// The text's read, which has no answer: nothing is said.
pub async fn speak_focus(cx: &mut Cx, on: &On, focus: &Gained) -> Result<(), GaveUp> {
    let reason = match focus.announce() {
        Announce::Whole => Reason::Focus,
        Announce::SelectedAlone => Reason::FocusAloneSelected,
        Announce::LeftOut => return Ok(()),
    };
    let content = text_content(cx, on);
    let text = match (content, on) {
        (TextContent::Read, On::Focus(handle)) => match handle.node() {
            Some(node) => cx.focus_text(&node).await?,
            None => None,
        },
        _ => None,
    };
    let presented = focus.presented();
    let mut spans = entry_speech(cx, (on, content), presented, reason);
    spans.extend(text.as_ref().map(focus_text::speech));
    utter(cx, on, reason, Speech::from(spans));
    Ok(())
}

/// Speaks the control `number` of the table whole, read now: NVDA's `speakObject` of an
/// object that is no event's. What was said of it is remembered with the control, as a
/// focus's is, so one and the same cache is compared with whoever spoke last.
///
/// Spoken as a focus is, one that is the focus is dropped as stale once it no longer is,
/// as its announcement is ([`utter`]); any other never had the focus as the object that it
/// is, so nothing cancels it (`eventHandler.py` 197 to 212).
///
/// # Errors
///
/// The control's read or its text's, which has no answer, as of a control no longer kept:
/// nothing is said.
pub(crate) async fn speak_object(
    cx: &mut Cx,
    number: ControlNumber,
    spoken: SpokenAs,
) -> Result<(), GaveUp> {
    let seen = object::presented_now(cx, number).await?;
    speak_seen(cx, number, spoken, seen).await
}

/// The same of what was just read of it, `seen`, as a move of the navigator does.
///
/// # Errors
///
/// That of its text's read.
pub(crate) async fn speak_seen(
    cx: &mut Cx,
    number: ControlNumber,
    spoken: SpokenAs,
    seen: Seen,
) -> Result<(), GaveUp> {
    let Seen {
        object,
        presented,
        behaviours,
    } = seen;
    let focus = match spoken {
        SpokenAs::Focus => cx.read_for(|core, number| core.focus_that_is(*number), number),
        SpokenAs::Query => None,
    };
    let reason = match spoken {
        SpokenAs::Query => Reason::Query,
        SpokenAs::Focus => {
            let alone =
                presented.says_selected_unless_alone() && cx.is_alone_selected(&object).await;
            if alone {
                Reason::FocusAloneSelected
            } else {
                Reason::Focus
            }
        }
    };
    let content = TextContent::of(behaviours);
    let text = match content {
        TextContent::Read => cx.object_text(&object).await?,
        TextContent::NotRead => None,
    };
    let old = cx.read_for(|core, number| core.reported_of(*number), number);
    let (mut spans, now) =
        object_speech(cx, &old.unwrap_or_default(), (&presented, content), reason);
    cx.change(move |core| core.report_of(number, now));
    spans.extend(text.as_ref().map(focus_text::speech));
    let speech = Speech::from(spans);
    match focus {
        Some(focus) => cx.say_about(&focus, speech),
        None => cx.say(speech),
    }
    Ok(())
}

/// Whether the text of the control `on` is read in place of its value.
fn text_content(cx: &mut Cx, on: &On) -> TextContent {
    let kept = kept_behaviours(cx, on.ancestry_entry()).and_then(Judged::known);
    kept.map_or(TextContent::NotRead, TextContent::of)
}

/// Says `speech` of `on`: speech about the focus, or an ancestor it
/// entered, as speech the next commit drops as stale once it is no longer
/// in the focus ancestry, NVDA's `FocusLossCancellableSpeechCommand`, which a
/// focus entered carries too, since `getObjectSpeech` speaks it for the
/// reason of a focus (`speech/speech.py` 826 to 830 and 892 to 894);
/// anything else plain.
fn utter(cx: &mut Cx, on: &On, reason: Reason, speech: Speech) {
    match on {
        On::Focus(focus) if reason.is_of_focus() => cx.say_about(focus, speech),
        On::Ancestor(ancestor) if reason.is_of_focus() => cx.say_about_ancestor(ancestor, speech),
        On::Focus(_) | On::Ancestor(_) | On::Element(_) => cx.say(speech),
    }
}

/// What the control `on`, `presented` so, says for `reason`, remembered with it where the
/// focus ancestry holds it.
fn entry_speech(
    cx: &mut Cx,
    (on, text): (&On, TextContent),
    presented: &Presented,
    reason: Reason,
) -> Vec<Span> {
    let old = reported(cx, on).unwrap_or_default();
    let (spans, now) = object_speech(cx, &old, (presented, text), reason);
    if let Some(entry) = on.ancestry_entry() {
        cx.change(move |core| object::report_at(core, &entry, now));
    }
    spans
}

/// NVDA's `getObjectPropertiesSpeech` (`speech/speech.py` 693 to 841) for
/// what `reason` allows, of a control `presented` so, of which `old` was last said: the
/// values fetched put in that cache, then for a change only what changed against it as it
/// was, then `getPropertiesSpeech` with the tree level last put first, given
/// whether the control's text is read in place of its value
/// ([`text_content`]). The cache as it is now is for the caller to keep.
fn object_speech(
    cx: &mut Cx,
    old: &Reported,
    (presented, text): (&Presented, TextContent),
    reason: Reason,
) -> (Vec<Span>, Reported) {
    let mut values = Values::fetch(presented, reason, text);
    let mut now = old.clone();
    now.remember(&values);
    if matches!(reason, Reason::Change(_)) {
        old.unchanged(&mut values);
    }
    // Once it is cached, so that a later "not selected" is a change
    // (`speech/speech.py` 814 and 815).
    if reason == Reason::FocusAloneSelected {
        values.leave_out_selected();
    }
    let level_first = cx.read(|core| core.features.announcement.level_first());
    let (spans, first) = speech::properties_speech(reason, &values, level_first);
    if let Some(first) = first {
        cx.change(move |core| core.features.announcement.put_first(first));
    }
    (spans, now)
}

/// The announcement's own record: the tree level last put first, NVDA's
/// `_speechState.oldTreeLevel` (`speech/speech.py` 2191 to 2203).
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Announcement {
    level_first: LastReported<u32>,
    _not_send: NotSend,
}

impl Announcement {
    /// The level last put first, if one was.
    fn level_first(&self) -> Option<u32> {
        match self.level_first {
            LastReported::Was(level) => Some(level),
            LastReported::Never => None,
        }
    }

    /// `level` was put first.
    const fn put_first(&mut self, level: u32) {
        self.level_first = LastReported::Was(level);
    }
}

/// Whether a control's announcement reads its text in place of its value,
/// NVDA's `shouldReportTextContent` (`speech/speech.py` 876 to 888), which
/// leaves its value out of what is said and cached (1020 to 1021).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextContent {
    /// Its text is read: NVDA's `_hasNavigableText`.
    Read,
    /// Its value is.
    NotRead,
}

impl TextContent {
    /// Of a control with `behaviours`. NVDA's `_hasNavigableText`
    /// (`NVDAObjects/__init__.py` 1589 to 1603) is a text of the control's own
    /// API with a navigable role; of the predicates ported, that is exactly
    /// what chooses editable text.
    // TODO(port): browse mode's document root (`speech/speech.py` 881 to 886),
    // and the editable state and the other APIs' text, as `behaviours::choose`
    // ports them.
    fn of(behaviours: Behaviours) -> Self {
        if behaviours.has(Is::EditableText) {
            Self::Read
        } else {
            Self::NotRead
        }
    }
}

impl Reported {
    /// Caches the values an announcement fetched, as
    /// `getObjectPropertiesSpeech` updates its cache with only the values
    /// fetched (`speech/speech.py` 770 to 773): a property not fetched keeps
    /// what was cached of it. Only the four a change diffs are kept, since
    /// no change reports another.
    fn remember(&mut self, values: &Values<'_>) {
        fn keep<T>(into: &mut LastReported<T>, said: Option<T>) {
            if let Some(said) = said {
                *into = LastReported::Was(said);
            }
        }
        let now = values.presented();
        // Each by name, so that one added here does not compile until it is kept.
        let Self {
            name,
            value,
            states,
            description,
        } = self;
        keep(name, values.has(Part::Name).then(|| now.name.clone()));
        keep(value, values.has(Part::Value).then(|| now.value.clone()));
        keep(states, values.has(Part::States).then_some(now.states));
        let described = values.has(Part::Plain(Plain::Description));
        let is = || now.description().map(str::to_owned);
        keep(description, described.then(is));
    }

    /// Leaves out of `values` what the cache holds unchanged, and splits the
    /// states into those gained and those lost (`speech/speech.py` 777 to
    /// 786).
    fn unchanged(&self, values: &mut Values<'_>) {
        fn is<T: PartialEq>(cached: &LastReported<T>, now: &T) -> bool {
            cached.heard(now) == Heard::Already
        }
        let now = values.presented();
        // Each by name, as above.
        let Self {
            name,
            value,
            states,
            description,
        } = self;
        if is(name, &now.name) {
            values.leave_out(Part::Name);
        }
        if is(value, &now.value) {
            values.leave_out(Part::Value);
        }
        if is(description, &now.description().map(str::to_owned)) {
            values.leave_out(Part::Plain(Plain::Description));
        }
        if is(states, &now.states) {
            values.leave_out(Part::States);
        } else if let LastReported::Was(was) = states {
            values.changed_from(*was);
        }
    }
}

#[cfg(test)]
#[path = "announcement/announcement_tests.rs"]
mod tests;
