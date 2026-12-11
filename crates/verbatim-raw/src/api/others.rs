//! The calls of a process's surroundings that the readers make beside an
//! application's: its processes, its clock and its worker's charge
//! (`docs/design/recording.md`, "The replay build's amendment").

use super::{Only, P, Pr, Recorded, Replayed, Source};
use crate::utf16::Utf16;

api! {
    /// kernel32's process calls. A process opened is closed when its
    /// object is dropped.
    pub trait ProcessApi, calls ProcessCall, in Process {
        /// `OpenProcess` for limited query.
        Open => fn open(pid: P<u32>) -> Result<Pr, P<i32>>;
        /// `GetExitCodeProcess`.
        ExitCode => fn exit_code(process: Pr) -> Result<P<u32>, P<i32>>;
        /// `GetProcessTimes`' creation time, in 100 ns.
        Created => fn created(process: Pr) -> Result<P<u64>, P<i32>>;
        /// `QueryFullProcessImageNameW`.
        Image => fn image(process: Pr) -> Result<P<Utf16>, P<i32>>;
    }
}

/// The clock: a read written as the `clock` line every read of the time
/// writes (section 3.5), which the replay answers from the turn it replays
/// and so never misses.
pub trait ClockApi {
    /// The time, in microseconds on the run's clock.
    fn now(&mut self) -> u64;
}

impl<A: ClockApi> ClockApi for Recorded<A> {
    fn now(&mut self) -> u64 {
        let (api, recorder) = self.parts();
        let us = api.now();
        recorder.clock(us, Only(()));
        us
    }
}

impl<S: Source> ClockApi for Replayed<S> {
    fn now(&mut self) -> u64 {
        self.source_mut().now()
    }
}

api! {
    /// The calling thread's link to its shell.
    pub trait LinkApi, calls LinkCall, in Link {
        /// Whether the calling worker was abandoned, so that it makes no
        /// further call into an application.
        Abandoned => fn abandoned() -> P<bool>;
    }
}
