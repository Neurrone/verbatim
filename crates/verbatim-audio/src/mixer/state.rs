//! The audio stream, one value the audio thread owns, and what that thread
//! tells the delivery thread of the device: each stream opened, closed or not
//! opened, and a call that stalled.

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use verbatim_log::{self as log, Category};
use verbatim_model::Tenths;

use crate::OpenedOn;

/// The stream the mixer plays through. An open one holds the frames of its
/// buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stream {
    /// None: at the start, and after an open, or a stream that neither played nor was
    /// kept awake, failed. One is opened when something wants to play.
    Closed,
    /// Opened for what is held now, or to be kept awake, and has played nothing: if
    /// it fails, that was the one try.
    Fresh(NonZeroU32),
    /// Has played a frame, or has ended a pass with nothing wanting to play.
    Used(NonZeroU32),
    /// The last one failed while it played: another is opened, once, when the
    /// device asks for another or at `due`, whichever is first.
    Reopening {
        /// [`REOPEN_WAIT`](super::recover::REOPEN_WAIT) after it failed.
        due: Instant,
    },
    /// None could be opened to be kept awake. The awake time still runs, and
    /// another is opened when the device asks for one, or something wants to play.
    Missing {
        /// The awake time's end.
        until: Instant,
    },
}

impl Stream {
    /// The open stream's buffer, in frames.
    pub(crate) fn buffer(self) -> Option<NonZeroU32> {
        match self {
            Self::Fresh(buffer) | Self::Used(buffer) => Some(buffer),
            Self::Closed | Self::Reopening { .. } | Self::Missing { .. } => None,
        }
    }

    /// The stream once it has played, or has had nothing to play.
    pub(crate) fn used(self) -> Self {
        match self {
            Self::Fresh(buffer) => Self::Used(buffer),
            Self::Closed | Self::Used(_) | Self::Reopening { .. } | Self::Missing { .. } => self,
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
    /// None opened, for this reason: what wanted to play is lost.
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
                "the audio device failed before it had played; anything that was to play is lost"
            ),
            Self::Changed(Change::NotOpened(why)) => log::warning!(
                Category::Audio,
                why,
                "no audio device could be opened; anything that was to play is lost"
            ),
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
