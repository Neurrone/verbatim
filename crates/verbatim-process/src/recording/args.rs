//! How each process learns whether it records (`docs/design/recording.md`,
//! section 3.10): a launch's `--record <level>` and `--record-folder
//! <path>`, parsed once into [`Record`]; what the guardian hands each Core
//! generation on its command line, [`CoreRecording`]; and what Core's
//! shell hands each reader on its own, [`ChildRecording`]. Each is parsed
//! from the process's own `args_os`, so a folder whose name is not valid
//! Unicode arrives whole.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};

use crate::arguments::quote;

/// How much a recording holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// `detailed`: the logs.
    Detailed,
    /// `video`: the logs, with a video of the screen and Verbatim's audio.
    Video,
}

impl Level {
    /// Its name on the command line.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Detailed => "detailed",
            Self::Video => "video",
        }
    }

    /// The level `name` names.
    #[must_use]
    pub fn parse(name: &OsStr) -> Option<Self> {
        match name.to_str()? {
            "detailed" => Some(Self::Detailed),
            "video" => Some(Self::Video),
            _ => None,
        }
    }
}

/// A launch's recording, as its flags give it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    /// No `--record`.
    Off,
    /// `--record <level> --record-folder <path>`, the folder made absolute.
    On {
        /// The level.
        level: Level,
        /// The folder, absolute.
        folder: PathBuf,
    },
}

/// The launch's recording flag.
pub const RECORD: &str = "--record";
/// The launch's recording folder's flag.
pub const RECORD_FOLDER: &str = "--record-folder";

/// Why a launch's recording flags were refused, naming the flag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordRefused(pub String);

impl fmt::Display for RecordRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Record {
    /// Takes `--record` and `--record-folder` out of `args`, the command
    /// line after the program's name, giving the recording and the
    /// arguments left, in order; a relative folder is made absolute against
    /// the launch's working directory.
    ///
    /// # Errors
    ///
    /// A flag given twice; `--record` with no value or an unknown level;
    /// `--record-folder` with no value, or without `--record`; `--record`
    /// without `--record-folder`; a folder that cannot be made absolute.
    pub fn take(args: Vec<OsString>) -> Result<(Self, Vec<OsString>), RecordRefused> {
        let mut level = None;
        let mut folder: Option<PathBuf> = None;
        let mut rest = Vec::new();
        let mut args = args.into_iter();
        while let Some(argument) = args.next() {
            if argument == RECORD {
                let value = args.next().ok_or_else(|| {
                    RecordRefused(format!("{RECORD} needs a level: detailed or video"))
                })?;
                let parsed = Level::parse(&value).ok_or_else(|| {
                    RecordRefused(format!(
                        "{RECORD} {} is no level: detailed or video",
                        value.display()
                    ))
                })?;
                if level.replace(parsed).is_some() {
                    return Err(RecordRefused(format!("{RECORD} is given twice")));
                }
            } else if argument == RECORD_FOLDER {
                let value = args
                    .next()
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| RecordRefused(format!("{RECORD_FOLDER} needs a folder")))?;
                let absolute = std::path::absolute(&value).map_err(|error| {
                    RecordRefused(format!(
                        "{RECORD_FOLDER} {} cannot be made absolute: {error}",
                        value.display()
                    ))
                })?;
                if folder.replace(absolute).is_some() {
                    return Err(RecordRefused(format!("{RECORD_FOLDER} is given twice")));
                }
            } else {
                rest.push(argument);
            }
        }
        let record = match (level, folder) {
            (None, None) => Self::Off,
            (Some(level), Some(folder)) => Self::On { level, folder },
            (Some(_), None) => {
                return Err(RecordRefused(format!(
                    "{RECORD} needs {RECORD_FOLDER}: there is no default folder"
                )));
            }
            (None, Some(_)) => {
                return Err(RecordRefused(format!("{RECORD_FOLDER} needs {RECORD}")));
            }
        };
        Ok((record, rest))
    }
}

/// Why a recording's folder cannot be used.
#[derive(Debug)]
pub enum FolderRefused {
    /// It exists and holds something.
    NotEmpty(PathBuf),
    /// It does not exist, and neither does its parent.
    NoParent(PathBuf),
    /// It could not be read.
    Unread(PathBuf, std::io::Error),
}

impl fmt::Display for FolderRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotEmpty(path) => {
                write!(f, "the recording's folder {} is not empty", path.display())
            }
            Self::NoParent(path) => write!(
                f,
                "the recording's folder {} does not exist, and neither does its parent",
                path.display()
            ),
            Self::Unread(path, error) => {
                write!(
                    f,
                    "the recording's folder {} cannot be read: {error}",
                    path.display()
                )
            }
        }
    }
}

/// Checks a launch's folder before it asks a running Verbatim to replace
/// itself: it must not exist, its parent existing, or exist and hold
/// nothing. It creates nothing.
///
/// # Errors
///
/// The folder holds something, has no parent, or cannot be read.
pub fn check_folder(folder: &Path) -> Result<(), FolderRefused> {
    match std::fs::read_dir(folder) {
        Ok(mut entries) => match entries.next() {
            None => Ok(()),
            Some(_) => Err(FolderRefused::NotEmpty(folder.to_owned())),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match folder.parent().map(Path::is_dir) {
                Some(true) => Ok(()),
                Some(false) | None => Err(FolderRefused::NoParent(folder.to_owned())),
            }
        }
        Err(error) => Err(FolderRefused::Unread(folder.to_owned(), error)),
    }
}

/// What a recording generation records and says at its start (section
/// 7.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    /// `--record detailed`, the recording process running: "Recording
    /// enabled".
    Detailed,
    /// `--record video`, the recording process and its video running:
    /// "Recording with screen and audio capture enabled".
    Video,
    /// `--record video`, the recording process running and its video not:
    /// "Screen and audio capture failed; recording without video".
    VideoFailed,
    /// Either level, the recording process not running at this
    /// generation's start: "Recording failed to start". Each process still
    /// writes its log, for `--finalize` afterwards.
    RecorderFailed,
}

impl Recorded {
    /// Its name on Core's command line.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Detailed => "detailed",
            Self::Video => "video",
            Self::VideoFailed => "video-failed",
            Self::RecorderFailed => "recorder-failed",
        }
    }

    fn parse(name: &OsStr) -> Option<Self> {
        match name.to_str()? {
            "detailed" => Some(Self::Detailed),
            "video" => Some(Self::Video),
            "video-failed" => Some(Self::VideoFailed),
            "recorder-failed" => Some(Self::RecorderFailed),
            _ => None,
        }
    }

    /// Whether Core's speech side writes the sound file the video's join
    /// reads.
    #[must_use]
    pub fn taps_sound(self) -> bool {
        match self {
            Self::Video => true,
            Self::Detailed | Self::VideoFailed | Self::RecorderFailed => false,
        }
    }
}

/// What the guardian hands one Core generation, on its command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CoreRecording {
    /// The generation does not record.
    #[default]
    Off,
    /// It records.
    On {
        /// The recording's folder.
        folder: PathBuf,
        /// The guardian's count of the generations it started, from 1.
        generation: NonZeroU32,
        /// What it records and says.
        recorded: Recorded,
    },
}

/// Core's flag of what it records.
pub const RECORDING: &str = "--recording";
/// Core's and a reader's flag of the recording's folder.
pub const RECORDING_FOLDER: &str = "--recording-folder";
/// Core's and a reader's flag of the generation.
pub const RECORDING_GENERATION: &str = "--recording-generation";
/// A reader's flag of its launch's peer generation.
pub const RECORDING_PEER: &str = "--recording-peer";

/// Why a recording's arguments handed by another process were refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Malformed(pub String);

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Appends `flag` and its quoted `value` to `line`.
fn push(line: &mut OsString, flag: &str, value: &OsStr) {
    line.push(" ");
    line.push(flag);
    line.push(" ");
    line.push(quote(value));
}

/// Takes the value after `flag` in `args`, once.
fn set_once(
    slot: &mut Option<OsString>,
    flag: &str,
    value: Option<OsString>,
) -> Result<(), Malformed> {
    let value = value.ok_or_else(|| Malformed(format!("{flag} has no value")))?;
    if slot.replace(value).is_some() {
        return Err(Malformed(format!("{flag} is given twice")));
    }
    Ok(())
}

/// A positive number's value.
fn count<T: std::str::FromStr>(flag: &str, value: &OsStr) -> Result<T, Malformed> {
    value
        .to_str()
        .filter(|text| text.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| Malformed(format!("{flag} {} is no count from 1", value.display())))
}

/// The recording's values a child's command line holds.
#[derive(Default)]
struct Values {
    recording: Option<OsString>,
    folder: Option<OsString>,
    generation: Option<OsString>,
    peer: Option<OsString>,
}

impl Values {
    /// Takes the recording's flags out of `args`, giving the rest in order.
    fn take(args: Vec<OsString>) -> Result<(Self, Vec<OsString>), Malformed> {
        let mut values = Self::default();
        let mut rest = Vec::new();
        let mut args = args.into_iter();
        while let Some(argument) = args.next() {
            let slot = if argument == RECORDING {
                &mut values.recording
            } else if argument == RECORDING_FOLDER {
                &mut values.folder
            } else if argument == RECORDING_GENERATION {
                &mut values.generation
            } else if argument == RECORDING_PEER {
                &mut values.peer
            } else {
                rest.push(argument);
                continue;
            };
            let flag = argument.to_string_lossy().into_owned();
            set_once(slot, &flag, args.next())?;
        }
        Ok((values, rest))
    }
}

impl CoreRecording {
    /// The arguments it adds to Core's command line, each quoted, with a
    /// leading space; none when off.
    #[must_use]
    pub fn arguments(&self) -> OsString {
        let mut line = OsString::new();
        if let Self::On {
            folder,
            generation,
            recorded,
        } = self
        {
            push(&mut line, RECORDING, OsStr::new(recorded.name()));
            push(&mut line, RECORDING_FOLDER, folder.as_os_str());
            push(
                &mut line,
                RECORDING_GENERATION,
                OsStr::new(&generation.to_string()),
            );
        }
        line
    }

    /// Takes the recording's arguments out of Core's `args`, the three
    /// together or none, giving the rest.
    ///
    /// # Errors
    ///
    /// A partial or malformed set, which Core refuses as a start failure.
    pub fn take(args: Vec<OsString>) -> Result<(Self, Vec<OsString>), Malformed> {
        let (values, rest) = Values::take(args)?;
        let recording = match values {
            Values {
                recording: None,
                folder: None,
                generation: None,
                peer: None,
            } => Self::Off,
            Values {
                recording: Some(recorded),
                folder: Some(folder),
                generation: Some(generation),
                peer: None,
            } => Self::On {
                recorded: Recorded::parse(&recorded).ok_or_else(|| {
                    Malformed(format!("{RECORDING} {} is not known", recorded.display()))
                })?,
                folder: PathBuf::from(folder),
                generation: count(RECORDING_GENERATION, &generation)?,
            },
            Values { .. } => {
                return Err(Malformed(format!(
                    "Core takes {RECORDING}, {RECORDING_FOLDER} and {RECORDING_GENERATION} together, and no {RECORDING_PEER}"
                )));
            }
        };
        Ok((recording, rest))
    }
}

/// What Core's shell hands one reader on its command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ChildRecording {
    /// It does not record.
    #[default]
    Off,
    /// It records.
    On {
        /// The recording's folder.
        folder: PathBuf,
        /// Its Core generation.
        generation: NonZeroU32,
        /// Its launch's peer generation.
        peer: NonZeroU64,
    },
}

impl ChildRecording {
    /// The arguments it adds to a reader's command line, each quoted, with
    /// a leading space; none when off.
    #[must_use]
    pub fn arguments(&self) -> OsString {
        let mut line = OsString::new();
        if let Self::On {
            folder,
            generation,
            peer,
        } = self
        {
            push(&mut line, RECORDING_FOLDER, folder.as_os_str());
            push(
                &mut line,
                RECORDING_GENERATION,
                OsStr::new(&generation.to_string()),
            );
            push(&mut line, RECORDING_PEER, OsStr::new(&peer.to_string()));
        }
        line
    }

    /// Takes the recording's arguments out of a reader's `args`, the three
    /// together or none, giving the rest.
    ///
    /// # Errors
    ///
    /// A partial or malformed set, which ends the reader as a start
    /// failure.
    pub fn take(args: Vec<OsString>) -> Result<(Self, Vec<OsString>), Malformed> {
        let (values, rest) = Values::take(args)?;
        let recording = match values {
            Values {
                recording: None,
                folder: None,
                generation: None,
                peer: None,
            } => Self::Off,
            Values {
                recording: None,
                folder: Some(folder),
                generation: Some(generation),
                peer: Some(peer),
            } => Self::On {
                folder: PathBuf::from(folder),
                generation: count(RECORDING_GENERATION, &generation)?,
                peer: count(RECORDING_PEER, &peer)?,
            },
            Values { .. } => {
                return Err(Malformed(format!(
                    "a reader takes {RECORDING_FOLDER}, {RECORDING_GENERATION} and {RECORDING_PEER} together, and no {RECORDING}"
                )));
            }
        };
        Ok((recording, rest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_launch_takes_its_recording_and_leaves_the_rest() {
        let (record, rest) = Record::take(os(&[
            "--judge-steps",
            "--record",
            "video",
            "--record-folder",
            r"C:\r",
        ]))
        .unwrap();
        assert_eq!(
            record,
            Record::On {
                level: Level::Video,
                folder: PathBuf::from(r"C:\r")
            }
        );
        assert_eq!(rest, os(&["--judge-steps"]));
        assert_eq!(Record::take(os(&["--judge-steps"])).unwrap().0, Record::Off);
        let (relative, _) =
            Record::take(os(&["--record", "detailed", "--record-folder", "rel"])).unwrap();
        let Record::On { folder, .. } = relative else {
            panic!("on");
        };
        assert!(folder.is_absolute(), "{}", folder.display());
    }

    #[test]
    fn each_invalid_combination_is_refused_naming_its_flag() {
        for (args, named) in [
            (vec!["--record"], RECORD),
            (vec!["--record", "loud", "--record-folder", "x"], "loud"),
            (
                vec![
                    "--record",
                    "video",
                    "--record",
                    "video",
                    "--record-folder",
                    "x",
                ],
                "twice",
            ),
            (
                vec![
                    "--record",
                    "video",
                    "--record-folder",
                    "x",
                    "--record-folder",
                    "y",
                ],
                "twice",
            ),
            (vec!["--record-folder", "x"], RECORD_FOLDER),
            (vec!["--record", "video", "--record-folder"], RECORD_FOLDER),
            (vec!["--record", "video"], "no default folder"),
        ] {
            let refused = Record::take(os(&args)).unwrap_err();
            assert!(refused.0.contains(named), "{args:?}: {refused}");
        }
    }

    #[test]
    fn a_folder_is_checked_without_being_made() {
        let base =
            std::env::temp_dir().join(format!("verbatim-record-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let missing = base.join("new");
        check_folder(&missing).unwrap();
        assert!(!missing.exists());
        assert!(matches!(
            check_folder(&base.join("no").join("new")),
            Err(FolderRefused::NoParent(_))
        ));
        std::fs::create_dir(&missing).unwrap();
        check_folder(&missing).unwrap();
        std::fs::write(missing.join("x"), b"x").unwrap();
        assert!(matches!(
            check_folder(&missing),
            Err(FolderRefused::NotEmpty(_))
        ));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn core_and_reader_recordings_round_trip_and_refuse_a_partial_set() {
        let n = |n| NonZeroU32::new(n).unwrap();
        let core = CoreRecording::On {
            folder: PathBuf::from(r"C:\my rec\"),
            generation: n(2),
            recorded: Recorded::VideoFailed,
        };
        let line = core.arguments();
        assert_eq!(
            line,
            OsString::from(
                r#" --recording video-failed --recording-folder "C:\my rec\\" --recording-generation 2"#
            )
        );
        let parsed = os(&[
            "--recording",
            "video-failed",
            "--recording-folder",
            r"C:\my rec\",
            "--recording-generation",
            "2",
            "--extensions-off",
        ]);
        let (back, rest) = CoreRecording::take(parsed).unwrap();
        assert_eq!(back, core);
        assert_eq!(rest, os(&["--extensions-off"]));
        assert!(CoreRecording::take(os(&["--recording", "video"])).is_err());
        assert!(
            CoreRecording::take(os(&[
                "--recording",
                "video",
                "--recording-folder",
                "x",
                "--recording-generation",
                "0"
            ]))
            .is_err()
        );
        let child = ChildRecording::On {
            folder: PathBuf::from(r"C:\r"),
            generation: n(1),
            peer: NonZeroU64::new(7).unwrap(),
        };
        let parsed = os(&[
            "--pipe-in",
            "4",
            "--recording-folder",
            r"C:\r",
            "--recording-generation",
            "1",
            "--recording-peer",
            "7",
        ]);
        let (back, rest) = ChildRecording::take(parsed).unwrap();
        assert_eq!(back, child);
        assert_eq!(rest, os(&["--pipe-in", "4"]));
        assert!(ChildRecording::take(os(&["--recording-folder", "x"])).is_err());
        assert_eq!(
            ChildRecording::take(os(&[])).unwrap().0,
            ChildRecording::Off
        );
    }
}
