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
use verbatim_model::property::{Attributes, Plain};
use verbatim_model::{Landmark, Message, Role, StateSet};

use crate::core::NotSend;
use crate::features::{FocusRead, Placed};
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::named::ChangedProperty;
use crate::machinery::speech::{Span, Speech};
use crate::machinery::what::{Gained, On, kept_behaviours, reported};
use crate::objects::behaviours::{self, Behaviours, Is, Judged, PRESENT, Rules};

// The records an announcement fetches with, defined here so that their
// fields are private to the announcement, and made and read by
// [`speech`].

/// The properties an announcement fetches, each an independent permission
/// as NVDA's dict of allowed properties is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "NVDA's allowed properties are independent flags"
)]
struct Allowed {
    name: bool,
    role: bool,
    value: bool,
    states: bool,
    plain: PlainAllowed,
    shortcut: bool,
    position: bool,
    level: bool,
}

/// Which of the properties said plainly an announcement fetches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PlainAllowed {
    /// None.
    #[default]
    None,
    /// The one that changed.
    Only(Plain),
    /// Each.
    All,
}

/// A property fetched for an announcement, or not.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Fetched<T> {
    /// Not allowed, or dropped as unchanged.
    Not,
    /// Fetched, with this value.
    Got(T),
}

/// The values an announcement fetched, NVDA's `newPropertyValues`, with the
/// role and states the speech needs whatever was fetched (`_role`,
/// `_states`) and, for a change, the states lost.
#[derive(Clone, Debug)]
struct Values {
    name: Fetched<Option<Name>>,
    role: Fetched<Option<Role>>,
    value: Fetched<Option<String>>,
    states: Fetched<StateSet>,
    lost: StateSet,
    /// Those said plainly that were fetched, each with its value if it has one.
    plain: BTreeMap<Plain, Option<String>>,
    shortcut: Fetched<Option<String>>,
    position: Fetched<Option<Position>>,
    level: Fetched<Option<u32>>,
    /// The role the speech judges by, `_role`.
    real_role: Option<Role>,
    /// The kind of landmark it is, said with its role.
    landmark: Option<Landmark>,
    /// The states the control has, `_states`.
    real_states: StateSet,
}

/// Why an object is spoken, which picks the properties said and cached
/// (NVDA's `OutputReason`, `controlTypes/outputReason.py` 9 to 31). A reason
/// joins with its first caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The focus moved to it.
    Focus,
    /// The focus entered it, an ancestor of the new focus.
    FocusEntered,
    /// A property of it changed.
    Change,
    /// Nothing is said: what would be is cached.
    OnlyCache,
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Presented {
    name: Option<Name>,
    role: Option<Role>,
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
}

/// The landmark of a control with `role`, of the ARIA roles its attributes
/// give: the first of them that makes one, which must be the first of them all
/// but for an object that is a landmark by its role.
fn landmark(role: Option<Role>, attributes: &Attributes) -> Option<Landmark> {
    let mut roles = attributes.text("xml-roles")?.split(' ').enumerate();
    let (at, found) = roles.find_map(|(at, role)| Some((at, Landmark::of_aria_role(role)?)))?;
    (at == 0 || role == Some(Role::Landmark)).then_some(found)
}

impl Presented {
    /// What `read`, with what its place `placed` read, presents of a
    /// control with `behaviours`: what was read, described by `text` when it is
    /// a dialog whose text is its description, with each behaviour's
    /// overrides ([`PRESENT`]), then the node rules. A control whose
    /// behaviours are unread is presented with no override.
    #[must_use]
    pub fn of(
        read: &FocusRead,
        text: Option<&str>,
        placed: &Placed,
        behaviours: Judged,
        rules: &Rules<'_>,
    ) -> Self {
        let mut presented = Self::read(read, placed);
        if let Some(text) = text {
            presented.set_description(Some(text.to_owned()));
        }
        if let Some(behaviours) = behaviours.known() {
            behaviours::present_by(&mut presented, behaviours, PRESENT);
        }
        rules.present(&mut presented);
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
            role: read.role().or_empty().copied(),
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
        }
    }

    /// Overrides its name.
    pub(crate) fn set_name(&mut self, name: Option<Name>) {
        self.name = name;
    }

    /// Overrides its role.
    pub(crate) fn set_role(&mut self, role: Option<Role>) {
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
    pub const fn role(&self) -> Option<Role> {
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
    fn set_description(&mut self, description: Option<String>) {
        match description {
            Some(description) => self.plain.insert(Plain::Description, description),
            None => self.plain.remove(&Plain::Description),
        };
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

/// A hook's changes to an event's properties, or a node rule's to a
/// control's.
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

/// What was last said of a control of the focus ancestry, property by property:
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

/// Which properties of a change an announcement says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// The whole object.
    Object,
    /// The whole object but "selected": the focus, the only item selected in its
    /// container, which says nothing of it (`speech/speech.py` 797 to 816).
    ObjectSelectedAlone,
    /// The property changed alone.
    Only(ChangedProperty),
}

/// Speaks `presented` of the control `on`, for `reason`, saying `said`, and
/// remembers what it said in the control's `Reported`: NVDA's `speakObject`
/// for a whole object and `speakObjectProperties` for one property
/// (`speech/speech.py` 850 to 934), with no text: [`speak_focus`] says a
/// focus's.
pub fn speak(cx: &mut Cx, on: &On, presented: &Presented, reason: Reason, said: Said) {
    let text = text_content(cx, on);
    let spans = object_speech(cx, (on, text), presented, reason, said);
    utter(cx, on, reason, Speech::from(spans));
}

/// Speaks the focus `focus` of `on` as [`speak`] does for the reason of a
/// focus, then, when its text is read in place of its value, what its text
/// says, read by `Cx::focus_text` before anything is said or cached:
/// NVDA's `speakObject` (`speech/speech.py` 896 to 923).
///
/// # Errors
///
/// The text's read, which has no answer: nothing is said.
pub async fn speak_focus(cx: &mut Cx, on: &On, focus: &Gained) -> Result<(), GaveUp> {
    let content = text_content(cx, on);
    let text = match (content, on) {
        (TextContent::Read, On::Focus(handle)) => match handle.node() {
            Some(node) => cx.focus_text(&node).await?,
            None => None,
        },
        _ => None,
    };
    let presented = focus.presented();
    let on_text = (on, content);
    let said = if focus.selected_alone() {
        Said::ObjectSelectedAlone
    } else {
        Said::Object
    };
    let mut spans = object_speech(cx, on_text, presented, Reason::Focus, said);
    spans.extend(text.as_ref().map(focus_text::speech));
    utter(cx, on, Reason::Focus, Speech::from(spans));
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
    match (reason, on) {
        (Reason::Focus | Reason::FocusEntered, On::Focus(focus)) => cx.say_about(focus, speech),
        (Reason::Focus | Reason::FocusEntered, On::Ancestor(ancestor)) => {
            cx.say_about_ancestor(ancestor, speech);
        }
        (Reason::Focus | Reason::FocusEntered, On::Element(_))
        | (Reason::Change | Reason::OnlyCache, _) => cx.say(speech),
    }
}

/// Remembers `said` of `presented` as said of the control `on`, with nothing
/// spoken: NVDA's `ONLYCACHE`, which allows the properties a focus does
/// (`speech/speech.py` 937 to 1022 and 770 to 776). A control outside the
/// focus ancestry keeps nothing.
pub fn remember(cx: &mut Cx, on: &On, presented: &Presented, said: Said) {
    let text = text_content(cx, on);
    let _nothing = object_speech(cx, (on, text), presented, Reason::OnlyCache, said);
}

/// NVDA's `getObjectPropertiesSpeech` (`speech/speech.py` 693 to 841) for
/// what `said` allows: the values fetched cached in the control's
/// `Reported`, then for a change only what changed against that cache,
/// then `getPropertiesSpeech` with the tree level last put first, given
/// whether the control's text is read in place of its value
/// ([`text_content`]).
fn object_speech(
    cx: &mut Cx,
    (on, text): (&On, TextContent),
    presented: &Presented,
    reason: Reason,
    said: Said,
) -> Vec<Span> {
    let entry = on.ancestry_entry();
    let old = reported(cx, on);
    let allowed = match said {
        Said::Object | Said::ObjectSelectedAlone => speech::allowed(reason, text, presented.role),
        Said::Only(changed) => Allowed::only(changed),
    };
    let mut values = Values::fetch(presented, allowed, reason);
    if let Some(entry) = entry {
        let cached = values.clone();
        cx.change(move |core| {
            if let Some(reported) = core.focus.reported_mut(&entry) {
                reported.remember(&cached);
            }
        });
    }
    if reason == Reason::OnlyCache {
        return Vec::new();
    }
    if reason == Reason::Change
        && let Some(old) = &old
    {
        old.unchanged(&mut values);
    }
    // Once it is cached, so that a later "not selected" is a change
    // (`speech/speech.py` 814 and 815).
    if said == Said::ObjectSelectedAlone {
        values.leave_out_selected();
    }
    let level_first = cx.read(|core| core.features.announcement.level_first());
    let (spans, first) = speech::properties_speech(reason, &values, level_first);
    if let Some(first) = first {
        cx.change(move |core| core.features.announcement.put_first(first));
    }
    spans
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
    fn remember(&mut self, values: &Values) {
        fn keep<T: Clone>(into: &mut LastReported<T>, fetched: &Fetched<T>) {
            if let Some(value) = fetched.got() {
                *into = LastReported::Was(value.clone());
            }
        }
        keep(&mut self.name, &values.name);
        keep(&mut self.value, &values.value);
        keep(&mut self.states, &values.states);
        if let Some(description) = values.plain.get(&Plain::Description) {
            self.description = LastReported::Was(description.clone());
        }
    }

    /// Leaves out of `values` what the cache holds unchanged, and splits the
    /// states into those gained and those lost (`speech/speech.py` 777 to
    /// 786).
    fn unchanged(&self, values: &mut Values) {
        fn drop_same<T: PartialEq>(cached: &LastReported<T>, fetched: &mut Fetched<T>) {
            if let (LastReported::Was(was), Some(now)) = (cached, fetched.got())
                && was == now
            {
                *fetched = Fetched::Not;
            }
        }
        drop_same(&self.name, &mut values.name);
        drop_same(&self.value, &mut values.value);
        if let LastReported::Was(was) = &self.description
            && values.plain.get(&Plain::Description) == Some(was)
        {
            values.plain.remove(&Plain::Description);
        }
        if let (LastReported::Was(was), Some(now)) = (&self.states, values.states.got()) {
            let (was, now) = (*was, *now);
            if was == now {
                values.states = Fetched::Not;
            } else {
                values.states = Fetched::Got(difference(now, was));
                values.lost = difference(was, now);
            }
        }
    }
}

#[cfg(test)]
#[path = "announcement/announcement_tests.rs"]
mod tests;
