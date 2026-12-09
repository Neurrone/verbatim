//! What a control is presented as, and what was last said of it: NVDA's
//! output reasons, the properties an announcement speaks, and its
//! `_speakObjectPropertiesCache` (`docs/porting/speech.md`). The default's
//! handlers are in [`default`].

pub mod default;

use verbatim_model::{Role, StateSet};

use crate::features::FocusRead;
use crate::features::behaviours::{self, Behaviours, Is, Judged, PRESENT, Rules};
use crate::machinery::cx::Cx;
use crate::machinery::focus::FocusHandle;
use crate::machinery::speech::{Span, Speech};
use crate::machinery::what::On;

/// Why an object is spoken, which picks the properties said and cached
/// (NVDA's `OutputReason`, `controlTypes/outputReason.py` 9 to 31). A reason
/// joins with its first caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The focus moved to it.
    Focus,
    /// A property of it changed.
    Change,
    /// The user asked for it: NVDA's `QUERY`.
    Query,
}

/// What an event presents a control as: what was read of it, with what
/// rules and behaviours override. Computed for each event, never kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Presented {
    name: Option<String>,
    role: Option<Role>,
    value: Option<String>,
    /// None when it reports none, as NVDA's `NVDAObject.states` is an empty
    /// set.
    states: StateSet,
    description: Option<String>,
}

impl Presented {
    /// What `read` presents of a control with `behaviours`: what was read,
    /// with each behaviour's overrides ([`PRESENT`]), then the node rules. A
    /// control whose behaviours are unread is presented with no override.
    #[must_use]
    pub fn of(read: &FocusRead, behaviours: Judged, rules: &Rules<'_>) -> Self {
        let mut presented = Self::read(read);
        if let Some(behaviours) = behaviours.known() {
            behaviours::present_by(&mut presented, behaviours, PRESENT);
        }
        rules.present(&mut presented);
        presented
    }

    /// What `read` says, with nothing overridden.
    pub(crate) fn read(read: &FocusRead) -> Self {
        Self {
            name: read.name().cloned(),
            role: read.role().copied(),
            value: read.value().cloned(),
            states: read.states().copied().unwrap_or_default(),
            description: read.description().cloned(),
        }
    }

    /// Overrides its role.
    pub(crate) fn set_role(&mut self, role: Option<Role>) {
        self.role = role;
    }

    /// Overrides its value.
    pub(crate) fn set_value(&mut self, value: Option<String>) {
        self.value = value;
    }

    /// Its name.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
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
        self.description.as_deref()
    }

    /// Applies a hook's `rewrite`, for this announcement only.
    pub(crate) fn rewrite(&mut self, rewrite: Rewrite) {
        let Rewrite {
            name,
            value,
            states,
            description,
        } = rewrite;
        self.name = name.or(self.name.take());
        self.value = value.or(self.value.take());
        self.states = states.or(self.states);
        self.description = description.or(self.description.take());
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

/// What was last said of a control of the focus line, property by property:
/// NVDA's `_speakObjectPropertiesCache` (`speech/speech.py` 770 to 786).
/// Only this module's speaking functions write it, and only an event's diff
/// shows it to other code.
#[derive(Debug, Default)]
pub struct Reported {
    name: LastReported<Option<String>>,
    value: LastReported<Option<String>>,
    states: LastReported<StateSet>,
    description: LastReported<Option<String>>,
}

/// One property's last said value.
#[derive(Debug, Default)]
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

/// Whether the name `now` presents was said.
pub(crate) fn name_heard(reported: Option<&Reported>, now: &Presented) -> Heard {
    reported.map_or(Heard::New, |reported| reported.name.heard(&now.name))
}

/// Whether the value `now` presents was said.
pub(crate) fn value_heard(reported: Option<&Reported>, now: &Presented) -> Heard {
    reported.map_or(Heard::New, |reported| reported.value.heard(&now.value))
}

/// Whether the description `now` presents was said.
pub(crate) fn description_heard(reported: Option<&Reported>, now: &Presented) -> Heard {
    let now = &now.description;
    reported.map_or(Heard::New, |reported| reported.description.heard(now))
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
    /// Its name.
    Name,
    /// Its value.
    Value,
    /// Its states.
    States,
    /// Its description.
    Description,
}

/// Speaks `presented` of the control `on`, for `reason`, saying `said`, and
/// remembers what it said in the control's `Reported`, NVDA's
/// `speakObjectProperties`.
// TODO(port): the speech itself, `getPropertiesSpeech` with the properties
// each reason allows (`speech/speech.py` 937 to 1022); until then it remembers
// what it would say and says nothing.
pub fn speak(cx: &mut Cx, on: &On, presented: &Presented, reason: Reason, said: Said) {
    let speech = Speech::from(Vec::<Span>::new());
    utter(cx, on, reason, speech);
    cache(cx, on, presented, reason, said);
}

/// Speaks `presented` of an object a navigator command reached, for
/// `reason`, caching nothing: NVDA's `speakObject` of a new instance, whose
/// cache starts empty (`speech/speech.py` 770 to 773). `focus` is the
/// committed focus when the object is it, whose speech for `Reason::Focus`
/// the next commit drops as stale (826 to 830).
pub fn speak_object(
    cx: &mut Cx,
    focus: Option<&FocusHandle>,
    presented: &Presented,
    reason: Reason,
) {
    let speech = object_speech(presented, reason);
    match (reason, focus) {
        (Reason::Focus, Some(focus)) => cx.say_about(focus, speech),
        (Reason::Focus | Reason::Change | Reason::Query, _) => cx.say(speech),
    }
}

/// What is said of `presented` for `reason`.
// TODO(port): `getPropertiesSpeech` with the properties each reason allows
// (`speech/speech.py` 937 to 1022); until then nothing.
fn object_speech(_presented: &Presented, _reason: Reason) -> Speech {
    Speech::from(Vec::<Span>::new())
}

/// Says `speech` of `on`: the focus's announcement for `Reason::Focus` as
/// speech the next commit drops as stale once it is no longer current, NVDA's
/// `FocusLossCancellableSpeechCommand` (`speech/speech.py` 826 to 830), and
/// anything else plain. An ancestor the focus entered is said plain, as
/// NVDA's `FOCUSENTERED` carries no such command.
fn utter(cx: &mut Cx, on: &On, reason: Reason, speech: Speech) {
    match (reason, on) {
        (Reason::Focus, On::Focus(focus)) => cx.say_about(focus, speech),
        (Reason::Focus | Reason::Change | Reason::Query, _) => cx.say(speech),
    }
}

/// Remembers `said` of `presented` as said of the control `on`, with nothing
/// spoken: NVDA's `ONLYCACHE`, which allows the properties a focus does
/// (`speech/speech.py` 937 to 1022 and 750 to 757). A control outside the
/// focus line keeps nothing.
pub fn remember(cx: &mut Cx, on: &On, presented: &Presented, said: Said) {
    cache(cx, on, presented, Reason::Focus, said);
}

/// Writes what `speak` or `remember` says of `on` into its `Reported`.
fn cache(cx: &mut Cx, on: &On, presented: &Presented, reason: Reason, said: Said) {
    let Some(entry) = on.line_entry() else {
        return;
    };
    let presented = presented.clone();
    cx.change(move |core| {
        let Some(behaviours) = core.focus.behaviours_at(entry) else {
            return;
        };
        let text = TextContent::of(behaviours);
        if let Some(reported) = core.focus.reported_mut(entry) {
            reported.remember(&presented, (reason, said), text);
        }
    });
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
    /// Caches what an announcement for `reason` saying `said` speaks of
    /// `presented`, as `getObjectPropertiesSpeech` caches only the
    /// properties it fetched (`speech/speech.py` 703 to 773): a whole object's
    /// value is left out when its text is read, and its description when it
    /// is the name, which a change alone reports (752 to 757). A property
    /// left out keeps what was cached of it, as NVDA's cache is updated
    /// with only the values fetched.
    // TODO(port): `reportObjectDescriptions` off, which allows no
    // description (983 to 984), once the setting is in Verbatim's settings.
    fn remember(
        &mut self,
        presented: &Presented,
        (reason, said): (Reason, Said),
        text: TextContent,
    ) {
        let Presented {
            name,
            value,
            states,
            description,
            role: _,
        } = presented;
        let all = said == Said::Object;
        if all || said == Said::Name {
            self.name = LastReported::Was(name.clone());
        }
        if (all && text == TextContent::NotRead) || said == Said::Value {
            self.value = LastReported::Was(value.clone());
        }
        if all || said == Said::States {
            self.states = LastReported::Was(*states);
        }
        let named_alike = description.as_deref().is_some_and(|said| !said.is_empty())
            && description == name
            && reason != Reason::Change;
        if (all && !named_alike) || said == Said::Description {
            self.description = LastReported::Was(description.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::{State, StateSet};

    use super::{
        Heard, LastReported, Presented, Reason, Reported, Said, TextContent, description_heard,
        name_heard, states_changed, value_heard,
    };

    fn set(states: &[State]) -> StateSet {
        states.iter().copied().collect()
    }

    #[test]
    fn the_states_gained_and_lost_are_against_those_last_said() {
        let reported = Reported {
            states: LastReported::Was(set(&[State::Checked, State::Focusable])),
            ..Reported::default()
        };
        let now = set(&[State::Focusable, State::Selected]);
        let diff = (set(&[State::Selected]), set(&[State::Checked]));
        assert_eq!(states_changed(Some(&reported), now), diff);
    }

    #[test]
    fn a_control_never_reported_gains_every_state_and_hears_every_value() {
        let now = set(&[State::Checked]);
        let gained = (now, StateSet::new());
        let never = Reported::default();
        assert_eq!(states_changed(Some(&never), now), gained);
        assert_eq!(states_changed(None, now), gained);
        let save = Presented {
            name: Some("Save".to_owned()),
            ..Presented::default()
        };
        assert_eq!(name_heard(Some(&never), &save), Heard::New);
        assert_eq!(name_heard(None, &save), Heard::New);
        let heard = Reported {
            name: LastReported::Was(save.name.clone()),
            ..Reported::default()
        };
        assert_eq!(name_heard(Some(&heard), &save), Heard::Already);
        assert_eq!(name_heard(Some(&heard), &Presented::default()), Heard::New);
    }

    /// A button named and described "Save", with the value "on".
    fn save() -> Presented {
        Presented {
            name: Some("Save".to_owned()),
            value: Some("on".to_owned()),
            description: Some("Save".to_owned()),
            ..Presented::default()
        }
    }

    /// NVDA's `getObjectPropertiesSpeech` drops a description equal to the
    /// name for any reason but a change, before it updates its cache, so the
    /// cache keeps what it held (`speech/speech.py` 752 to 757 and 770 to
    /// 773); a change caches it.
    #[test]
    fn a_focus_caches_no_description_that_is_its_name_and_a_change_does() {
        let mut reported = Reported::default();
        reported.remember(&save(), (Reason::Focus, Said::Object), TextContent::NotRead);
        assert_eq!(description_heard(Some(&reported), &save()), Heard::New);
        assert_eq!(name_heard(Some(&reported), &save()), Heard::Already);
        let other = Presented {
            description: Some("Keep".to_owned()),
            ..save()
        };
        reported.remember(&other, (Reason::Focus, Said::Object), TextContent::NotRead);
        reported.remember(&save(), (Reason::Focus, Said::Object), TextContent::NotRead);
        assert_eq!(description_heard(Some(&reported), &other), Heard::Already);
        let change = (Reason::Change, Said::Description);
        reported.remember(&save(), change, TextContent::NotRead);
        assert_eq!(description_heard(Some(&reported), &save()), Heard::Already);
    }

    /// NVDA allows no value for a control whose text is read
    /// (`speech/speech.py` 1020 to 1021), so its focus caches none; a value
    /// change caches it.
    #[test]
    fn a_focus_whose_text_is_read_caches_no_value_and_a_change_does() {
        let mut reported = Reported::default();
        reported.remember(&save(), (Reason::Focus, Said::Object), TextContent::Read);
        assert_eq!(value_heard(Some(&reported), &save()), Heard::New);
        reported.remember(&save(), (Reason::Change, Said::Value), TextContent::Read);
        assert_eq!(value_heard(Some(&reported), &save()), Heard::Already);
        let mut plain = Reported::default();
        plain.remember(&save(), (Reason::Focus, Said::Object), TextContent::NotRead);
        assert_eq!(value_heard(Some(&plain), &save()), Heard::Already);
    }
}
