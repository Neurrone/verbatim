//! Callbacks (`docs/design/recording.md`, "The replay build's amendment",
//! "Callbacks"): a registration takes a sink for its callbacks, and the sink
//! receives each as a typed value. [`Recorded`] wraps the sink, so that each
//! delivery writes its `delivered` line, naming the registration, before it
//! is handed on; [`Replayed`] keeps the sink by the registration's recording
//! id, so that the replay delivers each recorded callback into it.
//!
//! A registration is not declared by `api!`, since a sink is no shape: its
//! call and its two implementations are written here, beside the module's
//! macro, and so are only this module's.

use serde::{Deserialize, Serialize};

use super::{Call, Held, Objects, Only, Recorded, Replayed, Source};
use crate::ids::ObjectId;
use crate::line::Json;

/// A registration's call, as its `typed` line holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Registration {
    /// [`WinEventApi::set_win_event_hook`].
    WinEvent {
        /// The event hooked: `eventMin` and `eventMax` both.
        event: u32,
        /// The process it is scoped to, 0 for every process.
        process: u32,
    },
}

impl Registration {
    /// The objects `answer`, its recorded answer, gives: the registration's
    /// own id when it was made.
    ///
    /// # Errors
    ///
    /// The answer is not a registration's answer.
    pub fn answered(&self, answer: &Json) -> Result<Vec<ObjectId>, serde_json::Error> {
        match self {
            Self::WinEvent { .. } => {
                let made: Option<ObjectId> = serde_json::from_str(answer.text())?;
                Ok(made.into_iter().collect())
            }
        }
    }
}

/// An MSAA callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MsaaCallback {
    /// A `WinEvent`, with the arguments the hook procedure was given
    /// beside its hook, which is the registration the sink was given to.
    WinEvent {
        /// `event`.
        event: u32,
        /// `hwnd`, its handle's value.
        window: isize,
        /// `idObject`.
        object: i32,
        /// `idChild`.
        child: i32,
        /// `idEventThread`.
        thread: u32,
        /// `dwmsEventTime`.
        time: u32,
    },
}

/// A callback of any API, as its `delivered` line holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Callback {
    /// An MSAA callback.
    Msaa(MsaaCallback),
}

impl Callback {
    /// The objects it names: none yet, since a `WinEvent` names its objects
    /// by their ids.
    #[must_use]
    pub const fn objects(&self) -> Vec<ObjectId> {
        match self {
            Self::Msaa(MsaaCallback::WinEvent { .. }) => Vec::new(),
        }
    }
}

/// Where a hook's `WinEvent`s go, on the thread that set the hook.
pub struct WinEventSink(Box<dyn Fn(MsaaCallback)>);

impl WinEventSink {
    /// A sink that hands each callback to `deliver`.
    pub fn new(deliver: impl Fn(MsaaCallback) + 'static) -> Self {
        Self(Box::new(deliver))
    }

    /// Delivers `callback` into it.
    pub fn deliver(&self, callback: MsaaCallback) {
        (self.0)(callback);
    }
}

impl std::fmt::Debug for WinEventSink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("WinEventSink")
    }
}

/// MSAA's registration: `SetWinEventHook`, out of context, on the calling
/// thread, which must run a message loop for the hook's events to arrive.
pub trait WinEventApi: Objects {
    /// A hook set, removed when it is dropped, on the thread that set it.
    type Hook: std::fmt::Debug;

    /// `SetWinEventHook` of `event` alone, scoped to `process`, 0 for every
    /// process, each event handed to `sink` on this thread: the hook, or
    /// none when Windows refused it, which it gives no reason for.
    ///
    /// # Errors
    ///
    /// Only a replayed call, when the recording does not answer it.
    fn set_win_event_hook(
        &mut self,
        event: u32,
        process: u32,
        sink: WinEventSink,
    ) -> Result<Option<Self::Hook>, Self::Miss>;
}

impl<A: WinEventApi> WinEventApi for Recorded<A> {
    type Hook = Held<A::Hook>;

    /// Records the registration's call and answer, the hook's id minted
    /// first, so that the sink it wraps names the hook in each `delivered`
    /// line it writes before handing the callback on.
    fn set_win_event_hook(
        &mut self,
        event: u32,
        process: u32,
        sink: WinEventSink,
    ) -> Result<Option<Self::Hook>, Self::Miss> {
        let (api, recorder) = self.parts();
        let call = Call::Registration(Registration::WinEvent { event, process });
        let typed = recorder.typed(&mut || Some(call.clone()), Only(()));
        let id = recorder.mint(Only(()));
        let wrapped = WinEventSink::new(move |callback| {
            recorder.delivered(id, &mut || Callback::Msaa(callback), Only(()));
            sink.deliver(callback);
        });
        let made = api.set_win_event_hook(event, process, wrapped)?;
        let held = made.map(|hook| Held {
            inner: hook,
            id,
            recorder,
        });
        // A hook with no id, its thread's recording stopped, has no answer
        // to write.
        let wire: Option<Option<ObjectId>> = match &held {
            Some(hook) => hook.id().map(Some),
            None => Some(None),
        };
        if let (Some(call), Some(wire)) = (typed, wire) {
            recorder.returned(call, Json::of(&wire), Only(()));
        }
        Ok(held)
    }
}

impl<S: Source> WinEventApi for Replayed<S> {
    type Hook = ObjectId;

    /// Answers the registration from the recording, and gives its sink to
    /// the source under the hook's id.
    fn set_win_event_hook(
        &mut self,
        event: u32,
        process: u32,
        sink: WinEventSink,
    ) -> Result<Option<ObjectId>, Self::Miss> {
        let call = Call::Registration(Registration::WinEvent { event, process });
        let made: Option<ObjectId> = self.answer(&call)?;
        if let Some(hook) = made {
            self.source_mut().hooked(hook, sink);
        }
        Ok(made)
    }
}
