//! What a process reads of its surroundings as it starts, once, before any
//! thread but its log's writer: its `Start`, held in its log's `process`
//! line, the first line after the header. Core's is its reads, raw, which
//! the live process and the replay parse alike; a reader's is what it
//! parsed of its command line, which holds handles only it can take.
//!
//! A file's bytes in it are a blob, of the type `C`: the
//! bytes in the live process, their hash in the line, and the bytes the
//! store gave back in a replay.

use serde::{Deserialize, Serialize};

use crate::blob::Hash;
use crate::utf16::Utf16;

/// What a process read at its start, its files' bytes as `C`.
///
/// A field that a reader's start gains later takes `#[serde(default)]`, its default
/// what a reader did before there was one, so that a recording made without it still
/// replays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Start<C = Hash> {
    /// Core's.
    Core(CoreStart<C>),
    /// The listener's, parsed from its command line.
    Listener {
        /// The processes Core ignores, by id.
        ignored: Vec<verbatim_model::Pid>,
        /// Whether Core launched it to leave its crashes to Windows, which
        /// writes their dumps. For debugging alone: Windows is told of it as
        /// the process starts, by code no replay runs.
        windows_crash_dumps: bool,
    },
    /// An outpost's, parsed from its command line.
    Outpost {
        /// Whether its workers read by remote programs, not plain calls.
        remote_operations: bool,
        /// As the listener's.
        windows_crash_dumps: bool,
    },
    /// A process no replay runs, such as the guardian, whose start is not
    /// read back.
    Unreplayed,
}

impl<C> Start<C> {
    /// The start with each file's bytes made by `blob`, or `blob`'s error.
    ///
    /// # Errors
    ///
    /// `blob`'s error.
    pub fn try_map<D, E>(self, blob: impl FnOnce(C) -> Result<D, E>) -> Result<Start<D>, E> {
        Ok(match self {
            Self::Core(core) => Start::Core(CoreStart {
                arguments: core.arguments,
                folder: core.folder,
                settings: core.settings.try_map(blob)?,
                variables: core.variables,
            }),
            Self::Listener {
                ignored,
                windows_crash_dumps,
            } => Start::Listener {
                ignored,
                windows_crash_dumps,
            },
            Self::Outpost {
                remote_operations,
                windows_crash_dumps,
            } => Start::Outpost {
                remote_operations,
                windows_crash_dumps,
            },
            Self::Unreplayed => Start::Unreplayed,
        })
    }
}

impl Start {
    /// The blobs it names.
    #[must_use]
    pub fn blobs(&self) -> Vec<Hash> {
        match self {
            Self::Core(CoreStart {
                settings: FileRead::Blob(hash),
                ..
            }) => vec![*hash],
            Self::Core(_) | Self::Listener { .. } | Self::Outpost { .. } | Self::Unreplayed => {
                Vec::new()
            }
        }
    }
}

/// What Core read at its start, the settings file's bytes as `C`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoreStart<C = Hash> {
    /// Its command line, after its executable, each argument as its UTF-16
    /// code units.
    pub arguments: Vec<Utf16>,
    /// The folder its executable is in, beside which the readers and the
    /// settings file are.
    pub folder: Utf16,
    /// The settings file's read.
    pub settings: FileRead<C>,
    /// Each environment variable it reads, in the order read, with its value
    /// or none when it is not set.
    pub variables: Vec<Variable>,
}

impl<C> CoreStart<C> {
    /// The value of the variable `name`, as read: none when it is not set or
    /// was not read.
    #[must_use]
    pub fn variable(&self, name: &str) -> Option<&Utf16> {
        let read = self.variables.iter().find(|variable| variable.name == name);
        read.and_then(|variable| variable.value.as_ref())
    }
}

/// An environment variable as read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variable {
    /// Its name.
    pub name: String,
    /// Its value, none when it is not set.
    pub value: Option<Utf16>,
}

/// A file's read: its bytes, a blob of the type `C`, or the read's error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FileRead<C = Hash> {
    /// Its bytes.
    Blob(C),
    /// The Win32 error code Windows gave.
    Code(i32),
    /// The error's text, for an error with no code.
    Text(Utf16),
}

impl FileRead<Vec<u8>> {
    /// The read `read` gave.
    #[must_use]
    pub fn of(read: std::io::Result<Vec<u8>>) -> Self {
        match read {
            Ok(bytes) => Self::Blob(bytes),
            Err(error) => match error.raw_os_error() {
                Some(code) => Self::Code(code),
                None => Self::Text(Utf16::from(error.to_string().as_str())),
            },
        }
    }
}

impl<C> FileRead<C> {
    /// The read with its bytes made by `blob`, or `blob`'s error.
    ///
    /// # Errors
    ///
    /// `blob`'s error.
    pub fn try_map<D, E>(self, blob: impl FnOnce(C) -> Result<D, E>) -> Result<FileRead<D>, E> {
        Ok(match self {
            Self::Blob(bytes) => FileRead::Blob(blob(bytes)?),
            Self::Code(code) => FileRead::Code(code),
            Self::Text(text) => FileRead::Text(text),
        })
    }
}

impl<C> FileRead<C> {
    /// Whether there is no such file: Windows found no file of that name, or
    /// no folder on the way to it. The one judge of a missing file, so that
    /// looking for a file is a read, which a recording holds with its answer.
    #[must_use]
    pub const fn is_missing(&self) -> bool {
        matches!(self, Self::Code(2 | 3))
    }
}

impl<C: AsRef<[u8]>> FileRead<C> {
    /// The read as `std` gives it, [`of`](FileRead::of)'s inverse.
    ///
    /// # Errors
    ///
    /// The read's error, as it was.
    pub fn read(&self) -> std::io::Result<Vec<u8>> {
        match self {
            Self::Blob(bytes) => Ok(bytes.as_ref().to_vec()),
            Self::Code(code) => Err(std::io::Error::from_raw_os_error(*code)),
            Self::Text(text) => Err(std::io::Error::other(text.lossy())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A read is written as it was and read back as the same read.
    #[test]
    fn a_file_read_reads_back_as_it_was() {
        let bytes: std::io::Result<Vec<u8>> = Ok(vec![1, 2]);
        assert_eq!(FileRead::of(bytes).read().expect("bytes"), vec![1, 2]);
        let missing = std::io::Error::from_raw_os_error(2);
        let read = FileRead::of(Err(missing));
        assert_eq!(read, FileRead::Code(2));
        assert_eq!(read.read().expect_err("an error").raw_os_error(), Some(2));
        let text = FileRead::of(Err(std::io::Error::other("odd")));
        assert_eq!(text.read().expect_err("an error").to_string(), "odd");
    }

    /// A variable not set reads as none, and one set as its value.
    #[test]
    fn a_variable_reads_as_it_was_read() {
        let start: CoreStart = CoreStart {
            arguments: Vec::new(),
            folder: Utf16::from("C:\\v"),
            settings: FileRead::Code(2),
            variables: vec![
                Variable {
                    name: "A".to_owned(),
                    value: Some(Utf16::from("1")),
                },
                Variable {
                    name: "B".to_owned(),
                    value: None,
                },
            ],
        };
        assert_eq!(start.variable("A"), Some(&Utf16::from("1")));
        assert_eq!(start.variable("B"), None);
        assert_eq!(start.variable("C"), None);
    }

    /// Core's start made with `settings` read.
    fn core<C>(settings: FileRead<C>) -> Start<C> {
        Start::Core(CoreStart {
            arguments: vec![Utf16::from("--x")],
            folder: Utf16::from("C:\\v"),
            settings,
            variables: Vec::new(),
        })
    }

    /// Only Core's settings file read whole is a blob: its bytes are made
    /// by the function, and a read that failed, a reader's start and a
    /// start no replay runs are kept as they were. The function's error is
    /// the start's.
    #[test]
    fn a_starts_one_blob_is_its_settings_file() {
        let hash = Hash::new([7; 32]);
        let named = core(FileRead::Blob(hash));
        assert_eq!(named.blobs(), [hash]);
        let read = named.try_map(|hash: Hash| Ok::<_, ()>(vec![hash.to_string().len()]));
        assert_eq!(read, Ok(core(FileRead::Blob(vec![64]))));
        let refused = core(FileRead::Blob(hash)).try_map(|_| Err::<u8, _>("no blob"));
        assert_eq!(refused, Err("no blob"));
        let others = [
            core(FileRead::Code(2)),
            core(FileRead::Text(Utf16::from("odd"))),
            Start::Listener {
                ignored: vec![verbatim_model::Pid::of::<4>()],
                windows_crash_dumps: true,
            },
            Start::Outpost {
                remote_operations: true,
                windows_crash_dumps: false,
            },
            Start::Unreplayed,
        ];
        for start in others {
            assert_eq!(start.blobs(), []);
            let unmapped = |_: Hash| -> Result<u8, ()> { panic!("no blob to map") };
            let mapped = start.clone().try_map(unmapped).expect("no blob");
            let back = mapped.try_map(|_: u8| -> Result<Hash, ()> { panic!("no blob") });
            assert_eq!(back, Ok(start));
        }
    }
}
