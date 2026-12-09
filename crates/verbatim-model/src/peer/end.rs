//! Why a child of Core's ended: the one end report, its exit code
//! (`docs/design/protocol.md`, change 6). A reader ends deliberately with a
//! [`ReaderEnd`]'s code, and Core reads the code once its process has exited
//! and parses it once into a [`ChildEnd`]. No message on the pipe says why.

use serde::{Deserialize, Serialize};

/// Every deliberate end of a reader, each with its fixed exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ReaderEnd {
    /// Core closed its pipe, and the clean shutdown ran: code 0.
    PipeClosed,
    /// A read or a write on Core's pipe failed.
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
    /// [`ENDED_BY_CORE`].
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
/// child that did not end itself in time.
pub const ENDED_BY_CORE: u32 = 0x5642_0000;

/// Why a child ended, as Core parses its exit code once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChildEnd {
    /// It ended itself, for this reason.
    Deliberate(ReaderEnd),
    /// Core's shell ended it, with [`ENDED_BY_CORE`].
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
    /// The end an exit code says.
    #[must_use]
    pub const fn parse(code: u32) -> Self {
        if code == ENDED_BY_CORE {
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

#[cfg(test)]
mod tests {
    use super::{ChildEnd, ENDED_BY_CORE, ReaderEnd};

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
        assert_eq!(ChildEnd::parse(ENDED_BY_CORE), ChildEnd::EndedByCore);
        assert_eq!(ChildEnd::parse(0xC000_0005), ChildEnd::Crashed(0xC000_0005));
        assert_eq!(ChildEnd::parse(0x8000_0003), ChildEnd::Crashed(0x8000_0003));
        assert_eq!(ChildEnd::parse(1), ChildEnd::Unknown(1));
        assert_eq!(ChildEnd::parse(2), ChildEnd::Unknown(2));
        assert_eq!(ChildEnd::parse(101), ChildEnd::Unknown(101));
    }
}
