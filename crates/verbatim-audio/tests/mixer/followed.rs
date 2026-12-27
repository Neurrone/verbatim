//! Which devices are told of a notice of the system's.

use std::sync::{Arc, Mutex};

use verbatim_audio::OutputNotices;
use verbatim_model::OutputDevice;

/// The devices told of a notice: the one in use, and while another is opened that one.
#[derive(Clone)]
pub(super) struct Followed(pub(super) Arc<Mutex<Vec<Arc<OutputNotices>>>>);

impl Default for Followed {
    fn default() -> Self {
        Self::of(OutputDevice::Default)
    }
}

impl Followed {
    pub(super) fn of(output: OutputDevice) -> Self {
        Self(Arc::new(Mutex::new(vec![Arc::new(OutputNotices::new(
            output,
        ))])))
    }

    pub(super) fn in_use(&self) -> Arc<OutputNotices> {
        Arc::clone(&self.0.lock().unwrap()[0])
    }

    /// Whether each counts `notice`.
    pub(super) fn each(&self, notice: impl Fn(&OutputNotices) -> bool) -> bool {
        let followed = self.0.lock().unwrap();
        followed.iter().filter(|of| notice(of)).count() > 0
    }

    pub(super) fn default_changed(&self) {
        self.each(|of| {
            of.default_changed();
            true
        });
    }
}
