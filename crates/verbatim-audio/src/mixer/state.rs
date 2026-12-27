//! The audio stream, one value the audio thread owns, and what that thread
//! tells the delivery thread of the device: each stream opened, closed or not
//! opened, and a call that stalled.

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use verbatim_log::{self as log, Category};
use verbatim_model::Tenths;

use crate::OpenedOn;

/// Which of the at most two tries at a stream an open is. Each thing said, each
/// notice and each loss begins its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Try {
    /// Where it fails, one more follows while the device is to be kept awake
    /// ([`Stream::Retrying`]).
    First,
    /// Where it fails, none follows by itself ([`Stream::Missing`]).
    Second,
}

/// The stream the mixer plays through. An open one holds the frames of its
/// buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stream {
    /// None, and none is to be kept awake: at the start, and after a failure or once
    /// the awake time is over. One is opened when something wants to play.
    Closed,
    /// Opened by this try, for what is held now or to be kept awake, and has played
    /// nothing: if it fails, the try has failed.
    Fresh(NonZeroU32, Try),
    /// Opened by this try, has been given nothing since a pass found nothing wanting
    /// to play, and never played a frame. If it fails with nothing to play, the try
    /// has failed, or a device lost again and again would be opened without end.
    Rested(NonZeroU32, Try),
    /// Has played a frame, or was given some once it had rested.
    Used(NonZeroU32),
    /// The last one failed while it played: another is opened, once, when the
    /// device asks for another or at `due`, whichever is first.
    Reopening {
        /// [`REOPEN_WAIT`](super::recover::REOPEN_WAIT) after it failed.
        due: Instant,
    },
    /// The first try failed, and what it was for is lost. The second, for the device
    /// alone, is made when the device asks for another or at `due`, whichever is
    /// first. What wants to play before has a first try of its own.
    Retrying {
        /// [`REOPEN_WAIT`](super::recover::REOPEN_WAIT) after the first failed,
        /// and before `until`.
        due: Instant,
        /// The awake time's end.
        until: Instant,
    },
    /// None could be opened to be kept awake, and no try is to come by itself. The
    /// awake time still runs, and another is opened when the device asks for one, or
    /// something wants to play.
    Missing {
        /// The awake time's end.
        until: Instant,
    },
}

impl Stream {
    /// The open stream's buffer, in frames.
    pub(crate) fn buffer(self) -> Option<NonZeroU32> {
        match self {
            Self::Fresh(buffer, _) | Self::Rested(buffer, _) | Self::Used(buffer) => Some(buffer),
            Self::Closed
            | Self::Reopening { .. }
            | Self::Retrying { .. }
            | Self::Missing { .. } => None,
        }
    }

    /// The stream once a pass has found nothing wanting to play.
    pub(crate) fn rested(self) -> Self {
        match self {
            Self::Fresh(buffer, this) => Self::Rested(buffer, this),
            Self::Closed
            | Self::Rested(..)
            | Self::Used(_)
            | Self::Reopening { .. }
            | Self::Retrying { .. }
            | Self::Missing { .. } => self,
        }
    }

    /// The stream once it has been given frames. A fresh one stays so until it has
    /// played one of them.
    pub(crate) fn given(self) -> Self {
        match self {
            Self::Rested(buffer, _) => Self::Used(buffer),
            Self::Closed
            | Self::Fresh(..)
            | Self::Used(_)
            | Self::Reopening { .. }
            | Self::Retrying { .. }
            | Self::Missing { .. } => self,
        }
    }

    /// The stream once it has played a frame.
    pub(crate) fn used(self) -> Self {
        match self {
            Self::Fresh(buffer, _) | Self::Rested(buffer, _) => Self::Used(buffer),
            Self::Closed
            | Self::Used(_)
            | Self::Reopening { .. }
            | Self::Retrying { .. }
            | Self::Missing { .. } => self,
        }
    }
}

/// What became of a stream, as it is logged and recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// One opened, its buffer of this many frames, on this device.
    Opened(NonZeroU32, OpenedOn),
    /// It was let go of, for this reason; what is held goes on in the next.
    Closed(String),
    /// It failed before it had played, for this reason: what wanted to play is lost.
    Unplayed(String),
    /// None opened, for this reason: what wanted to play is lost, unless it was one on
    /// another output device just chosen, which leaves the stream before as it was.
    NotOpened(String),
}

impl Change {
    /// Its name and content in the recording's `device` line.
    pub(crate) fn recorded(&self) -> (&'static str, Value) {
        match self {
            Self::Opened(buffer, on) => ("opened", json!({ "buffer": buffer, "on": on.name() })),
            Self::Closed(why) => ("closed", json!({ "why": why })),
            Self::Unplayed(why) => ("closed unplayed", json!({ "why": why })),
            Self::NotOpened(why) => ("open failed", json!({ "why": why })),
        }
    }
}

/// What the audio thread tells the delivery thread of the device, to log.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DeviceReport {
    /// What became of a stream.
    Changed(Change),
    /// A call into the device took longer than
    /// [`STALLED`](super::timed::STALLED).
    Stalled {
        /// The call.
        call: &'static str,
        /// How long it took.
        took: Duration,
    },
    /// This many reports before the next found the ring full, and are lost.
    Lost(u64),
}

impl DeviceReport {
    /// Logs it, on the delivery thread. Speech lost is a warning and no defect:
    /// a defect would play the error sound, whose own open would fail and log
    /// another, without end.
    pub(crate) fn log(&self) {
        match self {
            Self::Changed(Change::Opened(buffer, on)) => log::info!(
                Category::Audio,
                buffer_frames = buffer,
                on = on.name(),
                "the audio device opened"
            ),
            Self::Changed(Change::Closed(why)) => log::info!(
                Category::Audio,
                why,
                "the audio stream was closed; another is opened for what is to play or to keep the device awake"
            ),
            Self::Changed(Change::Unplayed(why)) => log::warning!(
                Category::Audio,
                why,
                "the audio device failed before it had played"
            ),
            Self::Changed(Change::NotOpened(why)) => {
                log::warning!(Category::Audio, why, "the audio device could not be opened");
            }
            Self::Stalled { call, took } => log::warning!(
                Category::Audio,
                call,
                took_ms = %Tenths::of(*took),
                "a call into the audio device stalled the audio thread"
            ),
            Self::Lost(reports) => log::warning!(
                Category::Audio,
                reports,
                "reports of the audio device came faster than they were logged; these were lost"
            ),
        }
    }
}
