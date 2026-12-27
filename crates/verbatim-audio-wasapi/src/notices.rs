//! Where Windows' notices of the output devices are counted: for the device in use, and
//! while another chosen one is opened for that too.

use std::sync::Arc;

use arc_swap::ArcSwap;
use verbatim_audio::{OutputNotices, Waker};
use verbatim_recording::recorder::{Carrier, Observed, Recorder, SpeechLines as _, carrier};

/// Those whose notices are counted, as Windows' thread finds them.
struct Followed {
    /// The device in use.
    in_use: Arc<OutputNotices>,
    /// The one chosen in its place, from before it is looked for until it has opened
    /// or not.
    opening: Option<Arc<OutputNotices>>,
}

/// Where the notices that may ask for another stream are counted: raised on Windows'
/// thread, read on the audio thread.
pub(crate) struct Notices {
    /// Replaced by the audio thread alone.
    followed: ArcSwap<Followed>,
    waker: Waker,
    /// What writes each notice to the process's recording.
    lines: Carrier<carrier::Speech>,
}

impl Notices {
    /// Those of `in_use`, each of which wakes the audio thread by `waker` and is
    /// written to `recorder`.
    pub(crate) fn new(
        in_use: &Arc<OutputNotices>,
        waker: Waker,
        recorder: &'static Recorder,
    ) -> Self {
        Self {
            followed: ArcSwap::from_pointee(Followed {
                in_use: Arc::clone(in_use),
                opening: None,
            }),
            waker,
            lines: Carrier::of(recorder),
        }
    }

    /// Counts a new default device, then wakes the audio thread, whose next pass
    /// finds it.
    pub(crate) fn default_changed(&self) {
        let followed = self.followed.load_full();
        followed.in_use.default_changed();
        if let Some(opening) = &followed.opening {
            opening.default_changed();
        }
        self.told("default changed");
    }

    /// The device `id` can be played on now: counts it if it is the chosen one, then
    /// wakes the audio thread. It is told of a device that is plugged in, switched on
    /// or enabled.
    pub(crate) fn available(&self, id: &str) {
        if self.count(|of| of.available(id)) {
            self.told("chosen returned");
        }
    }

    /// The device `id` cannot be played on now: counts it if it is the chosen one,
    /// then wakes the audio thread, which finds its stream failed.
    pub(crate) fn unavailable(&self, id: &str) {
        if self.count(|of| of.unavailable(id)) {
            self.told("chosen lost");
        }
    }

    /// Has each of those followed count a notice. Returns whether it is of one's chosen
    /// device.
    fn count(&self, notice: impl Fn(&OutputNotices) -> bool) -> bool {
        let followed = self.followed.load_full();
        let in_use = notice(&followed.in_use);
        let opening = followed.opening.as_deref().is_some_and(notice);
        in_use || opening
    }

    /// Has the notices from here on counted by `in_use`, and by `opening` beside it.
    pub(crate) fn follow(&self, in_use: &Arc<OutputNotices>, opening: Option<&Arc<OutputNotices>>) {
        self.followed.store(Arc::new(Followed {
            in_use: Arc::clone(in_use),
            opening: opening.cloned(),
        }));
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

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use verbatim_audio::LastTry;
    use verbatim_model::OutputDevice;
    use verbatim_recording::ids::LogId;
    use verbatim_recording::memory::Memory;

    use super::*;

    /// While another device is opened each notice is counted for it and for the one in
    /// use, and wakes the audio thread once with one line. Once that is over it is
    /// counted for the one that stayed alone.
    #[test]
    fn a_notice_is_told_to_both_devices_while_another_is_opened() {
        const OLD: &str = "{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}";
        const NEW: &str = "{0.0.0.00000000}.{11111111-1111-1111-1111-111111111111}";
        let memory = Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .expect("a recorder's memory");
        let lines = || {
            let written = memory.written().expect("lines");
            written.iter().filter(|(kind, _)| *kind == "device").count()
        };
        let wakes = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&wakes);
        let waker: Waker = Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        let old = Arc::new(OutputNotices::new(OutputDevice::Chosen(OLD.to_owned())));
        let notices = Notices::new(&old, waker, memory.recorder);
        let new = Arc::new(OutputNotices::new(OutputDevice::Chosen(NEW.to_owned())));
        // Neither is there, so the default one stands for each, and each of its own
        // notices asks for another.
        let last = |of: &OutputNotices| of.choose(|_| None::<()>).0;
        let mut told = 0;
        for (opening, notice, asks) in [
            (true, "default", [true, true]),
            (true, OLD, [true, false]),
            (true, NEW, [false, true]),
            (false, "default", [true, false]),
            (false, OLD, [true, false]),
            (false, NEW, [false, false]),
        ] {
            let both = [&old, &new];
            notices.follow(&old, opening.then_some(&new));
            let before = both.map(|of| last(of));
            if notice == "default" {
                notices.default_changed();
            } else {
                notices.available(notice);
            }
            let after = [0, 1].map(|at| both[at].asks_for_another(before[at], LastTry::Opened));
            assert_eq!(after, asks, "{opening} {notice}");
            told += usize::from(asks.contains(&true));
            assert_eq!(lines(), told, "{opening} {notice}");
            assert_eq!(wakes.load(Ordering::SeqCst), told, "{opening} {notice}");
        }
    }
}
