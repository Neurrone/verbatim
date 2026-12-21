//! Whether a recording's folder is sealed, read once: each thing done with
//! a folder takes the state it is for, so that none reads the logs of a
//! sealed one, some of which may be deleted, or seals it twice.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use verbatim_recording::load::Entry;
use verbatim_recording::video::{Video, load_video};

use crate::{DATABASE, VideoReadError, read};

/// A recording's folder, by whether it is sealed.
#[derive(Debug)]
pub enum FolderState {
    /// It holds no database: its logs are the recording.
    Unsealed(Unsealed),
    /// It holds its database, named only once whole: the database is the
    /// recording, whatever is left of the files it was sealed from.
    Sealed(SealedFolder),
}

impl FolderState {
    /// The state of `folder`, which only the holder of its token
    /// (`verbatim_win32::token`) may act on.
    ///
    /// # Errors
    ///
    /// Whether it holds a database cannot be read.
    pub fn of(folder: &Path) -> io::Result<Self> {
        let folder = folder.to_owned();
        Ok(if fs::exists(folder.join(DATABASE))? {
            Self::Sealed(SealedFolder(folder))
        } else {
            Self::Unsealed(Unsealed(folder))
        })
    }

    /// Its video's lines ([`Unsealed::video`], [`SealedFolder::video`]).
    ///
    /// # Errors
    ///
    /// The database or `video.jsonl` holds the lines and cannot be read.
    pub fn video(&self) -> Result<Option<Video>, VideoReadError> {
        match self {
            Self::Unsealed(folder) => folder.video(),
            Self::Sealed(folder) => folder.video(),
        }
    }
}

/// A folder that is not sealed ([`FolderState::of`]).
#[derive(Debug)]
pub struct Unsealed(PathBuf);

impl Unsealed {
    /// The folder.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Its video's lines, from `video.jsonl`; none for a recording with no
    /// video.
    ///
    /// # Errors
    ///
    /// The file cannot be read.
    pub fn video(&self) -> Result<Option<Video>, VideoReadError> {
        match fs::read(self.0.join("video.jsonl")) {
            Ok(bytes) => load_video(&bytes).map(Some).map_err(VideoReadError::Line),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(VideoReadError::File(error)),
        }
    }
}

/// A sealed folder ([`FolderState::of`], [`Unsealed::seal`]).
#[derive(Debug)]
#[must_use = "the files its database holds are deleted by `delete_sealed`"]
pub struct SealedFolder(PathBuf);

impl SealedFolder {
    /// `folder`, whose database was just named.
    pub(crate) const fn new(folder: PathBuf) -> Self {
        Self(folder)
    }

    /// The folder.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Its database's path.
    #[must_use]
    pub fn database(&self) -> PathBuf {
        self.0.join(DATABASE)
    }

    /// Its video's lines, from the database; none for a recording with no
    /// video.
    ///
    /// # Errors
    ///
    /// The database cannot be read.
    pub fn video(&self) -> Result<Option<Video>, VideoReadError> {
        read::video(&self.database()).map_err(VideoReadError::Database)
    }

    /// Deletes the files the database holds ([`Entry::is_sealed`]): all of
    /// them after a seal, and what is left of them after one that ended as
    /// it deleted. What could not be deleted, each with why; a file that
    /// stays takes nothing from the recording.
    #[must_use]
    pub fn delete_sealed(&self) -> Vec<(PathBuf, io::Error)> {
        let entries: Vec<_> = match fs::read_dir(&self.0) {
            Ok(entries) => entries.collect(),
            Err(error) => return vec![(self.0.clone(), error)],
        };
        let mut left = Vec::new();
        for entry in entries {
            let path = match entry {
                Ok(entry) => entry.path(),
                Err(error) => {
                    left.push((self.0.clone(), error));
                    continue;
                }
            };
            let name = path.file_name().and_then(|name| name.to_str());
            let Some(entry) = name.and_then(Entry::parse).filter(Entry::is_sealed) else {
                continue;
            };
            let deleted = match entry {
                Entry::Store => fs::remove_dir_all(&path),
                Entry::Segment(_) | Entry::Extra(_) | Entry::Named(_) => fs::remove_file(&path),
            };
            if let Err(error) = deleted {
                left.push((path, error));
            }
        }
        left
    }
}
