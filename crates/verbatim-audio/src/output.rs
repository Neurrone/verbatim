//! Which output device is opened, and when another is asked for: the rules of an
//! [`AudioDevice`](crate::AudioDevice), with nothing of how it asks the system, so
//! that a test's device goes by them too.
//!
//! They are NVDA's (`nvda/nvdaHelper/local/wasapi.cpp`, `open`, 253 to 283, and
//! `feed`, 375 to 390). The chosen device is played on wherever it is there, and
//! the default one in its place while it is not. On the chosen one no notice asks
//! for another; what is played on the default one moves when that changes, and
//! moves to the chosen one when it returns. NVDA counts every device's change of
//! state and then asks Windows for the chosen one. Here only the chosen one's
//! return and loss are counted, by the ID Windows' notice names, so the audio
//! thread asks nothing until it opens another; its loss is a failure of its stream
//! (Claude, 2026-12-27).

use std::sync::atomic::{AtomicU64, Ordering};

use verbatim_model::OutputDevice;

/// The output device chosen, and how often the system has told of a change that
/// may move what plays: raised on the system's thread, read on the audio thread.
#[derive(Debug, Default)]
pub struct OutputNotices {
    output: OutputDevice,
    /// How often another default device was named.
    defaults: AtomicU64,
    /// How often the chosen device became one that can be played on.
    returns: AtomicU64,
    /// How often the chosen device became one that cannot be played on.
    losses: AtomicU64,
}

/// Which device a stream was opened on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpenedOn {
    /// The default one, as the settings say.
    #[default]
    Default,
    /// The chosen one.
    Chosen,
    /// The default one, since the chosen one was not there.
    InPlaceOfChosen,
}

impl OpenedOn {
    /// Its name in the log and in a recording.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "the default device",
            Self::Chosen => "the chosen device",
            Self::InPlaceOfChosen => "the default device in place of the chosen one",
        }
    }
}

/// What the last open was on, and the notices there had been as it began. Before
/// the first it is as if one had been on the default device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LastOpen {
    on: OpenedOn,
    defaults: u64,
    returns: u64,
    losses: u64,
}

impl LastOpen {
    /// The device it was on.
    #[must_use]
    pub const fn on(self) -> OpenedOn {
        self.on
    }
}

impl OutputNotices {
    /// None yet, for `output`.
    #[must_use]
    pub fn new(output: OutputDevice) -> Self {
        Self {
            output,
            ..Self::default()
        }
    }

    /// The system named another default device.
    pub fn default_changed(&self) {
        self.defaults.fetch_add(1, Ordering::AcqRel);
    }

    /// The system told that the device `id` can be played on now. Returns whether
    /// it is the chosen one, whose return is then counted. Windows finds a device by
    /// its ID in any letter case, so one is known by it in any.
    pub fn available(&self, id: &str) -> bool {
        self.count_chosen(id, &self.returns)
    }

    /// The system told that the device `id` cannot be played on now. Returns whether
    /// it is the chosen one, whose loss is then counted.
    pub fn unavailable(&self, id: &str) -> bool {
        self.count_chosen(id, &self.losses)
    }

    /// Whether `id` is the chosen device's, which is then counted in `notices`.
    fn count_chosen(&self, id: &str, notices: &AtomicU64) -> bool {
        let OutputDevice::Chosen(chosen) = &self.output else {
            return false;
        };
        let is_chosen = chosen.eq_ignore_ascii_case(id);
        if is_chosen {
            notices.fetch_add(1, Ordering::AcqRel);
        }
        is_chosen
    }

    /// Whether the chosen device, which `last` was on, has since been told lost. Its
    /// stream has then failed, though it may not say so yet.
    #[must_use]
    pub fn lost(&self, last: LastOpen) -> bool {
        last.on == OpenedOn::Chosen && self.losses.load(Ordering::Acquire) != last.losses
    }

    /// Which device to open now, and what `there` found of the chosen one, asked
    /// for it by its ID: nothing where the default one is to be opened. The notices
    /// are counted before it is asked, so one that comes meanwhile asks for another.
    pub fn choose<Found>(
        &self,
        there: impl FnOnce(&str) -> Option<Found>,
    ) -> (LastOpen, Option<Found>) {
        let defaults = self.defaults.load(Ordering::Acquire);
        let returns = self.returns.load(Ordering::Acquire);
        let losses = self.losses.load(Ordering::Acquire);
        let (on, found) = match &self.output {
            OutputDevice::Default => (OpenedOn::Default, None),
            OutputDevice::Chosen(id) => match there(id) {
                Some(found) => (OpenedOn::Chosen, Some(found)),
                None => (OpenedOn::InPlaceOfChosen, None),
            },
        };
        let last = LastOpen {
            on,
            defaults,
            returns,
            losses,
        };
        (last, found)
    }

    /// Whether a notice since `last` asks for another stream.
    #[must_use]
    pub fn asks_for_another(&self, last: LastOpen) -> bool {
        match last.on {
            OpenedOn::Chosen => false,
            // The default device as the settings say has no other to return.
            OpenedOn::Default | OpenedOn::InPlaceOfChosen => {
                self.defaults.load(Ordering::Acquire) != last.defaults
                    || self.returns.load(Ordering::Acquire) != last.returns
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "{0.0.0.00000000}.{ab}";

    fn chosen() -> OutputNotices {
        OutputNotices::new(OutputDevice::Chosen(ID.to_owned()))
    }

    /// The chosen device is asked for by its ID and opened where it is there, else
    /// the default one, which is all that is ever opened where none is chosen.
    #[test]
    fn the_chosen_device_is_opened_where_it_is_there() {
        let (last, found) = chosen().choose(|id| Some(id.to_owned()));
        assert_eq!((last.on(), found.as_deref()), (OpenedOn::Chosen, Some(ID)));
        let (last, found) = chosen().choose(|_| None::<()>);
        assert_eq!((last.on(), found), (OpenedOn::InPlaceOfChosen, None));
        let (last, found) =
            OutputNotices::default().choose(|_| -> Option<()> { panic!("none is chosen") });
        assert_eq!((last.on(), found), (OpenedOn::Default, None));
    }

    /// Which notices ask for another, on each device: the default's change unless
    /// the chosen one plays, and the chosen one's return only in its place.
    #[test]
    fn a_notice_asks_for_another_only_where_it_moves_what_plays() {
        let on = |notices: &OutputNotices, there: bool| notices.choose(|_| there.then_some(())).0;
        for (notices, there, on_default, on_return) in [
            (OutputNotices::default(), false, true, false),
            (chosen(), true, false, false),
            (chosen(), false, true, true),
        ] {
            let last = on(&notices, there);
            assert!(!notices.asks_for_another(last), "{last:?}");
            notices.default_changed();
            assert_eq!(notices.asks_for_another(last), on_default, "{last:?}");
            let last = on(&notices, there);
            assert!(!notices.asks_for_another(last), "answered: {last:?}");
            notices.available(ID);
            assert_eq!(notices.asks_for_another(last), on_return, "{last:?}");
        }
    }

    /// Another device that arrives is not the chosen one's return; the chosen one is
    /// known in any letter case.
    #[test]
    fn only_the_chosen_devices_return_is_counted() {
        let notices = chosen();
        let (last, _) = notices.choose(|_| None::<()>);
        assert!(!notices.available("{0.0.0.00000000}.{cd}"));
        assert!(!notices.asks_for_another(last));
        assert!(notices.available(&ID.to_uppercase()));
        assert!(notices.asks_for_another(last));
        assert!(!OutputNotices::default().available("default"));
    }

    /// The chosen device's loss is one of the stream opened on it alone, until the
    /// next open, and asks for no other by itself.
    #[test]
    fn the_chosen_devices_loss_is_its_streams() {
        for (notices, there, lost) in [
            (chosen(), true, true),
            (chosen(), false, false),
            (OutputNotices::default(), false, false),
        ] {
            let on = || notices.choose(|_| there.then_some(())).0;
            let last = on();
            assert!(!notices.unavailable("{0.0.0.00000000}.{cd}"));
            assert!(!notices.lost(last), "{last:?}");
            notices.unavailable(&ID.to_uppercase());
            assert_eq!(notices.lost(last), lost, "{last:?}");
            assert!(!notices.asks_for_another(last), "{last:?}");
            assert!(!notices.lost(on()), "answered: {last:?}");
        }
    }

    /// A notice that comes as the chosen device is looked for asks for another.
    #[test]
    fn a_return_while_it_is_looked_for_is_not_missed() {
        let notices = chosen();
        let (last, _) = notices.choose(|id| {
            notices.available(id);
            None::<()>
        });
        assert!(notices.asks_for_another(last));
    }
}
