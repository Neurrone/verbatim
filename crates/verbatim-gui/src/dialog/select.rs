//! Select Synthesizer's state, part of the state of the settings dialog's window, which
//! it is modal over.

use verbatim_model::synth::SynthId;
use verbatim_settings::ConfigValue;
use verbatim_settings::dialog::{ChangeNumber, FromDialog, Problem, Shown};
use verbatim_settings::pages::Page;

use super::{Dialog, Failure, Held, Stage, Then, could_not_use, next};

/// What an open Select Synthesizer holds.
#[derive(Debug)]
pub(super) struct Select {
    /// The list, whose change is what the user chose last, sent or not, which is
    /// for `switch` to say. It stays where that could not be used, as NVDA's does.
    list: Held<ConfigValue>,
    pub(super) switch: Switch,
}

/// Whether a synthesizer is being switched to, while Select Synthesizer neither
/// takes a choice nor sends one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Switch {
    /// None is.
    No,
    /// The window asked for it in the choice of this number.
    Asked(ChangeNumber),
    /// One is that a window closed since asked for. It has ended once Core shows a
    /// synthesizer that runs.
    AskedBefore,
}

/// What Select Synthesizer is to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectView {
    /// The place of the synthesizer chosen in the list; none leaves the widget's.
    pub(crate) position: Option<i32>,
    /// Whether it says that a synthesizer is being switched to.
    pub(crate) switching: bool,
}

impl Held<ConfigValue> {
    /// The value the control shows.
    fn value(&self) -> Option<&ConfigValue> {
        self.change.as_ref().or(self.core.as_ref())
    }
}

impl Select {
    /// The window opens with what Core has `shown`: at the synthesizer that runs, or
    /// at the one on its way.
    fn new(page: &Page, shown: &Shown) -> Option<Self> {
        let list = page.controls().next()?;
        let switch = match shown.synthesizer {
            Some(_) => Switch::No,
            None => Switch::AskedBefore,
        };
        Some(Self {
            list: Held::shown(list, shown),
            switch,
        })
    }

    /// Takes what Core shows.
    pub(super) fn show(&mut self, shown: &Shown) {
        self.list
            .show(super::value_among(shown, &self.list.control.setting));
        if self.switch == Switch::AskedBefore && shown.synthesizer.is_some() {
            self.switch = Switch::No;
        }
    }

    /// Takes the `problems` its choice ended with: what to tell the user of.
    pub(super) fn refused(&mut self, problems: &[Problem]) -> Vec<Failure> {
        self.switch = Switch::No;
        let list = &self.list;
        let failure = |problem: &Problem| match problem {
            Problem::CouldNotUse(change) => could_not_use(change),
            Problem::NotSaved => Failure::NotSaved,
            Problem::NoSuchSetting(_) | Problem::NotAllowed(_) | Problem::NotRunning(_) => {
                Failure::NotTaken(vec![list.control.label.clone()])
            }
        };
        problems.iter().map(failure).collect()
    }
}

impl Dialog {
    /// Select Synthesizer opens as `page` describes it, with what Core has `shown`:
    /// whether it did, which it does not where it is open, nor over no window.
    pub(crate) fn open_select(&mut self, page: &Page, shown: &Shown) -> bool {
        let Some(window) = &mut self.window else {
            return false;
        };
        if window.select.is_some() {
            return false;
        }
        window.select = Select::new(page, shown);
        if let Stage::Keeping { then, .. } = &mut window.stage {
            *then = Then::Stay;
        }
        window.select.is_some()
    }

    /// Select Synthesizer's state, where it is open.
    fn select(&self) -> Option<&Select> {
        self.window.as_ref()?.select.as_ref()
    }

    /// What Select Synthesizer is to show; none where it is not open.
    pub(crate) fn select_view(&self) -> Option<SelectView> {
        self.select().map(|select| SelectView {
            position: select.list.position(select.list.value()),
            switching: select.switch != Switch::No,
        })
    }

    /// The user moved Select Synthesizer's list to `position`. In a switch it goes
    /// back to the one chosen, as the view says.
    pub(crate) fn select_edited(&mut self, position: i32) {
        if let Some(window) = &mut self.window
            && let Some(select) = &mut window.select
            && select.switch == Switch::No
        {
            select.list.edit(position, |value| value);
        }
    }

    /// Select Synthesizer's OK: what to send, though the one that runs is chosen,
    /// since that may be a fallback. Nothing is sent in a switch.
    pub(crate) fn select_ok(&mut self) -> Option<FromDialog> {
        let select = self.window.as_mut()?.select.as_mut()?;
        if select.switch != Switch::No {
            return None;
        }
        // A list's value is always text.
        let Some(value @ ConfigValue::Text(chosen)) = select.list.value() else {
            return None;
        };
        let (synthesizer, value) = (SynthId::new(chosen), value.clone());
        let number = next(&mut self.sent);
        select.list.change = Some(value);
        select.switch = Switch::Asked(number);
        Some(FromDialog::ChooseSynthesizer {
            number,
            synthesizer,
        })
    }

    /// Select Synthesizer's Cancel, Escape or close button: whether it was open.
    /// Core is told nothing, so that the settings dialog's tries stay, and a switch
    /// goes on.
    pub(crate) fn select_cancel(&mut self) -> bool {
        let window = self.window.as_mut();
        window.is_some_and(|window| window.select.take().is_some())
    }
}
