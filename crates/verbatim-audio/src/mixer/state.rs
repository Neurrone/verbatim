//! The audio device's state, which the audio thread owns and changes on its
//! recovery path (`recover.rs`), and what it tells the delivery thread of the
//! device: each change of state, an open that failed and is tried again, and
//! a call that stalled.

use std::fmt;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use verbatim_log::{self as log, Category};

use verbatim_model::Tenths;

use crate::{DeviceFormat, OpenOn};

/// What the audio device is to the mixer now.
#[derive(Debug)]
pub(crate) enum State {
    /// No stream is open, and one may open soon: before the first open, and
    /// after a loss, until an open succeeds, the system has no device, or the
    /// retry of a failed open fails too. Speech and sounds wait.
    Opening {
        /// The format of the frames the sources hold, after a loss.
        held: Option<DeviceFormat>,
    },
    /// A stream is open.
    Playing(Stream),
    /// Nothing can play: all that the sources held has ended, and what comes
    /// ends in the pass that takes it. A notice or a retry can still open a
    /// stream.
    Absent(Why),
}

/// The open stream.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stream {
    pub(crate) format: DeviceFormat,
    /// The mix position it opened at, and when: one that fails with nothing
    /// played past it, sooner than [`OPEN_RETRY`](crate::OPEN_RETRY) after it
    /// opened, counts as an open that failed, so that a device which opens and
    /// then fails is not opened again at once for ever. One that had long been
    /// open with nothing said is lost as any other.
    pub(crate) from: u64,
    pub(crate) opened: Instant,
    /// What the open that gave it was tried on.
    pub(crate) on: OpenOn,
}

/// Why nothing can play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// The system has no output device.
    NoDevice(String),
    /// The device opened in a format larger than the mixer reserves for.
    TooLarge(DeviceFormat),
    /// The open failed, and its retry too.
    Failed(String),
}

impl State {
    /// The open stream's format.
    pub(crate) fn playing(&self) -> Option<DeviceFormat> {
        match self {
            Self::Playing(stream) => Some(stream.format),
            Self::Opening { .. } | Self::Absent(_) => None,
        }
    }

    /// The format of the frames the sources hold: the open stream's, or, while
    /// another is opened, the lost one's.
    pub(crate) fn held(&self) -> Option<DeviceFormat> {
        match self {
            Self::Playing(stream) => Some(stream.format),
            Self::Opening { held } => *held,
            Self::Absent(_) => None,
        }
    }
}

/// A change of the device's state, as it is logged and recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// The stream was lost, for this reason, and another is opened.
    Opening(String),
    /// A stream opened.
    Playing(DeviceFormat),
    /// Nothing can play.
    Absent(Why),
}

impl Change {
    /// Its name and content in the recording's `device` line.
    pub(crate) fn recorded(&self) -> (&'static str, Value) {
        match self {
            Self::Opening(why) => ("opening", json!({ "why": why })),
            Self::Playing(format) => ("playing", format_json(*format)),
            Self::Absent(Why::NoDevice(error)) => {
                ("absent", json!({"why": "no device", "error": error}))
            }
            Self::Absent(Why::TooLarge(format)) => (
                "absent",
                json!({"why": "format too large", "format": format_json(*format)}),
            ),
            Self::Absent(Why::Failed(error)) => {
                ("absent", json!({"why": "failed", "error": error}))
            }
        }
    }
}

fn format_json(format: DeviceFormat) -> Value {
    json!({
        "rate": format.sample_rate,
        "channels": format.channels,
        "buffer": format.buffer_frames,
    })
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDevice(error) => write!(f, "there is no output device ({error})"),
            Self::TooLarge(format) => write!(
                f,
                "its format is larger than the mixer reserves for: {} Hz, {} channels, a buffer of {} frames",
                format.sample_rate, format.channels, format.buffer_frames
            ),
            Self::Failed(error) => write!(f, "it could not be opened ({error})"),
        }
    }
}

/// What the audio thread tells the delivery thread of the device, to log.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DeviceReport {
    /// Its state changed.
    Changed(Change),
    /// An open failed, for this reason, and is tried again while what is held
    /// waits.
    OpenFailed(String),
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
    /// Logs it, on the delivery thread.
    pub(crate) fn log(&self) {
        match self {
            Self::Changed(Change::Opening(why)) => log::warning!(
                Category::Audio,
                why,
                "the audio device was lost and is opened again; speech and sounds wait"
            ),
            Self::Changed(Change::Playing(format)) => log::info!(
                Category::Audio,
                sample_rate = format.sample_rate,
                channels = format.channels,
                buffer_frames = format.buffer_frames,
                "the audio device opened"
            ),
            Self::Changed(Change::Absent(why)) => log::warning!(
                Category::Audio,
                %why,
                "no audio device can play; speech and sounds fail until one opens"
            ),
            Self::OpenFailed(why) => log::warning!(
                Category::Audio,
                why,
                "opening the audio device failed; speech and sounds wait for another try"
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
