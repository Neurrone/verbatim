//! The routes a hand-off between threads travels
//! (`docs/design/replay-by-types.md`, "Routes and delivery"): every item
//! handed on in a `send` line, stamped by the hook or read from a pipe is a
//! [`HandOff`], which names its route, so a type with none is not handed on:
//!
//! ```compile_fail,E0277
//! use verbatim_windows_calls::api::Hands;
//! #[derive(serde::Serialize)]
//! struct Unrouted;
//! fn handing(turn: &impl Hands) {
//!     let _ = turn.send(Unrouted);
//! }
//! ```
//!
//! The replay decides what becomes of each recorded hand-off on its route by
//! one function, `verbatim_scenario_replay::delivery::deliver`.

use serde::{Deserialize, Serialize};

/// The way one hand-off travels, from its sender's thread to its receiver's.
/// A hand-off between threads of one process writes it on its `send` line,
/// for the replay's table of deliveries to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    /// Core's start values, handed on by the thread that starts Core.
    CoreStart,
    /// A message of Core's to a reader, on its pipe.
    CoreToReader,
    /// A reader's message to Core, on its pipe.
    ReaderToCore,
    /// What the keyboard hook posts Core, which writes no line.
    HookToCore,
    /// What any other thread posts Core's inbox from outside a turn: a
    /// launch's answer, an exit, a control request, a pipe's end, a defect.
    CoreInbox,
    /// Speech's word to Core of its progress.
    SpeechToCore,
    /// What Core, the hook and the audio pass give the speech queue.
    ToSpeech,
    /// A reader's root's message to one of its workers.
    RootToWorker,
    /// A worker's item for its root.
    WorkerToRoot,
    /// A reader's root's request of its registration thread.
    RootToRegistration,
    /// The registration thread's answer to its root.
    RegistrationToRoot,
    /// What a callback heard, for its reader's root.
    CallbackToRoot,
}

impl Route {
    /// Every route, in order.
    pub const ALL: [Self; 12] = [
        Self::CoreStart,
        Self::CoreToReader,
        Self::ReaderToCore,
        Self::HookToCore,
        Self::CoreInbox,
        Self::SpeechToCore,
        Self::ToSpeech,
        Self::RootToWorker,
        Self::WorkerToRoot,
        Self::RootToRegistration,
        Self::RegistrationToRoot,
        Self::CallbackToRoot,
    ];
}

/// An item handed between threads, which names the route it travels: a
/// type carried by one channel names that channel's route, and one that
/// travels several matches its variants exhaustively, as a reader's item
/// does, which comes from a worker, the registration thread or a callback.
pub trait HandOff: Serialize {
    /// The route it travels.
    fn route(&self) -> Route;
}

impl<T: HandOff> HandOff for &T {
    fn route(&self) -> Route {
        (**self).route()
    }
}
