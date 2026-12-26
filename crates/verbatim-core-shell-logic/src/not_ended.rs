//! What the recording holds of a child of Core's that Windows would not end.

use serde::{Deserialize, Serialize};
use verbatim_model::Pid;
use verbatim_protocol::peer::PeerGeneration;
use verbatim_speech::reducer::HostNumber;
use verbatim_windows_calls::api::HandOff;
use verbatim_windows_calls::api::route::Route;

/// A child of Core's that Windows would not end, written by the thread it refused.
/// Core decides nothing by it, so the replay passes over it: it is there for whoever
/// debugs by the recording, which otherwise says only that Core asked for the end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotEnded {
    /// Which child.
    pub child: Child,
    /// Its process.
    pub pid: Pid,
    /// Windows' error code, when it gave one.
    pub os_error: Option<i32>,
}

/// Which child it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Child {
    /// The reader of this generation.
    Reader(PeerGeneration),
    /// The synthesizer's host of this number.
    Host(HostNumber),
}

impl HandOff for NotEnded {
    fn route(&self) -> Route {
        Route::ChildNotEnded
    }
}
