//! The control of the audio output device, whose list the system gives as its page is
//! first shown, and which is kept until the window closes.

use verbatim_audio::ListedOutput;
use verbatim_config::ConfigValue;
use verbatim_config::dialog::{Choice, Words};
use verbatim_config::pages::Kind;
use verbatim_model::OutputDevice;

use super::{Dialog, Held, Said, Waiting};

/// What the page of the audio devices shows of them.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DevicesShown {
    /// These, by name, in the control.
    Listed(Vec<Words>),
    /// None: the control is unavailable, and the page's paragraph also says this.
    NotListed(Words),
}

impl Held {
    /// Has the control offer the system's default device, called `default`, and those
    /// `listed`. One Core has that is not there now becomes the default one, with a
    /// change that waits as if the user had made it
    /// (`nvda/source/gui/settingsDialogs.py`, `AudioPanel.makeSettings` and `onSave`).
    fn list(&mut self, default: Words, listed: &[ListedOutput]) {
        let of_default = String::from(OutputDevice::Default);
        self.options = vec![Choice {
            value: of_default.clone(),
            label: default,
        }];
        self.options.extend(listed.iter().map(|output| Choice {
            label: Words::Text(output.name.as_ref().unwrap_or(&output.id).clone()),
            value: output.id.clone(),
        }));
        if let Some(ConfigValue::Text(chosen)) = &self.core
            && !self.options.iter().any(|one| one.value == *chosen)
        {
            let default = ConfigValue::Text(of_default);
            self.change = Some(Waiting::Edited(default, Said::Nothing));
        }
    }
}

impl Dialog {
    /// The page of the audio devices is shown for the first time, with those the system
    /// `listed`; none where it gave an error. The answer is what the page shows, and
    /// none where no window has such a control.
    pub(crate) fn devices_listed(
        &mut self,
        listed: Option<&[ListedOutput]>,
    ) -> Option<DevicesShown> {
        let window = self.window.as_mut()?;
        window.controls.iter_mut().find_map(|held| {
            let Kind::AudioDevices {
                default,
                not_listed,
            } = held.control.kind.clone()
            else {
                return None;
            };
            let Some(listed) = listed else {
                return Some(DevicesShown::NotListed(not_listed));
            };
            held.list(default, listed);
            let names = held.options.iter().map(|one| one.label.clone());
            Some(DevicesShown::Listed(names.collect()))
        })
    }
}
