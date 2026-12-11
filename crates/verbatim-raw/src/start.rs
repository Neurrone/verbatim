//! What a process reads of its surroundings as it starts, once, before any
//! thread but its log's writer: its `Start`, held in its log's `process`
//! line, the first line after the header (`docs/design/recording.md`, "Inputs
//! that do not come through an API today"). Core's is its reads, raw, which
//! the live process and the replay parse alike; a reader's is what it
//! parsed of its command line, which holds handles only it can take.

use serde::{Deserialize, Serialize};

use crate::raw::Bytes;
use crate::utf16::Utf16;

/// What a process read at its start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Start {
    /// Core's.
    Core(CoreStart),
    /// The listener's, parsed from its command line.
    Listener {
        /// The processes Core ignores, by id.
        ignored: Vec<u32>,
    },
    /// An outpost's, parsed from its command line.
    Outpost {
        /// Whether its workers read by remote programs, not plain calls.
        remote_operations: bool,
    },
    /// A process no replay runs, such as the guardian, whose start is not
    /// read back.
    Unreplayed,
}

/// What Core read at its start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoreStart {
    /// Its command line, after its executable, each argument as its UTF-16
    /// code units.
    pub arguments: Vec<Utf16>,
    /// The folder its executable is in, beside which the readers and the
    /// settings file are.
    pub folder: Utf16,
    /// The settings file's read.
    pub settings: FileRead,
    /// Each environment variable it reads, in the order read, with its value
    /// or none when it is not set.
    pub variables: Vec<Variable>,
}

impl CoreStart {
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

/// A file's read: its bytes, or the read's error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FileRead {
    /// Its bytes.
    Bytes(Bytes),
    /// The Win32 error code Windows gave.
    Code(i32),
    /// The error's text, for an error with no code.
    Text(Utf16),
}

impl FileRead {
    /// The read `read` gave.
    #[must_use]
    pub fn of(read: &std::io::Result<Vec<u8>>) -> Self {
        match read {
            Ok(bytes) => Self::Bytes(Bytes(bytes.clone())),
            Err(error) => match error.raw_os_error() {
                Some(code) => Self::Code(code),
                None => Self::Text(Utf16::from(error.to_string().as_str())),
            },
        }
    }

    /// The read as `std` gives it, [`of`](Self::of)'s inverse.
    ///
    /// # Errors
    ///
    /// The read's error, as it was.
    pub fn read(&self) -> std::io::Result<Vec<u8>> {
        match self {
            Self::Bytes(Bytes(bytes)) => Ok(bytes.clone()),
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
        assert_eq!(FileRead::of(&bytes).read().expect("bytes"), vec![1, 2]);
        let missing = std::io::Error::from_raw_os_error(2);
        let read = FileRead::of(&Err(missing));
        assert_eq!(read, FileRead::Code(2));
        assert_eq!(read.read().expect_err("an error").raw_os_error(), Some(2));
        let text = FileRead::of(&Err(std::io::Error::other("odd")));
        assert_eq!(text.read().expect_err("an error").to_string(), "odd");
    }

    /// A variable not set reads as none, and one set as its value.
    #[test]
    fn a_variable_reads_as_it_was_read() {
        let start = CoreStart {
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
}
