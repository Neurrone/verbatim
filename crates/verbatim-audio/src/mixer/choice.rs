//! Another output device chosen while the mixer runs, and its one answer.
//!
//! The token is answered on the delivery thread, by what the audio thread sends it
//! once it has tried the device. A choice that never comes so far, since its lane is
//! full or the mixer has stopped, is dropped, which answers it too.

/// What became of a chosen output device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceOpened {
    /// It is the one in use, whether it was there or the default one was opened in
    /// its place.
    Opened,
    /// It is not in use: it could not be opened, or was never tried.
    NotOpened,
}

/// Tells what became of a chosen output device, once: [`DeviceOpened::Opened`] by the
/// mixer, or [`DeviceOpened::NotOpened`] as it is dropped.
pub struct DeviceAnswer(Option<Box<dyn FnOnce(DeviceOpened) + Send>>);

impl DeviceAnswer {
    /// One that calls `tell`: on the mixer's delivery thread, or, where the choice was
    /// refused at once, on the thread that made it.
    #[must_use]
    pub fn new(tell: impl FnOnce(DeviceOpened) + Send + 'static) -> Self {
        Self(Some(Box::new(tell)))
    }

    /// The device is in use.
    fn opened(mut self) {
        self.tell(DeviceOpened::Opened);
    }

    fn tell(&mut self, opened: DeviceOpened) {
        if let Some(tell) = self.0.take() {
            tell(opened);
        }
    }
}

impl Drop for DeviceAnswer {
    fn drop(&mut self) {
        self.tell(DeviceOpened::NotOpened);
    }
}

/// A choice's token as the audio thread sends it to the delivery thread, which alone
/// answers it: its answer may write a line of the recording, which the audio thread
/// may not.
pub(crate) enum Tried {
    Opened(DeviceAnswer),
    NotOpened(DeviceAnswer),
}

impl Tried {
    pub(crate) fn answer(self) {
        match self {
            Self::Opened(answer) => answer.opened(),
            Self::NotOpened(answer) => drop(answer),
        }
    }
}
