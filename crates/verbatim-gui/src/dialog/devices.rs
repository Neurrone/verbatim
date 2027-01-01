//! The control of the audio output device, whose list the system gives as its page is
//! first shown, and which is kept until the window closes.

use verbatim_audio::{ListedOutput, ListedOutputs};
use verbatim_model::OutputDevice;
use verbatim_settings::ConfigValue;
use verbatim_settings::dialog::{Choice, Words};
use verbatim_settings::pages::Kind;

use super::{Dialog, Held, Waiting, Window};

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
    /// `listed`. One Core has that is not there now becomes the default one, and
    /// OK or Apply asks for that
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
        if self.core.is_some() && !self.has_listed() {
            self.change = Some(Waiting::Fallback(ConfigValue::Text(of_default)));
        }
    }

    /// Whether the device Core has is among those listed.
    pub(super) fn has_listed(&self) -> bool {
        let mut options = self.options.iter();
        matches!(&self.core, Some(ConfigValue::Text(chosen))
            if options.any(|one| one.value == *chosen))
    }
}

impl Window {
    /// Whether the audio device that its control is at can play without effects.
    pub(super) fn device_skips_effects(&self) -> bool {
        let mut controls = self.controls.iter();
        let devices = controls.find(|held| matches!(held.control.kind, Kind::AudioDevices { .. }));
        matches!(devices.and_then(|held| held.value()), Some(ConfigValue::Text(device))
            if self.skip_effects.contains(device))
    }
}

impl Dialog {
    /// The page of the audio devices is shown for the first time, with those the system
    /// `listed`; none where it gave an error. The answer is what the page shows, and
    /// none where no window has such a control.
    pub(crate) fn devices_listed(
        &mut self,
        listed: Option<&ListedOutputs>,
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
            held.list(default, &listed.devices);
            let can = listed.devices.iter().filter(|output| output.skips_effects);
            let default = listed
                .default_skips_effects
                .then(|| OutputDevice::Default.into());
            window.skip_effects = can.map(|output| output.id.clone()).chain(default).collect();
            let names = held.options.iter().map(|one| one.label.clone());
            Some(DevicesShown::Listed(names.collect()))
        })
    }
}
