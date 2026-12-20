//! How each process learns whether it records: a launch's `--record <level>` and `--record-folder
//! <path>`, parsed once into [`Record`]; what the guardian hands each Core
//! generation on its command line, [`CoreRecording`], from whether the
//! generation records, [`GenerationRecording`]; and where a process's lines
//! go, [`Recording`], which Core's shell hands each reader on its line:
//! recorded, traced into the section whose inherited handle `--trace`
//! names, or neither. Each holds a section as its parent writes it,
//! [`SectionValue`], or as the process's parse reads it,
//! [`InheritedSection`], which only that parse makes.
//! Each is parsed from the process's own `args_os`, so a folder whose name
//! is not valid Unicode arrives whole.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};

use super::trace::{InheritedSection, SectionValue};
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
    pub fn take(args: Vec<OsString>) -> Result<(Self, Vec<OsString>), Refused> {
        let mut level = None;
        let mut folder: Option<PathBuf> = None;
        let mut rest = Vec::new();
        let mut args = args.into_iter();
        while let Some(argument) = args.next() {
            if argument == RECORD {
                let value = args
                    .next()
                    .ok_or_else(|| Refused(format!("{RECORD} needs a level: detailed or video")))?;
                let parsed = Level::parse(&value).ok_or_else(|| {
                    Refused(format!(
                        "{RECORD} {} is no level: detailed or video",
                        value.display()
                    ))
                })?;
                if level.replace(parsed).is_some() {
                    return Err(Refused(format!("{RECORD} is given twice")));
                }
            } else if argument == RECORD_FOLDER {
                let value = args
                    .next()
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| Refused(format!("{RECORD_FOLDER} needs a folder")))?;
                let absolute = std::path::absolute(&value).map_err(|error| {
                    Refused(format!(
                        "{RECORD_FOLDER} {} cannot be made absolute: {error}",
                        value.display()
                    ))
                })?;
                if folder.replace(absolute).is_some() {
                    return Err(Refused(format!("{RECORD_FOLDER} is given twice")));
                }
            } else {
                rest.push(argument);
            }
        }
        let record = match (level, folder) {
            (None, None) => Self::Off,
            (Some(level), Some(folder)) => Self::On { level, folder },
            (Some(_), None) => {
                return Err(Refused(format!(
                    "{RECORD} needs {RECORD_FOLDER}: there is no default folder"
                )));
            }
            (None, Some(_)) => {
                return Err(Refused(format!("{RECORD_FOLDER} needs {RECORD}")));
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

/// What a recording generation records and says at its start.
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

/// Whether one Core generation records, as the guardian decides it at the
/// generation's start, before it makes any section, and as Core's shell
/// keeps it for its readers' launches and its announcement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenerationRecording {
    /// It records.
    Records {
        /// The recording's folder.
        folder: PathBuf,
        /// What it records and says.
        recorded: Recorded,
    },
    /// The run does not record: each process traces into a section its
    /// parent makes.
    DoesNotRecord,
}

/// What the guardian hands one Core generation, on its command line: a
/// [`SectionValue`] as the guardian writes it, an [`InheritedSection`] as
/// Core's parse reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoreRecording<S> {
    /// It records.
    Records {
        /// The recording's folder.
        folder: PathBuf,
        /// What it records and says.
        recorded: Recorded,
    },
    /// The run does not record.
    DoesNotRecord {
        /// The section Core traces into; none when its guardian could not
        /// make it, and Core then runs untraced.
        section: Option<S>,
    },
}

/// Where a reader's lines go, as Core's shell hands it on the reader's
/// line, and where any process's go, as its recorder's start takes it: a
/// [`SectionValue`] as the parent writes it, an [`InheritedSection`] as
/// the process's parse reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recording<S> {
    /// Into segment files in the recording's folder.
    Recorded {
        /// The recording's folder.
        folder: PathBuf,
    },
    /// Into its ring, in the section it inherited.
    Traced {
        /// The section.
        section: S,
    },
    /// Nowhere: the run does not record and its section could not be
    /// made.
    Off,
}

/// Core's flag of what it records.
pub const RECORDING: &str = "--recording";
/// Core's and a reader's flag of the recording's folder.
pub const RECORDING_FOLDER: &str = "--recording-folder";
/// Core's and a reader's flag of its trace's section: the raw value of the
/// handle it inherited.
pub const TRACE: &str = "--trace";

/// Why recording arguments were refused, naming the flag: a launch's,
/// given by a user, or those another process handed on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused(pub String);

impl fmt::Display for Refused {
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

/// Takes `value`, the one after `flag` on a line, into `slot`, once.
///
/// # Errors
///
/// No value, or `flag` given twice.
pub fn set_once(
    slot: &mut Option<OsString>,
    flag: &str,
    value: Option<OsString>,
) -> Result<(), Refused> {
    let value = value.ok_or_else(|| Refused(format!("{flag} has no value")))?;
    if slot.replace(value).is_some() {
        return Err(Refused(format!("{flag} is given twice")));
    }
    Ok(())
}

/// The recording's values a child's command line holds.
#[derive(Default)]
struct Values {
    recording: Option<OsString>,
    folder: Option<OsString>,
    trace: Option<OsString>,
}

impl Values {
    /// Takes the recording's flags out of `args`, giving the rest in order.
    fn take(args: Vec<OsString>) -> Result<(Self, Vec<OsString>), Refused> {
        let mut values = Self::default();
        let mut rest = Vec::new();
        let mut args = args.into_iter();
        while let Some(argument) = args.next() {
            let slot = if argument == RECORDING {
                &mut values.recording
            } else if argument == RECORDING_FOLDER {
                &mut values.folder
            } else if argument == TRACE {
                &mut values.trace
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

/// The section `--trace`'s value names: a handle's raw value, in decimal.
fn inherited(value: &OsStr) -> Result<InheritedSection, Refused> {
    value
        .to_str()
        .and_then(|value| value.parse().ok())
        .map(InheritedSection::named)
        .ok_or_else(|| Refused(format!("{TRACE} {} is no handle", value.display())))
}

impl CoreRecording<SectionValue> {
    /// The arguments it adds to Core's command line, each quoted, with a
    /// leading space; none in a run that does not record whose section
    /// could not be made.
    #[must_use]
    pub fn arguments(&self) -> OsString {
        let mut line = OsString::new();
        match self {
            Self::Records { folder, recorded } => {
                push(&mut line, RECORDING, OsStr::new(recorded.name()));
                push(&mut line, RECORDING_FOLDER, folder.as_os_str());
            }
            Self::DoesNotRecord {
                section: Some(section),
            } => push(&mut line, TRACE, OsStr::new(&section.text())),
            Self::DoesNotRecord { section: None } => {}
        }
        line
    }
}

impl CoreRecording<InheritedSection> {
    /// Takes the recording's arguments out of Core's `args`: the
    /// recording's two together, `--trace` alone, or none, giving the rest.
    ///
    /// # Errors
    ///
    /// A partial or malformed set, which Core refuses as a start failure.
    pub fn take(args: Vec<OsString>) -> Result<(Self, Vec<OsString>), Refused> {
        let (values, rest) = Values::take(args)?;
        let recording = match values {
            Values {
                recording: None,
                folder: None,
                trace,
            } => Self::DoesNotRecord {
                section: trace.as_deref().map(inherited).transpose()?,
            },
            Values {
                recording: Some(recorded),
                folder: Some(folder),
                trace: None,
            } => Self::Records {
                recorded: Recorded::parse(&recorded).ok_or_else(|| {
                    Refused(format!("{RECORDING} {} is not known", recorded.display()))
                })?,
                folder: PathBuf::from(folder),
            },
            Values { .. } => {
                return Err(Refused(format!(
                    "Core takes {RECORDING} and {RECORDING_FOLDER} together, or {TRACE} alone"
                )));
            }
        };
        Ok((recording, rest))
    }

    /// Whether the generation records, which Core's shell keeps, and where
    /// Core's own lines go.
    #[must_use]
    pub fn split(self) -> (GenerationRecording, Recording<InheritedSection>) {
        match self {
            Self::Records { folder, recorded } => (
                GenerationRecording::Records {
                    folder: folder.clone(),
                    recorded,
                },
                Recording::Recorded { folder },
            ),
            Self::DoesNotRecord { section } => (
                GenerationRecording::DoesNotRecord,
                section.map_or(Recording::Off, |section| Recording::Traced { section }),
            ),
        }
    }
}

impl Recording<SectionValue> {
    /// The arguments it adds to a reader's command line, each quoted, with
    /// a leading space; none when off.
    #[must_use]
    pub fn arguments(&self) -> OsString {
        let mut line = OsString::new();
        match self {
            Self::Recorded { folder } => push(&mut line, RECORDING_FOLDER, folder.as_os_str()),
            Self::Traced { section } => push(&mut line, TRACE, OsStr::new(&section.text())),
            Self::Off => {}
        }
        line
    }
}

impl Recording<InheritedSection> {
    /// Takes the recording's arguments out of a reader's `args`, giving the rest.
    ///
    /// # Errors
    ///
    /// A malformed one, or Core's own, which ends the reader as a start
    /// failure.
    pub fn take(args: Vec<OsString>) -> Result<(Self, Vec<OsString>), Refused> {
        let (values, rest) = Values::take(args)?;
        let recording = match values {
            Values {
                recording: None,
                folder: None,
                trace: None,
            } => Self::Off,
            Values {
                recording: None,
                folder: Some(folder),
                trace: None,
            } => Self::Recorded {
                folder: PathBuf::from(folder),
            },
            Values {
                recording: None,
                folder: None,
                trace: Some(section),
            } => Self::Traced {
                section: inherited(&section)?,
            },
            Values {
                recording: Some(_), ..
            } => {
                return Err(Refused(format!("a reader takes no {RECORDING}")));
            }
            Values {
                folder: Some(_),
                trace: Some(_),
                ..
            } => {
                return Err(Refused(format!(
                    "a reader takes {RECORDING_FOLDER} or {TRACE}, not both"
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
            "--unknown",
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
        assert_eq!(rest, os(&["--unknown"]));
        assert_eq!(Record::take(os(&["--unknown"])).unwrap().0, Record::Off);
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
        let folder = PathBuf::from(r"C:\my rec\");
        let core = CoreRecording::<SectionValue>::Records {
            folder: folder.clone(),
            recorded: Recorded::VideoFailed,
        };
        let line = core.arguments();
        assert_eq!(
            line,
            OsString::from(r#" --recording video-failed --recording-folder "C:\my rec\\""#)
        );
        let parsed = os(&[
            "--recording",
            "video-failed",
            "--recording-folder",
            r"C:\my rec\",
            "--extensions-off",
        ]);
        let (back, rest) = CoreRecording::take(parsed).unwrap();
        assert_eq!(
            back,
            CoreRecording::Records {
                folder,
                recorded: Recorded::VideoFailed
            }
        );
        assert_eq!(rest, os(&["--extensions-off"]));
        assert!(CoreRecording::take(os(&["--recording", "video"])).is_err());
        let (traced, _) = CoreRecording::take(os(&["--trace", "412"])).unwrap();
        assert_eq!(
            traced,
            CoreRecording::DoesNotRecord {
                section: Some(InheritedSection::named(412))
            }
        );
        let (run, own) = traced.split();
        assert_eq!(run, GenerationRecording::DoesNotRecord);
        assert_eq!(
            own,
            Recording::Traced {
                section: InheritedSection::named(412)
            }
        );
        // A run that does not record, whose section could not be made,
        // still says so apart from one that records.
        let (untraced, _) = CoreRecording::take(os(&[])).unwrap();
        assert_eq!(untraced, CoreRecording::DoesNotRecord { section: None });
        assert_eq!(
            untraced.split(),
            (GenerationRecording::DoesNotRecord, Recording::Off)
        );
        assert_eq!(
            CoreRecording::<SectionValue>::DoesNotRecord {
                section: Some(SectionValue::raw(412))
            }
            .arguments(),
            OsString::from(" --trace 412")
        );
        assert_eq!(
            CoreRecording::<SectionValue>::DoesNotRecord { section: None }.arguments(),
            OsString::new()
        );
        for refused in [
            &["--trace", "x"][..],
            &["--trace"],
            &["--trace", "4", "--trace", "4"],
            &[
                "--trace",
                "4",
                "--recording",
                "video",
                "--recording-folder",
                "r",
            ],
        ] {
            assert!(CoreRecording::take(os(refused)).is_err(), "{refused:?}");
        }
        let parsed = os(&["--pipe-in", "4", "--recording-folder", r"C:\r"]);
        let (back, rest) = Recording::take(parsed).unwrap();
        assert_eq!(
            back,
            Recording::Recorded {
                folder: PathBuf::from(r"C:\r")
            }
        );
        assert_eq!(rest, os(&["--pipe-in", "4"]));
        assert!(Recording::take(os(&["--recording-folder"])).is_err());
        let (back, rest) = Recording::take(os(&["--trace", "7", "--pipe-in", "4"])).unwrap();
        assert_eq!(
            (back, rest),
            (
                Recording::Traced {
                    section: InheritedSection::named(7)
                },
                os(&["--pipe-in", "4"])
            )
        );
        assert_eq!(
            Recording::Traced {
                section: SectionValue::raw(7)
            }
            .arguments(),
            OsString::from(" --trace 7")
        );
        let both = Recording::take(os(&["--trace", "7", "--recording-folder", "r"]));
        assert!(both.unwrap_err().0.contains("not both"));
        assert_eq!(Recording::take(os(&[])).unwrap().0, Recording::Off);
    }
}
