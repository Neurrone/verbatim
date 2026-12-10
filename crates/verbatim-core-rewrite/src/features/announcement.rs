//! What a control is presented as, and what was last said of it: NVDA's
//! output reasons, the properties an announcement speaks, and its
//! `_speakObjectPropertiesCache` (`docs/porting/speech.md`). The default's
//! handlers are in [`default`].

pub mod default;
mod presentation;
mod speech;

use std::num::NonZeroU32;

pub use presentation::Shape;
pub use speech::Position;
use verbatim_model::{Role, StateSet};

use crate::core::NotSend;
use crate::features::FocusRead;
use crate::features::behaviours::{self, Behaviours, Is, Judged, PRESENT, Rules};
use crate::machinery::cx::Cx;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::speech::{Span, Speech};
use crate::machinery::what::On;

// The records an announcement fetches with, defined here so that their
// fields are private to the announcement, and made and read by
// [`speech`].

/// The properties an announcement fetches, each an independent permission
/// as NVDA's dict of allowed properties is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "NVDA's allowed properties are independent flags"
)]
struct Allowed {
    name: bool,
    role: bool,
    value: bool,
    states: bool,
    description: bool,
    shortcut: bool,
    position: bool,
    level: bool,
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
    name: Fetched<Option<String>>,
    role: Fetched<Option<Role>>,
    value: Fetched<Option<String>>,
    states: Fetched<StateSet>,
    lost: StateSet,
    description: Fetched<Option<String>>,
    shortcut: Fetched<Option<String>>,
    position: Fetched<Option<Position>>,
    level: Fetched<Option<NonZeroU32>>,
    /// The role the speech judges by, `_role`.
    real_role: Option<Role>,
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
    shortcut: Option<String>,
    position: Option<Position>,
    level: Option<NonZeroU32>,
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
            name: read.name().or_empty().cloned(),
            role: read.role().or_empty().copied(),
            value: read.value().or_empty().cloned(),
            states: read.states().or_empty().copied().unwrap_or_default(),
            description: read.description().or_empty().cloned(),
            shortcut: read.keyboard_shortcut().or_empty().cloned(),
            position: Position::of(
                read.position_in_set().or_empty().copied(),
                read.set_size().or_empty().copied(),
            ),
            level: read.level().or_empty().copied().and_then(NonZeroU32::new),
        }
    }

    /// Overrides its name.
    pub(crate) fn set_name(&mut self, name: Option<String>) {
        self.name = name;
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
#[derive(Clone, Debug, Default)]
pub struct Reported {
    name: LastReported<Option<String>>,
    value: LastReported<Option<String>>,
    states: LastReported<StateSet>,
    description: LastReported<Option<String>>,
}

/// One property's last said value.
#[derive(Clone, Debug, Default)]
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
/// remembers what it said in the control's `Reported`: NVDA's `speakObject`
/// for a whole object and `speakObjectProperties` for one property
/// (`speech/speech.py` 850 to 934).
// TODO(port): the line that `speakObject` reads of a focus with text
// (905 to 923), the text build's.
pub fn speak(cx: &mut Cx, on: &On, presented: &Presented, reason: Reason, said: Said) {
    let speech = object_speech(cx, on, presented, reason, said);
    utter(cx, on, reason, speech);
}

/// Says `speech` of `on`: speech about the focus, or an ancestor it
/// entered, as speech the next commit drops as stale once it is no longer
/// in the focus line, NVDA's `FocusLossCancellableSpeechCommand`, which a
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
/// focus line keeps nothing.
pub fn remember(cx: &mut Cx, on: &On, presented: &Presented, said: Said) {
    let _nothing = object_speech(cx, on, presented, Reason::OnlyCache, said);
}

/// NVDA's `getObjectPropertiesSpeech` (`speech/speech.py` 693 to 841) for
/// what `said` allows: the values fetched cached in the control's
/// `Reported`, then for a change only what changed against that cache,
/// then `getPropertiesSpeech` with the tree level last put first.
fn object_speech(
    cx: &mut Cx,
    on: &On,
    presented: &Presented,
    reason: Reason,
    said: Said,
) -> Speech {
    let entry = on.line_entry();
    let (text, old) = match &entry {
        Some(entry) => cx.read_for(
            |core, entry| {
                let behaviours = core.focus.behaviours_at(entry);
                let text = behaviours.map_or(TextContent::NotRead, TextContent::of);
                (text, core.focus.reported(entry))
            },
            entry.clone(),
        ),
        None => (TextContent::NotRead, None),
    };
    let allowed = match said {
        Said::Object => speech::allowed(reason, text, presented.role),
        Said::Name | Said::Value | Said::States | Said::Description => Allowed::only(said),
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
        return Speech::from(Vec::<Span>::new());
    }
    if reason == Reason::Change
        && let Some(old) = &old
    {
        old.unchanged(&mut values);
    }
    let level_first = cx.read(|core| core.features.announcement.level_first());
    let (spans, first) = speech::properties_speech(reason, &values, level_first);
    if let Some(first) = first {
        cx.change(move |core| core.features.announcement.put_first(first));
    }
    Speech::from(spans)
}

/// The announcement's own record: the tree level last put first, NVDA's
/// `_speechState.oldTreeLevel` (`speech/speech.py` 2191 to 2203).
#[derive(Debug, Default)]
pub struct Announcement {
    level_first: LastReported<NonZeroU32>,
    _not_send: NotSend,
}

impl Announcement {
    /// The level last put first, if one was.
    fn level_first(&self) -> Option<NonZeroU32> {
        match self.level_first {
            LastReported::Was(level) => Some(level),
            LastReported::Never => None,
        }
    }

    /// `level` was put first.
    const fn put_first(&mut self, level: NonZeroU32) {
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
        keep(&mut self.description, &values.description);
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
        drop_same(&self.description, &mut values.description);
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
mod tests {
    use verbatim_model::{State, StateSet};

    use super::Values;
    use super::speech::allowed;
    use super::{
        Heard, LastReported, Presented, Reason, Reported, TextContent, description_heard,
        name_heard, states_changed, value_heard,
    };
    use crate::features::announcement::Allowed;
    use crate::features::announcement::Said;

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

    /// Caches what an announcement for `reason` saying `said` of
    /// `presented` fetches, with text read or not.
    fn remember(
        reported: &mut Reported,
        presented: &Presented,
        reason: Reason,
        said: Said,
        text: TextContent,
    ) {
        let allows = match said {
            Said::Object => allowed(reason, text, presented.role),
            Said::Name | Said::Value | Said::States | Said::Description => Allowed::only(said),
        };
        reported.remember(&Values::fetch(presented, allows, reason));
    }

    /// NVDA's `getObjectPropertiesSpeech` drops a description equal to the
    /// name for any reason but a change, before it updates its cache, so the
    /// cache keeps what it held (`speech/speech.py` 752 to 757 and 770 to
    /// 773); a change caches it.
    #[test]
    fn a_focus_caches_no_description_that_is_its_name_and_a_change_does() {
        let mut reported = Reported::default();
        let (focus, object, plain) = (Reason::Focus, Said::Object, TextContent::NotRead);
        remember(&mut reported, &save(), focus, object, plain);
        assert_eq!(description_heard(Some(&reported), &save()), Heard::New);
        assert_eq!(name_heard(Some(&reported), &save()), Heard::Already);
        let other = Presented {
            description: Some("Keep".to_owned()),
            ..save()
        };
        remember(&mut reported, &other, focus, object, plain);
        remember(&mut reported, &save(), focus, object, plain);
        assert_eq!(description_heard(Some(&reported), &other), Heard::Already);
        remember(
            &mut reported,
            &save(),
            Reason::Change,
            Said::Description,
            plain,
        );
        assert_eq!(description_heard(Some(&reported), &save()), Heard::Already);
    }

    /// NVDA allows no value for a control whose text is read
    /// (`speech/speech.py` 1020 to 1021), so its focus caches none; a value
    /// change caches it.
    #[test]
    fn a_focus_whose_text_is_read_caches_no_value_and_a_change_does() {
        let mut reported = Reported::default();
        remember(
            &mut reported,
            &save(),
            Reason::Focus,
            Said::Object,
            TextContent::Read,
        );
        assert_eq!(value_heard(Some(&reported), &save()), Heard::New);
        remember(
            &mut reported,
            &save(),
            Reason::Change,
            Said::Value,
            TextContent::Read,
        );
        assert_eq!(value_heard(Some(&reported), &save()), Heard::Already);
        let mut plain = Reported::default();
        remember(
            &mut plain,
            &save(),
            Reason::Focus,
            Said::Object,
            TextContent::NotRead,
        );
        assert_eq!(value_heard(Some(&plain), &save()), Heard::Already);
    }
}
