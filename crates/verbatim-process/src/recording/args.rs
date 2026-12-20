//! How each process learns whether it records: a launch's `--record <level>` and `--record-folder
//! <path>`, parsed once into [`Record`]; what the guardian hands each Core
//! generation on its command line, [`CoreRecording`]; and what Core's
//! shell hands each reader on its own, [`ChildRecording`]: recorded, traced
//! into the section whose inherited handle `--trace` names, or neither.
//! Each is parsed from the process's own `args_os`, so a folder whose name
//! is not valid Unicode arrives whole.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};

use verbatim_win32::section::Section;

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

/// What the guardian hands one Core generation, on its command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CoreRecording {
    /// The generation neither records nor traces: its guardian could not
    /// make its section. The guardian's `for_next_core` also gives it for
    /// a run that does not record, before the guardian makes that section.
    #[default]
    Off,
    /// It traces into the section whose inherited handle this is.
    Traced {
        /// The handle's raw value.
        section: usize,
    },
    /// It records.
    On {
        /// The recording's folder.
        folder: PathBuf,
        /// What it records and says.
        recorded: Recorded,
    },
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

/// Takes the value after `flag` in `args`, once.
fn set_once(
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

/// The value of `--trace`: a handle's raw value, in decimal.
fn section_value(value: &OsStr) -> Result<usize, Refused> {
    value
        .to_str()
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| Refused(format!("{TRACE} {} is no handle", value.display())))
}

/// The raw value of `section`'s handle, which a child inherits.
fn raw_value(section: &Section) -> usize {
    use std::os::windows::io::AsRawHandle as _;
    section.handle().as_raw_handle().expose_provenance()
}

impl CoreRecording {
    /// A generation traced into `section`, which Core inherits.
    #[must_use]
    pub fn traced(section: &Section) -> Self {
        Self::Traced {
            section: raw_value(section),
        }
    }

    /// The arguments it adds to Core's command line, each quoted, with a
    /// leading space; none when off.
    #[must_use]
    pub fn arguments(&self) -> OsString {
        let mut line = OsString::new();
        match self {
            Self::On { folder, recorded } => {
                push(&mut line, RECORDING, OsStr::new(recorded.name()));
                push(&mut line, RECORDING_FOLDER, folder.as_os_str());
            }
            Self::Traced { section } => {
                push(&mut line, TRACE, OsStr::new(&section.to_string()));
            }
            Self::Off => {}
        }
        line
    }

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
                trace: None,
            } => Self::Off,
            Values {
                recording: None,
                folder: None,
                trace: Some(section),
            } => Self::Traced {
                section: section_value(&section)?,
            },
            Values {
                recording: Some(recorded),
                folder: Some(folder),
                trace: None,
            } => Self::On {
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
}

/// What Core's shell hands one reader on its command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ChildRecording {
    /// It neither records nor traces: Core does not trace, or could not
    /// make its section.
    #[default]
    Off,
    /// It traces into the section whose inherited handle this is.
    Traced {
        /// The handle's raw value.
        section: usize,
    },
    /// It records.
    On {
        /// The recording's folder.
        folder: PathBuf,
    },
}

impl ChildRecording {
    /// A reader traced into `section`, which it inherits.
    #[must_use]
    pub fn traced(section: &Section) -> Self {
        Self::Traced {
            section: raw_value(section),
        }
    }

    /// The arguments it adds to a reader's command line, each quoted, with
    /// a leading space; none when off.
    #[must_use]
    pub fn arguments(&self) -> OsString {
        let mut line = OsString::new();
        match self {
            Self::On { folder } => push(&mut line, RECORDING_FOLDER, folder.as_os_str()),
            Self::Traced { section } => push(&mut line, TRACE, OsStr::new(&section.to_string())),
            Self::Off => {}
        }
        line
    }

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
            } => Self::On {
                folder: PathBuf::from(folder),
            },
            Values {
                recording: None,
                folder: None,
                trace: Some(section),
            } => Self::Traced {
                section: section_value(&section)?,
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
        let core = CoreRecording::On {
            folder: PathBuf::from(r"C:\my rec\"),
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
        assert_eq!(back, core);
        assert_eq!(rest, os(&["--extensions-off"]));
        assert!(CoreRecording::take(os(&["--recording", "video"])).is_err());
        let traced = CoreRecording::Traced { section: 412 };
        assert_eq!(traced.arguments(), OsString::from(" --trace 412"));
        assert_eq!(
            CoreRecording::take(os(&["--trace", "412"])).unwrap().0,
            traced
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
        let child = ChildRecording::On {
            folder: PathBuf::from(r"C:\r"),
        };
        let parsed = os(&["--pipe-in", "4", "--recording-folder", r"C:\r"]);
        let (back, rest) = ChildRecording::take(parsed).unwrap();
        assert_eq!(back, child);
        assert_eq!(rest, os(&["--pipe-in", "4"]));
        assert!(ChildRecording::take(os(&["--recording-folder"])).is_err());
        let traced = ChildRecording::Traced { section: 7 };
        let (back, rest) = ChildRecording::take(os(&["--trace", "7", "--pipe-in", "4"])).unwrap();
        assert_eq!((back, rest), (traced.clone(), os(&["--pipe-in", "4"])));
        assert_eq!(traced.arguments(), OsString::from(" --trace 7"));
        let both = ChildRecording::take(os(&["--trace", "7", "--recording-folder", "r"]));
        assert!(both.unwrap_err().0.contains("not both"));
        assert_eq!(
            ChildRecording::take(os(&[])).unwrap().0,
            ChildRecording::Off
        );
    }
}
