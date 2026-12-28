//! Where the output device chosen is held, and Windows' notices of it are counted, for
//! the mixer's device and the sounds' alike.

use std::sync::{Arc, Once};

use arc_swap::ArcSwap;
use verbatim_audio::{OutputNotices, Waker};
use verbatim_recording::recorder::{Carrier, Observed, Recorder, SpeechLines as _, carrier};

/// Where the notices that may ask for another stream are counted: raised on Windows'
/// thread, read on the audio thread.
pub(crate) struct Notices {
    /// Replaced by the audio thread alone.
    output: ArcSwap<OutputNotices>,
    waker: Waker,
    /// Whether Windows was asked for the notices, which one of the devices does.
    pub(crate) registered: Once,
    /// What writes each notice to the process's recording.
    lines: Carrier<carrier::Speech>,
}

impl Notices {
    /// Those of `output`, each of which wakes the audio thread by `waker` and is
    /// written to `recorder`.
    pub(crate) fn new(
        output: &Arc<OutputNotices>,
        waker: Waker,
        recorder: &'static Recorder,
    ) -> Self {
        Self {
            output: ArcSwap::new(Arc::clone(output)),
            waker,
            registered: Once::new(),
            lines: Carrier::of(recorder),
        }
    }

    /// Counts a new default device, then wakes the audio thread, whose next pass
    /// finds it.
    pub(crate) fn default_changed(&self) {
        self.output.load_full().default_changed();
        self.told("default changed");
    }

    /// The device `id` can be played on now: counts it if it is the chosen one, then
    /// wakes the audio thread. It is told of a device that is plugged in, switched on
    /// or enabled.
    pub(crate) fn available(&self, id: &str) {
        if self.output.load_full().available(id) {
            self.told("chosen returned");
        }
    }

    /// The device `id` cannot be played on now: counts it if it is the chosen one,
    /// then wakes the audio thread, which finds its stream failed.
    pub(crate) fn unavailable(&self, id: &str) {
        if self.output.load_full().unavailable(id) {
            self.told("chosen lost");
        }
    }

    /// Has the notices from here on counted by `output`.
    pub(crate) fn follow(&self, output: &Arc<OutputNotices>) {
        self.output.store(Arc::clone(output));
    }

    /// The output device chosen now, and its notices.
    pub(crate) fn followed(&self) -> Arc<OutputNotices> {
        self.output.load_full()
    }

    /// Whether `output` is the one followed now.
    pub(crate) fn follows(&self, output: &Arc<OutputNotices>) -> bool {
        Arc::ptr_eq(&self.output.load(), output)
    }

    /// Records the notice `what`, on Windows' thread, which may take the
    /// recorder's lock: it says how long after a stream failed the notice came.
    /// Then wakes the audio thread.
    fn told(&self, what: &'static str) {
        self.lines
            .observe(|| verbatim_recording::line::Recorded::of(what, &()).map(Observed::Device));
        (self.waker)();
    }
}
