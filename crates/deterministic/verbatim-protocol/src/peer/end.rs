//! Why a child of Core's ended: the one end report, its exit code.
//! A reader ends deliberately with a
//! [`ReaderEnd`]'s code, and Core reads the code once its process has exited
//! and parses it once into a [`ChildEnd`]. No message on the pipe says why.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Every deliberate end of a reader, each with its fixed exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ReaderEnd {
    /// Core closed its pipe, and the clean shutdown ran: code 0.
    PipeClosed,
    /// A read on Core's pipe failed, or a write to it failed for a reason
    /// other than Core's close of the pipe, which leaves the end to the read.
    PipeBroke,
    /// A frame of Core's did not decode in the reader's state.
    Malformed,
    /// Its hooks, start registrations, shell or a worker could not start.
    StartFailed,
    /// A thread of its own panicked.
    Panicked,
    /// It found a defect in itself.
    Defect,
    /// An outpost's program, opened at its assignment, had another creation
    /// time or had exited.
    ProgramGone,
}

impl ReaderEnd {
    /// Every end, each once.
    pub const ALL: [Self; 7] = [
        Self::PipeClosed,
        Self::PipeBroke,
        Self::Malformed,
        Self::StartFailed,
        Self::Panicked,
        Self::Defect,
        Self::ProgramGone,
    ];

    /// The exit code a reader ends with. None is 1, which any process may
    /// exit with by accident, as a failed `TerminateProcess` of its own or a
    /// task manager's end gives it, nor in [`ChildEnd::Crashed`]'s range, nor
    /// an [`EndWhy`]'s.
    #[must_use]
    pub const fn code(self) -> u32 {
        match self {
            Self::PipeClosed => 0,
            Self::Defect => 3,
            Self::Panicked => 4,
            Self::PipeBroke => 5,
            Self::Malformed => 6,
            Self::StartFailed => 7,
            Self::ProgramGone => 8,
        }
    }

    /// The end whose code is `code`, `None` for a code no deliberate end has.
    #[must_use]
    pub const fn of_code(code: u32) -> Option<Self> {
        Some(match code {
            0 => Self::PipeClosed,
            3 => Self::Defect,
            4 => Self::Panicked,
            5 => Self::PipeBroke,
            6 => Self::Malformed,
            7 => Self::StartFailed,
            8 => Self::ProgramGone,
            _ => return None,
        })
    }
}

/// The exit code Core's shell gives `TerminateJobObject` when it ends a
/// child that did not end itself in time, or whose exit it cannot wait for.
pub const ENDED_BY_CORE: u32 = 0x5642_0000;

/// The exit code Core's shell gives a child it has no use for, which is
/// healthy, so its end leaves no dump.
pub const UNWANTED_BY_CORE: u32 = 0x5642_0001;

/// Why Core ends a child. The child's exit code carries it to whoever reads
/// its end, so nothing beside the code keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum EndWhy {
    /// It did not exit within its shutdown limit.
    Hung,
    /// Core no longer holds it, as one whose program exited during its
    /// launch.
    Unwanted,
}

impl EndWhy {
    /// The exit code a child ended for this reason is given.
    #[must_use]
    pub const fn code(self) -> u32 {
        match self {
            Self::Hung => ENDED_BY_CORE,
            Self::Unwanted => UNWANTED_BY_CORE,
        }
    }
}

/// Why a child ended, as Core parses its exit code once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChildEnd {
    /// It ended itself, for this reason.
    Deliberate(ReaderEnd),
    /// Core's shell ended it, with an [`EndWhy`]'s code.
    EndedByCore,
    /// An exception ended it: an `NTSTATUS` of warning or error severity,
    /// such as an access violation's `0xC0000005` or a fast fail's
    /// `0xC0000409`, which a native exception handler's end gives too.
    Crashed(u32),
    /// Any other code, such as 1.
    Unknown(u32),
    /// It exited, but Windows would not give its code, so why is not
    /// known.
    Unread,
}

impl ChildEnd {
    /// Whether the end shows a defect, Verbatim's own or a native crash:
    /// one that ended deliberately on a broken rule or a panic, or with a
    /// code no deliberate end has.
    #[must_use]
    pub const fn is_defect(self) -> bool {
        match self {
            Self::Deliberate(end) => match end {
                ReaderEnd::Malformed | ReaderEnd::Defect | ReaderEnd::Panicked => true,
                ReaderEnd::PipeClosed
                | ReaderEnd::PipeBroke
                | ReaderEnd::StartFailed
                | ReaderEnd::ProgramGone => false,
            },
            Self::Crashed(_) | Self::Unknown(_) => true,
            Self::EndedByCore | Self::Unread => false,
        }
    }

    /// Whether the child ended because the program it served had gone.
    #[must_use]
    pub const fn program_gone(self) -> bool {
        match self {
            Self::Deliberate(end) => match end {
                ReaderEnd::ProgramGone => true,
                ReaderEnd::PipeClosed
                | ReaderEnd::PipeBroke
                | ReaderEnd::Malformed
                | ReaderEnd::StartFailed
                | ReaderEnd::Panicked
                | ReaderEnd::Defect => false,
            },
            Self::EndedByCore | Self::Crashed(_) | Self::Unknown(_) | Self::Unread => false,
        }
    }

    /// The end an exit code says.
    #[must_use]
    pub const fn parse(code: u32) -> Self {
        if matches!(code, ENDED_BY_CORE | UNWANTED_BY_CORE) {
            return Self::EndedByCore;
        }
        // An `NTSTATUS`'s top bit is set for the warning and error severities.
        if code & 0x8000_0000 != 0 {
            return Self::Crashed(code);
        }
        match ReaderEnd::of_code(code) {
            Some(end) => Self::Deliberate(end),
            None => Self::Unknown(code),
        }
    }
}

/// How long an ending reader has to exit after its pipe to Core is closed,
/// before it is ended: the readers' shutdown limit in the skeleton, read by
/// Core's reducer for a child it closes and by the guardian for a dead
/// Core's generation (ADR 0010, "The guardian").
pub const SHUTDOWN_LIMIT: Duration = Duration::from_secs(21);

/// How long an ended process has to exit before it is dropped: no thread of
/// it runs by then, only its kernel I/O holds it. Read by Core's shell for a
/// child it ended and by the guardian for a generation it ended
/// (ADR 0010, "The guardian").
pub const TERMINATED_BOUND: Duration = Duration::from_secs(2);

/// How long the end of a hung child waits for the child's snapshot, and a dump
/// for a snapshot still being taken
/// (`books/dev/src/explanation/design/dumps.md`, "The crash link"). A snapshot
/// takes about 3 milliseconds.
pub const SNAPSHOT_LIMIT: Duration = Duration::from_millis(500);

/// How long a child that asked its parent for a snapshot has to end itself
/// once it is answered, before its parent ends it.
pub const CRASH_EXIT_BOUND: Duration = Duration::from_secs(2);

/// The exit code of a fast fail, `STATUS_STACK_BUFFER_OVERRUN`, which
/// `__fastfail` ends a process with and which runs no exception filter.
pub const FAST_FAIL: u32 = 0xC000_0409;

/// Every deliberate end of Core's process, each with its fixed exit code,
/// the codes Core's shell has always ended with
/// (ADR 0010, "The guardian").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreEnd {
    /// A quit, or a stop event of the guardian's obeyed: code 0.
    Stopped,
    /// A wait of Core's failed.
    Defect,
    /// A thread of Core's panicked.
    Panicked,
    /// A start that cannot succeed on a retry.
    StartFailed,
    /// The synthesizer failed.
    NoSpeech,
}

impl CoreEnd {
    /// Every end, each once.
    pub const ALL: [Self; 5] = [
        Self::Stopped,
        Self::Defect,
        Self::Panicked,
        Self::StartFailed,
        Self::NoSpeech,
    ];

    /// The exit code Core ends with: a reader's code for the ends the two
    /// share, so none is 1, in [`CoreExit::Crashed`]'s range or
    /// [`ENDED_BY_GUARDIAN`].
    #[must_use]
    pub const fn code(self) -> u32 {
        match self {
            Self::Stopped => 0,
            Self::Defect => 3,
            Self::Panicked => 4,
            Self::StartFailed => 7,
            Self::NoSpeech => 9,
        }
    }

    /// The end whose code is `code`, `None` for a code no deliberate end
    /// has.
    #[must_use]
    pub const fn of_code(code: u32) -> Option<Self> {
        Some(match code {
            0 => Self::Stopped,
            3 => Self::Defect,
            4 => Self::Panicked,
            7 => Self::StartFailed,
            9 => Self::NoSpeech,
            _ => return None,
        })
    }
}

/// The exit code the guardian gives Core when it ends a Core it judged hung.
pub const ENDED_BY_GUARDIAN: u32 = 0x5647_0000;

/// Why Core's process ended, as the guardian parses its exit code once
/// (ADR 0010, "The guardian").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreExit {
    /// Core ended itself, for this reason.
    Ended(CoreEnd),
    /// The guardian ended it, with [`ENDED_BY_GUARDIAN`].
    EndedByGuardian,
    /// An exception ended it: an `NTSTATUS` of warning or error severity,
    /// a fast fail's `0xC0000409` among them.
    Crashed(u32),
    /// Any other code, such as Task Manager's 1.
    Unknown(u32),
    /// It exited, but Windows would not give its code.
    Unread,
}

impl CoreExit {
    /// The exit an exit code says.
    #[must_use]
    pub const fn parse(code: u32) -> Self {
        if code == ENDED_BY_GUARDIAN {
            return Self::EndedByGuardian;
        }
        // An `NTSTATUS`'s top bit is set for the warning and error severities.
        if code & 0x8000_0000 != 0 {
            return Self::Crashed(code);
        }
        match CoreEnd::of_code(code) {
            Some(end) => Self::Ended(end),
            None => Self::Unknown(code),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ChildEnd, ENDED_BY_CORE, EndWhy, ReaderEnd};
    use super::{CoreEnd, CoreExit, ENDED_BY_GUARDIAN};

    /// Every end of Core's parses back to itself, and no other small code
    /// is one; the guardian's code and a crash's are told apart.
    #[test]
    fn each_core_end_parses_to_itself() {
        for end in CoreEnd::ALL {
            assert_eq!(CoreExit::parse(end.code()), CoreExit::Ended(end));
        }
        let codes: Vec<u32> = CoreEnd::ALL.iter().map(|end| end.code()).collect();
        for code in 0..256 {
            let deliberate = matches!(CoreExit::parse(code), CoreExit::Ended(_));
            assert_eq!(deliberate, codes.contains(&code), "code {code}");
        }
        assert_eq!(
            CoreExit::parse(ENDED_BY_GUARDIAN),
            CoreExit::EndedByGuardian
        );
        // A status of warning severity, as a breakpoint's, and one of error.
        for code in [0x8000_0003, 0xC000_0409] {
            assert_eq!(CoreExit::parse(code), CoreExit::Crashed(code));
        }
        assert_eq!(CoreExit::parse(1), CoreExit::Unknown(1));
        assert_ne!(ENDED_BY_GUARDIAN, ENDED_BY_CORE);
    }

    /// Every deliberate end parses back to itself, so no two share a code,
    /// and none is taken for Core's end or a crash; and no other small code
    /// is a deliberate end's.
    #[test]
    fn each_deliberate_end_parses_to_itself() {
        for end in ReaderEnd::ALL {
            assert_eq!(ChildEnd::parse(end.code()), ChildEnd::Deliberate(end));
        }
        let codes: Vec<u32> = ReaderEnd::ALL.iter().map(|end| end.code()).collect();
        for code in 0..256 {
            let deliberate = matches!(ChildEnd::parse(code), ChildEnd::Deliberate(_));
            assert_eq!(deliberate, codes.contains(&code), "code {code}");
        }
    }

    /// Core's code, an exception's and any other are told apart from a
    /// reader's own ends.
    #[test]
    fn other_codes_are_core_s_a_crash_or_unknown() {
        for why in [EndWhy::Hung, EndWhy::Unwanted] {
            assert_eq!(ChildEnd::parse(why.code()), ChildEnd::EndedByCore);
        }
        assert_ne!(EndWhy::Hung.code(), EndWhy::Unwanted.code());
        assert_eq!(ChildEnd::parse(0xC000_0005), ChildEnd::Crashed(0xC000_0005));
        assert_eq!(ChildEnd::parse(0x8000_0003), ChildEnd::Crashed(0x8000_0003));
        assert_eq!(ChildEnd::parse(1), ChildEnd::Unknown(1));
        assert_eq!(ChildEnd::parse(2), ChildEnd::Unknown(2));
        assert_eq!(ChildEnd::parse(101), ChildEnd::Unknown(101));
    }
}
