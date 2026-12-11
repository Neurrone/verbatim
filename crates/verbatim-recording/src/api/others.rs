//! The calls of a process's surroundings that the readers make beside an
//! application's: its processes, its clock and its worker's charge
//! (`docs/design/recording.md`, "The replay build's amendment").

use super::{P, Pr};
use crate::utf16::Utf16;

crate::api! {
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

crate::api! {
    /// The clock.
    pub trait ClockApi, calls ClockCall, in Clock {
        /// The time, in microseconds on the run's clock.
        Now => fn now() -> P<u64>;
    }
}

crate::api! {
    /// The calling thread's link to its shell.
    pub trait LinkApi, calls LinkCall, in Link {
        /// Whether the calling worker was abandoned, so that it makes no
        /// further call into an application.
        Abandoned => fn abandoned() -> P<bool>;
    }
}
