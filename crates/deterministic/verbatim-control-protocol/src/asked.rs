//! What Core is asked by a client: one type, from the plane that reads the
//! request to who answers it, and the line that holds it in Core's log. None of it
//! is on the wire. There a client writes a [`Request`](crate::Request), some of
//! which the plane answers itself.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::ReloadOf;

/// A client's request that Core answers. `R` answers it, and is no content of its
/// line; `M` is a module's name, parsed.
#[derive(Debug, Serialize, Deserialize)]
#[serde(bound(
    serialize = "M: Serialize",
    deserialize = "R: Default, M: Deserialize<'de>"
))]
pub enum Asked<R, M> {
    /// A read of Core's records between two steps.
    Read(Read<R>),
    /// [`Request::AwaitIdle`](crate::Request::AwaitIdle), stepped.
    AwaitIdle {
        /// The harness's numbered input to wait for, if any: none is
        /// written `null`, and a line without it is refused.
        #[serde(deserialize_with = "verbatim_model::required::present")]
        after: Option<u64>,
        /// How long Core waits, on its own clock.
        within: Duration,
        /// Its answer.
        #[serde(skip)]
        reply: R,
    },
    /// [`Request::DumpTree`](crate::Request::DumpTree), stepped.
    DumpTree {
        /// Whether each node's location is read.
        locations: bool,
        /// Its answer.
        #[serde(skip)]
        reply: R,
    },
    /// [`Request::ReloadRules`](crate::Request::ReloadRules), stepped.
    ReloadRules {
        /// Which modules'.
        of: ReloadOf<M>,
        /// Its answer.
        #[serde(skip)]
        reply: R,
    },
    /// [`Request::Quit`](crate::Request::Quit), stepped once the keyboard hook is
    /// stopped. The connection's end answers it.
    Quit,
    /// [`Request::OpenMenu`](crate::Request::OpenMenu), taken between turns without
    /// stepping, as a click on the tray icon: the menu is asked to open at the
    /// pointer, and once it is, the answer is [`ReplyPayload::Ok`](crate::ReplyPayload::Ok).
    OpenMenu(#[serde(skip)] R),
    /// [`Request::DumpRecorder`](crate::Request::DumpRecorder), taken between turns
    /// without stepping: the shell starts a dump of every section it holds, whose
    /// thread answers once it has written it.
    DumpRecorder(#[serde(skip)] R),
    /// [`Request::StartRecording`](crate::Request::StartRecording), taken without
    /// stepping.
    StartRecording {
        /// The recording's folder.
        folder: String,
        /// Whether it has a video.
        video: bool,
        /// Its answer.
        #[serde(skip)]
        reply: R,
    },
    /// [`Request::StopRecording`](crate::Request::StopRecording), taken without
    /// stepping.
    StopRecording(#[serde(skip)] R),
    /// A debug build's [`Request::InjectFault`](crate::Request::InjectFault) of a
    /// fault Core raises, acted in the turn that takes it, never stepped: its
    /// recorded `fault` call, whose line is written before the act, follows its
    /// hand-off line. As of a quit, nothing here answers it, for the reason its
    /// request's docs give.
    InjectFault(CoreFault),
}

/// A read of Core's records, answered between two steps.
#[derive(Debug, Serialize, Deserialize)]
#[serde(bound(serialize = "", deserialize = "R: Default"))]
pub enum Read<R> {
    /// [`Request::Status`](crate::Request::Status), whose active synthesizer the
    /// plane fills in as it writes the reply.
    Status(#[serde(skip)] R),
    /// [`Request::DumpFocus`](crate::Request::DumpFocus).
    Focus(#[serde(skip)] R),
    /// [`Request::DumpQueue`](crate::Request::DumpQueue).
    Queue(#[serde(skip)] R),
}

/// A fault Core raises in the turn that takes it: an
/// [`InjectedFault`](crate::InjectedFault) but the hook's, which never reaches Core.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreFault {
    /// A panic on Core's thread.
    PanicCore,
    /// A panic on a new thread of Core's.
    PanicThread,
    /// An access violation on Core's thread.
    Crash,
    /// A fast fail on Core's thread.
    FastFail,
    /// Core's thread parked for good in its turn.
    Hang,
}
