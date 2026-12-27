//! The settings dialog's state, with no window: what each control shows and
//! whether its change was sent, and whether the window waits for a keep.
//!
//! - A control's change waits here until OK or Apply sends it in a keep, and goes
//!   back to waiting where Core took nothing of that keep. A value Core shows is
//!   taken by a control whose change does not wait, once its keep is answered.
//! - One keep is out at a time. OK closes the window once a keep is answered as
//!   good and no control was changed since; otherwise it sends one more.
//! - The window's state ends before any widget does, so that nothing is sent
//!   after [`FromDialog::Cancel`], whatever a control that is being destroyed
//!   tells.

use std::num::NonZeroU64;

use verbatim_config::ConfigValue;
use verbatim_config::dialog::{
    Change, ChangeNumber, FromDialog, How, Problem, SettingAt, Shown, ToDialog, Words,
};
use verbatim_config::pages::{Control, Kind, Page};
use verbatim_log::{self as log, Category};

/// A control's place among all of the dialog's, the pages' one after the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ControlAt(pub(crate) usize);

/// The settings dialog, open or not, over the whole run.
#[derive(Debug)]
pub(crate) struct Dialog {
    /// The number of the newest change sent, by any window; 0 before the first.
    sent: u64,
    /// The window's state, while it is open.
    window: Option<Window>,
}

/// What an open window holds.
#[derive(Debug)]
struct Window {
    controls: Vec<Held>,
    stage: Stage,
}

/// Whether a keep of the window is out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// None is.
    Open,
    /// The keep of this number is.
    Keeping { number: ChangeNumber, then: Then },
}

/// What the window does once a keep is answered as good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    /// It stays, as Apply asks.
    Stay,
    /// It closes, as OK asks.
    Close,
}

/// A control and what it holds.
#[derive(Debug)]
struct Held {
    control: Control,
    state: State,
}

/// What a control holds.
#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    /// The value Core showed.
    Shown(ConfigValue),
    /// The user's, not yet sent.
    Edited(ConfigValue),
    /// The user's, sent in the keep of this number.
    Sent(ChangeNumber, ConfigValue),
    /// None: Core has no such setting, or no value this control can show.
    Gone,
}

/// What a control's widget is to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct View {
    /// Its value as the widget holds it ([`position`]); none leaves the widget's.
    pub(crate) position: Option<i32>,
    /// Whether the user can change it.
    pub(crate) available: bool,
}

/// What Core's messages come to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Taken {
    /// What becomes of the window.
    pub(crate) next: Next,
    /// What to tell the user of, in order.
    pub(crate) failures: Vec<Failure>,
}

/// What becomes of the window.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Nothing.
    Stay,
    /// It stays, and what Apply asked for is kept, so the focus goes to the list
    /// of categories, as NVDA's does (`nvda/source/gui/settingsDialogs.py`,
    /// `onApply` of both dialogs and `postInit`).
    Applied,
    /// It stays until this too is answered.
    Post(FromDialog),
    /// It closes: its state has ended.
    Close,
}

/// What the user is told of in a box.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// Nothing of the open window's keep was taken, because of the controls with
    /// these labels.
    NotTaken(Vec<Words>),
    /// The settings file was not written.
    NotSaved(Asker),
}

/// Whose keep it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asker {
    /// The open window's.
    Open,
    /// One that has closed.
    Closed,
}

/// `value` as a widget of `kind` holds it: 1 or 0 for a check box, an option's
/// place in its list, or the number; none where the control cannot show it.
fn position(kind: &Kind, value: &ConfigValue) -> Option<i32> {
    match (kind, value) {
        (Kind::Check, ConfigValue::Flag(on)) => Some(i32::from(*on)),
        (Kind::Choice(options), ConfigValue::Text(chosen)) => options
            .iter()
            .position(|option| option.value == *chosen)
            .and_then(|place| i32::try_from(place).ok()),
        (Kind::Number { least, most }, ConfigValue::Integer(number)) => i32::try_from(*number)
            .ok()
            .filter(|number| (*least..=*most).contains(number)),
        (
            Kind::Check | Kind::Choice(_) | Kind::Number { .. },
            ConfigValue::Flag(_) | ConfigValue::Text(_) | ConfigValue::Integer(_),
        ) => None,
    }
}

/// The value a widget of `kind` at `position` has: [`position`] the other way.
fn value(kind: &Kind, position: i32) -> Option<ConfigValue> {
    match kind {
        Kind::Check => match position {
            0 => Some(ConfigValue::Flag(false)),
            1 => Some(ConfigValue::Flag(true)),
            _ => None,
        },
        Kind::Choice(options) => options
            .get(usize::try_from(position).ok()?)
            .map(|option| ConfigValue::Text(option.value.clone())),
        Kind::Number { least, most } => (*least..=*most)
            .contains(&position)
            .then(|| ConfigValue::Integer(position.into())),
    }
}

impl State {
    const fn value(&self) -> Option<&ConfigValue> {
        match self {
            Self::Shown(value) | Self::Edited(value) | Self::Sent(_, value) => Some(value),
            Self::Gone => None,
        }
    }
}

impl Held {
    /// What `shown` has for `control`.
    fn shown(control: &Control, shown: &Shown) -> State {
        let value = shown
            .values
            .iter()
            .find(|(setting, _)| *setting == control.setting)
            .map(|(_, value)| value);
        match value {
            Some(value) if position(&control.kind, value).is_some() => State::Shown(value.clone()),
            other => {
                log::warning!(
                    Category::Gui,
                    setting = ?control.setting, value = ?other,
                    "a control of the settings dialog has no value it can show"
                );
                State::Gone
            }
        }
    }
}

impl Window {
    fn held(&self, setting: &SettingAt) -> Option<&Held> {
        self.controls
            .iter()
            .find(|held| held.control.setting == *setting)
    }

    fn view(&self, held: &Held) -> View {
        let off = held.control.off_while.as_ref().is_some_and(|check| {
            self.held(check).and_then(|held| held.state.value()) == Some(&ConfigValue::Flag(true))
        });
        View {
            position: held
                .state
                .value()
                .and_then(|value| position(&held.control.kind, value)),
            available: held.state != State::Gone && !off,
        }
    }

    /// Sends every waiting change as the keep `number`, which may be none: Core
    /// saves its file at each.
    fn keep(&mut self, number: ChangeNumber, then: Then) -> FromDialog {
        let mut changes = Vec::new();
        for held in &mut self.controls {
            if let State::Edited(value) = &held.state {
                changes.push(Change {
                    setting: held.control.setting.clone(),
                    value: value.clone(),
                });
                held.state = State::Sent(number, value.clone());
            }
        }
        self.stage = Stage::Keeping { number, then };
        FromDialog::Change {
            number,
            changes,
            how: How::Keep,
        }
    }

    /// Takes the refusal of the keep that is out: its changes wait again, but for
    /// one of a setting that is no more. The answer is what `problems` come to.
    fn refused(&mut self, number: ChangeNumber, problems: &[Problem]) -> Option<Failure> {
        let mut named = Vec::new();
        let mut saved = true;
        for problem in problems {
            match problem {
                Problem::NoSuchSetting(setting)
                | Problem::NotAllowed(setting)
                | Problem::NotRunning(setting) => named.push(
                    self.held(setting)
                        .map_or(Words::Text(setting.name.clone()), |held| {
                            held.control.label.clone()
                        }),
                ),
                // TODO(port): with the controls that ask for a synthesizer or a
                // device (docs/roadmap/gui.md). No control sends either today.
                Problem::CouldNotUse(change) => log::defect!(
                    Category::Gui,
                    ?change,
                    "the settings dialog was refused what no control of it asks for"
                ),
                Problem::NotSaved => saved = false,
            }
        }
        if named.is_empty() {
            return (!saved).then_some(Failure::NotSaved(Asker::Open));
        }
        for held in &mut self.controls {
            if problems.contains(&Problem::NoSuchSetting(held.control.setting.clone())) {
                held.state = State::Gone;
            } else if let State::Sent(sent, value) = &held.state
                && *sent == number
            {
                held.state = State::Edited(value.clone());
            }
        }
        Some(Failure::NotTaken(named))
    }

    /// Takes what Core shows, once it has `answered` every change up to a number.
    fn show(&mut self, shown: &Shown, answered: Option<ChangeNumber>) {
        for held in &mut self.controls {
            let takes = match &held.state {
                State::Shown(_) | State::Gone => true,
                State::Edited(_) => false,
                State::Sent(number, _) => answered >= Some(*number),
            };
            if takes {
                held.state = Held::shown(&held.control, shown);
            }
        }
    }
}

impl Dialog {
    /// The dialog, not yet opened.
    pub(crate) const fn new() -> Self {
        Self {
            sent: 0,
            window: None,
        }
    }

    /// A window of `pages` opens with what Core has `shown`.
    pub(crate) fn open(&mut self, pages: &[Page], shown: &Shown) {
        let controls = pages.iter().flat_map(|page| &page.controls);
        self.window = Some(Window {
            controls: controls
                .map(|control| Held {
                    control: control.clone(),
                    state: Held::shown(control, shown),
                })
                .collect(),
            stage: Stage::Open,
        });
    }

    /// What each control's widget is to show, in their order; none where no
    /// window is open.
    pub(crate) fn views(&self) -> Vec<View> {
        self.window.as_ref().map_or_else(Vec::new, |window| {
            let views = window.controls.iter().map(|held| window.view(held));
            views.collect()
        })
    }

    /// The user moved the widget of `control` to `position`. A widget that tells of
    /// it once its window's state has ended is not heard.
    pub(crate) fn edited(&mut self, ControlAt(control): ControlAt, position: i32) {
        let Some(window) = &mut self.window else {
            return;
        };
        let held = window.controls.get_mut(control);
        let edit = held.and_then(|held| Some((value(&held.control.kind, position)?, held)));
        if let Some((value, held)) = edit {
            held.state = State::Edited(value);
        } else {
            log::defect!(
                Category::Gui,
                control,
                position,
                "the settings dialog's window told of a value its control does not have"
            );
        }
    }

    /// OK: what to send, if anything. The window closes once all is kept.
    pub(crate) fn ok(&mut self) -> Option<FromDialog> {
        self.asked(Then::Close)
    }

    /// Apply: what to send, if anything.
    pub(crate) fn apply(&mut self) -> Option<FromDialog> {
        self.asked(Then::Stay)
    }

    fn asked(&mut self, asked: Then) -> Option<FromDialog> {
        let window = self.window.as_mut()?;
        match &mut window.stage {
            Stage::Open => Some(window.keep(next(&mut self.sent), asked)),
            // It is under way, and what was changed since waits.
            Stage::Keeping { then, .. } => {
                if asked == Then::Close {
                    *then = Then::Close;
                }
                None
            }
        }
    }

    /// Cancel, Escape or the window's close button: the window's state ends, and
    /// this is the last it sends.
    pub(crate) fn cancel(&mut self) -> Option<FromDialog> {
        self.window.take().map(|_| FromDialog::Cancel)
    }

    /// Takes all Core has `told`, in order, and the newest of what it shows.
    pub(crate) fn take(&mut self, told: &[ToDialog]) -> Taken {
        let mut taken = Taken {
            next: Next::Stay,
            failures: Vec::new(),
        };
        let mut newest = None;
        let mut answered = None;
        for told in told {
            match told {
                ToDialog::Show { shown, .. } => newest = Some(shown),
                ToDialog::Answer {
                    number,
                    shown,
                    problems,
                } => {
                    newest = Some(shown);
                    answered = answered.max(Some(*number));
                    self.answered(*number, problems, &mut taken);
                }
            }
        }
        if let (Some(window), Some(shown)) = (&mut self.window, newest) {
            window.show(shown, answered);
        }
        taken
    }

    /// Takes the answer of the change `number` into `taken`.
    fn answered(&mut self, number: ChangeNumber, problems: &[Problem], taken: &mut Taken) {
        let waiting = self.window.as_mut().and_then(|window| match window.stage {
            Stage::Keeping { number: out, then } if out == number => Some((window, then)),
            Stage::Keeping { .. } | Stage::Open => None,
        });
        let Some((window, then)) = waiting else {
            // Of a window that has closed only a failed save is still news.
            if problems.contains(&Problem::NotSaved) {
                taken.failures.push(Failure::NotSaved(Asker::Closed));
            }
            return;
        };
        window.stage = Stage::Open;
        if !problems.is_empty() {
            taken.failures.extend(window.refused(number, problems));
            return;
        }
        let edited = |held: &Held| matches!(held.state, State::Edited(_));
        taken.next = match then {
            Then::Stay => Next::Applied,
            Then::Close if window.controls.iter().any(edited) => {
                Next::Post(window.keep(next(&mut self.sent), Then::Close))
            }
            Then::Close => {
                self.window = None;
                Next::Close
            }
        };
    }
}

/// The number of the next change, after the `sent` newest.
fn next(sent: &mut u64) -> ChangeNumber {
    *sent = sent.saturating_add(1);
    ChangeNumber(NonZeroU64::new(*sent).unwrap_or(NonZeroU64::MIN))
}

pub(crate) mod window;

#[cfg(test)]
mod tests;
