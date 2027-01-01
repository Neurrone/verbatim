//! Core's side of another audio device, which the settings dialog's Audio page
//! chooses (`books/dev/src/explanation/design/audio-device.md`, "Its settings").
//!
//! A keep that names another device than the settings file's has the rest of it kept
//! and saved at once, and the audio thread asked for the device ([`DeviceAsked`]).
//! Only one that opened is written, and the keep is answered by the saver's word on
//! the save that follows the audio thread's answer. The device in effect is always
//! the file's, so one that does not open leaves nothing to undo.
//!
//! The audio thread answers each request at most once, and a choice it cannot take or
//! never tries is answered by its token's drop. Only a driver that never returns from
//! the open leaves one out, until Verbatim starts again. A quit, or Core's end, loses
//! the choice with Core's records.

use verbatim_model::{OutputDevice, TraceId};
use verbatim_protocol::peer::RequestNumber;
use verbatim_settings::ConfigValue;
use verbatim_settings::dialog::{Change, ChangeNumber, Problem, SettingAt, WaitingKeep};

use crate::machinery::reducer::{Decision, Effect, Shared, ShellAct, ToAudio};

/// The audio device that the audio thread was asked to open, until it answers.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct DeviceAsked {
    /// The request that its answer names.
    request: RequestNumber,
    /// The keep that named it, which waits for it.
    number: ChangeNumber,
    device: OutputDevice,
}

/// What becomes of a keep's audio device, which alone is judged by itself.
#[derive(Debug)]
pub(super) enum Named {
    /// It is the one in effect.
    InEffect,
    /// It is another, which the audio thread is to be asked for.
    Another(OutputDevice),
    /// One asked for before is not answered yet, so none can be named now, the one in
    /// effect no more than another: that one would replace it unasked.
    OneIsOut,
}

impl crate::Core {
    /// What becomes of the audio device that `change` names, in a keep.
    ///
    /// # Errors
    ///
    /// The value is no name of a device, for which the whole keep is refused.
    pub(super) fn device_named(&self, change: &Change) -> Result<Named, Problem> {
        let ConfigValue::Text(named) = &change.value else {
            return Err(Problem::NotAllowed(change.setting.clone()));
        };
        let device = OutputDevice::from(named.clone());
        Ok(if self.settings.device_asked.is_some() {
            Named::OneIsOut
        } else if device == self.settings.file().per_profile.audio.output_device {
            Named::InEffect
        } else {
            Named::Another(device)
        })
    }
}

impl Shared {
    /// Saves the keep `number`, all of which but its device is in the file, and has it
    /// answered, by way of the audio thread where that is asked for the device. A keep
    /// that names none is as one that names the device in effect.
    pub(super) fn save_with_device(&mut self, trace: TraceId, number: ChangeNumber, device: Named) {
        match device {
            Named::InEffect => self.save(Some(WaitingKeep::Whole(number))),
            Named::OneIsOut => {
                let problem = Problem::NotRunning(SettingAt::output_device());
                self.save_but_device(trace, number, problem);
            }
            Named::Another(device) => {
                // The save after the audio thread's answer is the one it waits for.
                self.save(None);
                let request = self.core.mint();
                self.core.settings.device_asked = Some(DeviceAsked {
                    request,
                    number,
                    device: device.clone(),
                });
                self.effects
                    .push(Effect::Act(ShellAct::Audio(ToAudio::OpenDevice {
                        request,
                        device,
                    })));
            }
        }
    }

    /// Saves the keep `number`, whose device alone was refused, for `problem`.
    fn save_but_device(&mut self, trace: TraceId, number: ChangeNumber, problem: Problem) {
        self.log_of(
            trace,
            Decision::ChangeRefused(number, vec![problem.clone()]),
        );
        let device = Box::new(problem);
        self.save(Some(WaitingKeep::ButDevice { number, device }));
    }

    /// Takes the audio thread's answer to `request`, in its job's turn: the device asked
    /// for is written only where it `opened`. The file is saved either way, so that the
    /// keep is told whether it is.
    pub(super) fn device_answered(&mut self, trace: TraceId, request: RequestNumber, opened: bool) {
        let settings = &mut self.core.settings;
        let answered = settings.device_asked.take_if(|out| out.request == request);
        let Some(DeviceAsked { number, device, .. }) = answered else {
            // Each request is answered once, so this is a second answer.
            return self.log_of(trace, Decision::Late(request));
        };
        if opened {
            let mut file = settings.file().clone();
            file.per_profile.audio.output_device = device;
            self.replace_file(file);
            self.save(Some(WaitingKeep::Whole(number)));
        } else {
            let (setting, value) = (SettingAt::output_device(), String::from(device));
            let value = ConfigValue::Text(value);
            let problem = Problem::CouldNotUse(Change { setting, value });
            self.save_but_device(trace, number, problem);
        }
    }
}
