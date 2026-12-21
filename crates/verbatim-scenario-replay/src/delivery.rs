//! What becomes of each recorded hand-off in the replay
//! (`docs/design/replay-by-types.md`, "Routes and delivery"): one function,
//! [`deliver`], answers it from where its route's two ends are seen in the
//! recording and how the receiver ended.

use verbatim_windows_calls::api::route::Route;

/// Where one end of a hand-off is in the recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Its line is in a turn the replay runs.
    Run,
    /// Its line is in a turn the replay does not run: before its thread's
    /// start point, on a thread no replay runs, or in a reader the replay
    /// does not run.
    Unrun,
    /// Its sender writes no line of it: the keyboard hook and the audio pass,
    /// whose items their `take` names by their own numbers.
    Unlined,
    /// Its log may have held its line but does not: a dump's window begins
    /// after it, or the log ends before it.
    Lost,
    /// Its receiver took a later hand-off on the same pipe, which it reads in
    /// order, and not this one.
    Skipped,
    /// Its log covers the time and holds no line of it.
    Absent,
}

/// How the receiver's side ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    /// Core closed the pipe the hand-off travels before reading it.
    Closed,
    /// The receiver's log proves its thread's end.
    Ended,
    /// The receiver's log stops where its thread may still have run.
    Open,
}

/// What becomes of a hand-off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Taken before the receiver's start point: its restored state holds it.
    Held,
    /// Taken in a turn the replay runs, from what the replayed sender makes
    /// again.
    Remade,
    /// Taken in a turn the replay runs, from its recorded content, since the
    /// replay does not make it again.
    Recorded,
    /// Sent, and not taken by the time the receiver's log stops.
    InFlight,
    /// Sent, and never taken, for the reason given.
    NeverTaken(Why),
    /// Its receiver's log lost where it would be taken, so whether it was is
    /// not known.
    Unknowable,
    /// No sound recording holds it: a miss.
    Broken(Why),
}

/// Why a hand-off was never taken, or is broken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Core closed its pipe first.
    PipeClosed,
    /// Its receiver ended with it queued.
    ReceiverEnded,
    /// Taken, and its sender's whole log holds no line of it.
    TakenUnsent,
    /// Its receiver read past it on its pipe.
    Skipped,
    /// It has neither a line of its sending nor of its taking.
    Unseen,
    /// Its route has no sender that writes no line or no pipe to close, or
    /// it names a taking with no line.
    NotOnRoute,
}

/// What becomes of the hand-off on `route` whose sending is `sent` and whose
/// taking is `taken`, its receiver's side having ended as `ends`. Only the
/// hook and the audio pass hand on with no line, and only a pipe is closed.
#[must_use]
pub const fn deliver(route: Route, sent: Seen, taken: Seen, ends: Ends) -> Delivery {
    let unlined = matches!(route, Route::HookToCore | Route::ToSpeech);
    let piped = matches!(route, Route::CoreToReader | Route::ReaderToCore);
    if matches!(sent, Seen::Unlined) && !unlined {
        return Delivery::Broken(Why::NotOnRoute);
    }
    match taken {
        Seen::Unrun => Delivery::Held,
        Seen::Run => match sent {
            Seen::Run => Delivery::Remade,
            Seen::Unrun | Seen::Unlined | Seen::Lost => Delivery::Recorded,
            Seen::Skipped | Seen::Absent => Delivery::Broken(Why::TakenUnsent),
        },
        Seen::Lost => Delivery::Unknowable,
        Seen::Skipped => Delivery::Broken(Why::Skipped),
        Seen::Unlined => Delivery::Broken(Why::NotOnRoute),
        Seen::Absent => match (sent, ends) {
            (Seen::Unlined | Seen::Lost | Seen::Skipped | Seen::Absent, _) => {
                Delivery::Broken(Why::Unseen)
            }
            (Seen::Run | Seen::Unrun, Ends::Closed) if piped => {
                Delivery::NeverTaken(Why::PipeClosed)
            }
            (Seen::Run | Seen::Unrun, Ends::Closed) => Delivery::Broken(Why::NotOnRoute),
            (Seen::Run | Seen::Unrun, Ends::Ended) => Delivery::NeverTaken(Why::ReceiverEnded),
            (Seen::Run | Seen::Unrun, Ends::Open) => Delivery::InFlight,
        },
    }
}

impl Delivery {
    /// Whether the replay lists it as a miss.
    #[must_use]
    pub const fn missed(self) -> bool {
        matches!(self, Self::Broken(_))
    }
}

#[cfg(test)]
mod tests;

pub mod table;
