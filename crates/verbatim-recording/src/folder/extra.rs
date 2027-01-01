//! A recording's extra files: those that lie beside its database and are
//! not sealed into it, a crash's minidump and the video's files. Each is
//! named here, by one function, and its name parsed here, by one parser,
//! for whoever writes one, seals the folder or reads the list back.

use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};

use crate::ids::{LogId, ReaderRole};

/// One of a recording's extra files, as its name says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Extra {
    /// The minidump of a process that crashed or was ended hung.
    Dump(CrashDump),
    /// The video with its sound, `video.mp4`.
    Video,
    /// The video a join that ended midway was writing, `video.mp4.part`.
    UnfinishedVideo,
    /// The screen's capture, `video-capture.mp4`, kept where no join
    /// succeeded.
    Capture,
    /// A Core generation's sound file, `speech-core-<pid>-<generation>.wav`,
    /// kept where no join took it.
    Sound(LogId),
    /// What ffmpeg wrote as it encoded the capture, `video-capture.log`.
    CaptureLog,
    /// What ffmpeg wrote as it joined the video, `video-join.log`.
    JoinLog,
}

/// The files whose name is one word, each with it.
const NAMED: [(&str, Extra); 5] = [
    ("video.mp4", Extra::Video),
    ("video.mp4.part", Extra::UnfinishedVideo),
    ("video-capture.mp4", Extra::Capture),
    ("video-capture.log", Extra::CaptureLog),
    ("video-join.log", Extra::JoinLog),
];

/// The name of the sound file of the Core whose log is `core`.
#[must_use]
pub fn sound_file(core: LogId) -> String {
    format!("speech-{core}.wav")
}

impl Extra {
    /// The extra file named `name`; none for any other name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        if let Some((_, named)) = NAMED.iter().find(|(known, _)| *known == name) {
            return Some(named.clone());
        }
        if let Some(log) = name
            .strip_prefix("speech-")
            .and_then(|rest| rest.strip_suffix(".wav"))
        {
            return match log.parse::<LogId>().ok()? {
                core @ LogId::Core { .. } => Some(Self::Sound(core)),
                LogId::Guardian | LogId::Reader { .. } => None,
            };
        }
        CrashDump::parse(name).map(Self::Dump)
    }

    /// Its kind, as the database's `file` table names it.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Dump(dump) => match dump.written {
                Written::Whole => "crash dump",
                Written::Unfinished => "unfinished crash dump",
            },
            Self::Video => "video",
            Self::UnfinishedVideo => "unfinished video",
            Self::Capture => "screen capture without sound",
            Self::Sound(_) => "sound",
            Self::CaptureLog => "ffmpeg's log of the capture",
            Self::JoinLog => "ffmpeg's log of the video's join",
        }
    }

    /// The dump it is; none for any other file.
    #[must_use]
    pub const fn dump(&self) -> Option<&CrashDump> {
        match self {
            Self::Dump(dump) => Some(dump),
            Self::Video
            | Self::UnfinishedVideo
            | Self::Capture
            | Self::Sound(_)
            | Self::CaptureLog
            | Self::JoinLog => None,
        }
    }

    /// The process it is of; none for the video's files.
    #[must_use]
    pub const fn process(&self) -> Option<LogId> {
        match self {
            Self::Dump(dump) => Some(dump.process.0),
            Self::Sound(log) => Some(*log),
            Self::Video
            | Self::UnfinishedVideo
            | Self::Capture
            | Self::CaptureLog
            | Self::JoinLog => None,
        }
    }
}

/// Why a process was dumped: each reason a dump's name gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DumpReason {
    /// It crashed.
    Crash,
    /// It had not started in time, and was ended.
    Start,
    /// It had not exited in time, and was ended.
    Exit,
    /// It was judged hung as it ran, and was ended.
    Hang,
    /// A child whose exit code is an exception's.
    Crashed,
    /// A child that failed fast.
    FastFail,
    /// A child that panicked.
    Panicked,
    /// A child that ended itself on a defect.
    Deliberate,
    /// A child whose exit code no end of Verbatim's has.
    UnknownEnd,
    /// A child whose exit code could not be read.
    Unread,
    /// A child Core ended, which wrote no crash: hung, or staying once it was
    /// snapshotted.
    EndedByCore,
    /// A child that crashed and then ended with a clean code, or stayed and was
    /// ended by Core.
    CrashedThenEnded,
    /// A child snapshotted with no crash of its own, as Core ended it hung,
    /// that then ended with a clean code.
    HungThenEnded,
}

impl DumpReason {
    /// Every reason.
    const ALL: [Self; 13] = [
        Self::Crash,
        Self::Start,
        Self::Exit,
        Self::Hang,
        Self::Crashed,
        Self::FastFail,
        Self::Panicked,
        Self::Deliberate,
        Self::UnknownEnd,
        Self::Unread,
        Self::EndedByCore,
        Self::CrashedThenEnded,
        Self::HungThenEnded,
    ];

    /// Its word in a dump's name.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Crash => "crash",
            Self::Start => "start",
            Self::Exit => "exit",
            Self::Hang => "hang",
            Self::Crashed => "crashed",
            Self::FastFail => "fast-fail",
            Self::Panicked => "panicked",
            Self::Deliberate => "deliberate",
            Self::UnknownEnd => "unknown-end",
            Self::Unread => "unread",
            Self::EndedByCore => "ended-by-core",
            Self::CrashedThenEnded => "crashed-then-ended",
            Self::HungThenEnded => "hung-then-ended",
        }
    }
}

/// A process that may be dumped: any that records but the guardian, which
/// nobody dumps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DumpedProcess(LogId);

impl DumpedProcess {
    /// The Core `pid` of `generation`.
    #[must_use]
    pub const fn core(pid: NonZeroU32, generation: NonZeroU32) -> Self {
        Self(LogId::Core { pid, generation })
    }

    /// The reader `pid` of `role`, the launch `peer` of the Core of
    /// `generation`.
    #[must_use]
    pub const fn reader(
        role: ReaderRole,
        pid: NonZeroU32,
        (generation, peer): (NonZeroU32, NonZeroU64),
    ) -> Self {
        Self(LogId::Reader {
            role,
            pid,
            generation,
            peer,
        })
    }

    /// The process whose log is `log`; none for the guardian.
    const fn of(log: LogId) -> Option<Self> {
        match log {
            LogId::Core { .. } | LogId::Reader { .. } => Some(Self(log)),
            LogId::Guardian => None,
        }
    }
}

/// Whether a dump's file was written to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// It was, and then named.
    Whole,
    /// Its writer ended or failed midway: it keeps its part's name, and
    /// says that a dump was lost.
    Unfinished,
}

/// A process's minidump in a recording's folder,
/// `crash-<log id>-<reason>.dmp`, with `.part` after it until it is whole.
/// A process ends once, so its log id makes the name unique in the folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrashDump {
    /// The dumped process.
    process: DumpedProcess,
    /// Why it was dumped.
    reason: DumpReason,
    /// Whether it is whole.
    written: Written,
}

impl CrashDump {
    /// The whole dump of `process`, made for `reason`.
    #[must_use]
    pub const fn new(process: DumpedProcess, reason: DumpReason) -> Self {
        Self {
            process,
            reason,
            written: Written::Whole,
        }
    }

    /// The same dump while it is being written.
    #[must_use]
    pub fn unfinished(&self) -> Self {
        Self {
            written: Written::Unfinished,
            ..*self
        }
    }

    /// Why the process was dumped.
    #[must_use]
    pub const fn reason(&self) -> DumpReason {
        self.reason
    }

    /// The dump whose file is named `name`; none for any other name.
    fn parse(name: &str) -> Option<Self> {
        let rest = name.strip_prefix("crash-")?;
        let (stem, written) = match rest.strip_suffix(".dmp.part") {
            Some(stem) => (stem, Written::Unfinished),
            None => (rest.strip_suffix(".dmp")?, Written::Whole),
        };
        // A log id is of three parts for Core and of four for a reader, and
        // none parses as both.
        let hyphens: Vec<usize> = stem.match_indices('-').map(|(at, _)| at).collect();
        [2, 3].into_iter().find_map(|last| {
            let (log, word) = stem.split_at_checked(*hyphens.get(last)?)?;
            let word = word.strip_prefix('-')?;
            let reason = DumpReason::ALL
                .into_iter()
                .find(|reason| reason.word() == word)?;
            let dump = Self {
                written,
                ..Self::new(DumpedProcess::of(log.parse().ok()?)?, reason)
            };
            // A number written otherwise, as with a leading zero, is no name
            // of ours.
            (dump.to_string() == name).then_some(dump)
        })
    }
}

impl fmt::Display for CrashDump {
    /// The file's name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let part = match self.written {
            Written::Whole => "",
            Written::Unfinished => ".part",
        };
        write!(
            f,
            "crash-{}-{}.dmp{part}",
            self.process.0,
            self.reason.word()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dump's name reads back as the dump it was made from, Core's and a
    /// reader's, whole and as a part, for each reason.
    #[test]
    fn a_crash_dumps_name_reads_back() {
        for (log, reason, name) in [
            ("core-7-2", DumpReason::Crash, "crash-core-7-2-crash.dmp"),
            ("core-7-2", DumpReason::Start, "crash-core-7-2-start.dmp"),
            ("core-7-2", DumpReason::Exit, "crash-core-7-2-exit.dmp"),
            (
                "listener-9-2-1",
                DumpReason::Hang,
                "crash-listener-9-2-1-hang.dmp",
            ),
            (
                "outpost-9-2-1",
                DumpReason::HungThenEnded,
                "crash-outpost-9-2-1-hung-then-ended.dmp",
            ),
            (
                "core-7-2",
                DumpReason::FastFail,
                "crash-core-7-2-fast-fail.dmp",
            ),
        ] {
            let log: LogId = log.parse().unwrap();
            let dump = CrashDump::new(DumpedProcess::of(log).unwrap(), reason);
            assert_eq!(dump.to_string(), name);
            let part = dump.unfinished();
            assert_eq!(part.to_string(), format!("{name}.part"));
            for (dump, name) in [(dump, name.to_owned()), (part, format!("{name}.part"))] {
                let read = Extra::parse(&name).unwrap();
                assert_eq!(read, Extra::Dump(dump));
                assert_eq!(read.process(), Some(log));
                assert_eq!(dump.reason(), reason);
            }
        }
    }

    /// A name that is no dump's is refused: the guardian's, one with no
    /// reason, one whose log or reason is malformed, and one of the dumps
    /// folder's.
    #[test]
    fn a_name_that_is_no_dumps_is_refused() {
        for name in [
            "crash-guardian-crash.dmp",
            "crash-core-7-2.dmp",
            "crash-core-7-2-.dmp",
            "crash-core-7-0-crash.dmp",
            "crash-core-07-2-crash.dmp",
            "crash-listener-9-2-crash.dmp",
            "crash-core-7-2-Crash.dmp",
            "crash-core-7-2-other.dmp",
            "crash-core-7-2-crash.dmp.tmp",
            "core-20261221T101010123-7-0-crash.dmp",
        ] {
            assert_eq!(Extra::parse(name), None, "{name}");
        }
    }
}
