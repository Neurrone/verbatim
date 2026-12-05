//! What a control is presented as, and what was last said of it: NVDA's
//! output reasons, the properties an announcement speaks, and its
//! `_speakObjectPropertiesCache` (`docs/porting/speech.md`). The default's
//! handlers are in [`default`].

pub mod default;

use verbatim_model::{Role, StateSet};

use crate::features::FocusRead;
use crate::features::behaviours::{self, Judged, PRESENT, Rules};
use crate::machinery::cx::Cx;
use crate::machinery::what::On;

/// Why an object is spoken, which picks the properties said (NVDA's
/// `OutputReason`, `controlTypes/outputReason.py` 9 to 31, but `MESSAGE`,
/// which speaks text, and `ONLYCACHE`, which is [`remember`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The focus moved to it.
    Focus,
    /// The focus entered it, an ancestor.
    FocusEntered,
    /// The mouse moved to it.
    Mouse,
    /// The user asked.
    Query,
    /// A property of it changed.
    Change,
    /// Say-all reads it.
    SayAll,
    /// The caret moved into it.
    Caret,
    /// Quick navigation moved to it.
    QuickNav,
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
    let _ = reason;
    remember(cx, on, presented, said);
}

/// Remembers `said` of `presented` as said of the control `on`, with nothing
/// spoken: NVDA's `ONLYCACHE`. A control outside the focus line keeps nothing.
pub fn remember(cx: &mut Cx, on: &On, presented: &Presented, said: Said) {
    let Some(entry) = on.line_entry() else {
        return;
    };
    let presented = presented.clone();
    cx.change(move |core| {
        if let Some(reported) = core.focus.reported_mut(entry) {
            reported.remember(&presented, said);
        }
    });
}

impl Reported {
    fn remember(&mut self, presented: &Presented, said: Said) {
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
        if all || said == Said::Value {
            self.value = LastReported::Was(value.clone());
        }
        if all || said == Said::States {
            self.states = LastReported::Was(*states);
        }
        if all || said == Said::Description {
            self.description = LastReported::Was(description.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::{State, StateSet};

    use super::{Heard, LastReported, Presented, Reported, name_heard, states_changed};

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
}
