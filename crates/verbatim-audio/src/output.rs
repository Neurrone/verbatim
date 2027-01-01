//! Which output device is opened, and when another is asked for: the rules of an
//! [`AudioDevice`](crate::AudioDevice), with nothing of how it asks the system, so
//! that a test's device goes by them too.
//!
//! They are NVDA's (`nvda/nvdaHelper/local/wasapi.cpp`, `open`, 253 to 283, and
//! `feed`, 375 to 390). The chosen device is played on wherever it is there, and
//! the default one in its place while it is not. On the chosen one no notice asks
//! for another; what is played on the default one moves when that changes, and
//! moves to the chosen one when it returns. Once the chosen one could not be
//! opened, its loss and its return each ask for another ([`LastTry`]). NVDA counts
//! every device's change of state and then asks Windows for the chosen one. Here
//! only the chosen one's return and loss are counted, by the ID Windows' notice
//! names, so the audio thread asks nothing until it opens another; its loss is a
//! failure of its stream (Claude, 2026-12-27).

use std::sync::atomic::{AtomicU64, Ordering};

use verbatim_model::{OutputChoice, OutputDevice};

/// An output device that can be played on now, as the user chooses among them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedOutput {
    /// The ID that [`OutputDevice::Chosen`] names it by.
    pub id: String,
    /// What the system calls it; none where it has no name.
    pub name: Option<String>,
    /// Whether it can play without the effects that the system or its driver adds.
    pub skips_effects: bool,
}

/// The output devices that can be played on now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListedOutputs {
    /// Each of them, in the system's order.
    pub devices: Vec<ListedOutput>,
    /// [`ListedOutput::skips_effects`] of whichever is the system's default one; false
    /// where there is none.
    pub default_skips_effects: bool,
}

/// The output chosen, and how often the system has told of a change that
/// may move what plays: raised on the system's thread, read on the audio thread.
#[derive(Debug, Default)]
pub struct OutputNotices {
    output: OutputChoice,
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

/// How the last try at a stream went, as the mixer, which alone holds the stream,
/// tells its device when it asks whether a notice asks for another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastTry {
    /// A stream is open, or was until it failed as it played.
    Opened,
    /// It did not open or start, or failed with nothing played on it.
    Failed,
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
    pub fn new(output: OutputChoice) -> Self {
        Self {
            output,
            ..Self::default()
        }
    }

    /// The output chosen.
    #[must_use]
    pub const fn output(&self) -> &OutputChoice {
        &self.output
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
        let OutputDevice::Chosen(chosen) = &self.output.device else {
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
        let (on, found) = match &self.output.device {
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

    /// Whether a notice since `last`, which went as `went` says, asks for another
    /// stream. A new default device never does where the chosen one was there: that
    /// one is looked for first, so the same would be tried again.
    #[must_use]
    pub fn asks_for_another(&self, last: LastOpen, went: LastTry) -> bool {
        let returned = || self.returns.load(Ordering::Acquire) != last.returns;
        match (last.on, went) {
            (OpenedOn::Chosen, LastTry::Opened) => false,
            // Gone, the default one is to be opened; back, it may open now.
            (OpenedOn::Chosen, LastTry::Failed) => self.lost(last) || returned(),
            // The default device as the settings say has no other to return.
            (OpenedOn::Default | OpenedOn::InPlaceOfChosen, _) => {
                self.defaults.load(Ordering::Acquire) != last.defaults || returned()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "{0.0.0.00000000}.{ab}";

    fn chosen() -> OutputNotices {
        OutputNotices::new(OutputChoice {
            device: OutputDevice::Chosen(ID.to_owned()),
            ..OutputChoice::default()
        })
    }

    /// Whether another is asked for while the stream `last` opened is open.
    fn opened_asks(notices: &OutputNotices, last: LastOpen) -> bool {
        notices.asks_for_another(last, LastTry::Opened)
    }

    /// Once the chosen device was there and did not open, its loss asks for another,
    /// which is the default one, and so does its return. A new default does not.
    #[test]
    fn a_chosen_device_that_did_not_open_is_tried_at_its_own_notices() {
        let asks = |tell: fn(&OutputNotices)| {
            let notices = chosen();
            let (last, _) = notices.choose(|_| Some(()));
            assert!(!notices.asks_for_another(last, LastTry::Failed));
            tell(&notices);
            assert!(!opened_asks(&notices, last), "none is asked of an open one");
            notices.asks_for_another(last, LastTry::Failed)
        };
        assert!(asks(|notices| assert!(notices.unavailable(ID))));
        assert!(asks(|notices| assert!(notices.available(ID))));
        assert!(!asks(OutputNotices::default_changed));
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
            assert!(!opened_asks(&notices, last), "{last:?}");
            notices.default_changed();
            assert_eq!(opened_asks(&notices, last), on_default, "{last:?}");
            let last = on(&notices, there);
            assert!(!opened_asks(&notices, last), "answered: {last:?}");
            notices.available(ID);
            assert_eq!(opened_asks(&notices, last), on_return, "{last:?}");
        }
    }

    /// Another device that arrives is not the chosen one's return; the chosen one is
    /// known in any letter case.
    #[test]
    fn only_the_chosen_devices_return_is_counted() {
        let notices = chosen();
        let (last, _) = notices.choose(|_| None::<()>);
        assert!(!notices.available("{0.0.0.00000000}.{cd}"));
        assert!(!opened_asks(&notices, last));
        assert!(notices.available(&ID.to_uppercase()));
        assert!(opened_asks(&notices, last));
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
            assert!(!opened_asks(&notices, last), "{last:?}");
            assert!(!notices.lost(on()), "answered: {last:?}");
        }
    }

    /// A notice that comes as the chosen device is looked for is not missed: a return
    /// and a new default ask for another stream, and a loss has the one opened fail.
    #[test]
    fn a_notice_while_it_is_looked_for_is_not_missed() {
        let during = |notice: fn(&OutputNotices), found: Option<()>| {
            let notices = chosen();
            let (last, _) = notices.choose(|_| {
                notice(&notices);
                found
            });
            (notices, last)
        };
        let returned: fn(&OutputNotices) = |notices| assert!(notices.available(ID));
        for notice in [returned, OutputNotices::default_changed] {
            let (notices, last) = during(notice, None);
            assert!(opened_asks(&notices, last));
        }
        let (notices, last) = during(|notices| assert!(notices.unavailable(ID)), Some(()));
        assert!(notices.lost(last));
    }
}
