//! Files and folders on the agent's machine, its events and its
//! performance counter.

use std::io;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use verbatim_agent::protocol::{EventOutcome, Frame, ReplyPayload, Request};

use super::{AgentClient, micros, unexpected};

impl AgentClient {
    /// Waits up to `timeout`, on changes in its folder, for `path` to exist.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn wait_for_file(&mut self, path: &str, timeout: Duration) -> io::Result<bool> {
        match self.request_waiting(
            Request::WaitForFile {
                path: path.to_owned(),
                timeout_us: micros(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::FileExists { exists },
                ..
            } => Ok(exists),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForFile", &other))
            }
        }
    }

    /// Waits up to `timeout`, on changes in its folder, for the contents of
    /// `path` to be others than `than`, none for no file, and returns what
    /// they are then: `than` where the time ran out.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the file cannot be read.
    pub fn wait_for_other_contents(
        &mut self,
        path: &str,
        than: Option<&[u8]>,
        timeout: Duration,
    ) -> io::Result<Option<Vec<u8>>> {
        match self.request_waiting(
            Request::WaitForOtherContents {
                path: path.to_owned(),
                than_base64: than.map(|than| STANDARD.encode(than)),
                timeout_us: micros(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::ContentsNow { data_base64 },
                ..
            } => data_base64
                .map(|data| STANDARD.decode(data).map_err(io::Error::other))
                .transpose(),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForOtherContents", &other))
            }
        }
    }

    /// Creates the named event `name`, not yet set, for a process launched
    /// later to set.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn create_event(&mut self, name: &str) -> io::Result<()> {
        match self.request(Request::CreateEvent {
            name: name.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::EventCreated,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("CreateEvent", &other))
            }
        }
    }

    /// Waits up to `timeout` for the event `name` to be set, or `pid` to
    /// exit first.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn wait_for_event(
        &mut self,
        name: &str,
        pid: u32,
        timeout: Duration,
    ) -> io::Result<EventOutcome> {
        match self.request_waiting(
            Request::WaitForEvent {
                name: name.to_owned(),
                pid,
                timeout_us: micros(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::EventWait(outcome),
                ..
            } => Ok(outcome),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForEvent", &other))
            }
        }
    }

    /// Writes a small file on the agent's machine, creating or replacing it.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn write_file(&mut self, path: &str, contents: &[u8]) -> io::Result<()> {
        match self.request(Request::WriteFile {
            path: path.to_owned(),
            data_base64: STANDARD.encode(contents),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FileWritten,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WriteFile", &other))
            }
        }
    }

    /// Adds `contents` to the end of a small file on the agent's machine,
    /// creating the file but no folder.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, as when the folder does not
    /// exist.
    pub fn append_file(&mut self, path: &str, contents: &[u8]) -> io::Result<()> {
        match self.request(Request::AppendFile {
            path: path.to_owned(),
            data_base64: STANDARD.encode(contents),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FileWritten,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("AppendFile", &other))
            }
        }
    }

    /// The performance counter of the agent's machine, raw.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn read_counter(&mut self) -> io::Result<i64> {
        match self.request(Request::ReadCounter)? {
            Frame::Reply {
                payload: ReplyPayload::Counter { count },
                ..
            } => Ok(count),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ReadCounter", &other))
            }
        }
    }

    /// Deletes a file on the agent's machine; one already gone is not an error.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn delete_file(&mut self, path: &str) -> io::Result<()> {
        match self.request(Request::DeleteFile {
            path: path.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FileDeleted,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("DeleteFile", &other))
            }
        }
    }

    /// Reads a small file's contents from the agent's machine.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the reply is not valid
    /// base64.
    pub fn read_file(&mut self, path: &str) -> io::Result<Vec<u8>> {
        match self.request(Request::ReadFile {
            path: path.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FileContents { data_base64 },
                ..
            } => STANDARD.decode(data_base64).map_err(io::Error::other),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ReadFile", &other))
            }
        }
    }

    /// Reads a file on the agent's machine of any size, in chunks, into `to` on this machine;
    /// `to` appears only once the whole file has been copied.
    ///
    /// # Errors
    ///
    /// Returns an error if a request fails, a reply is not valid base64, or
    /// `to` cannot be written.
    pub fn copy_file(&mut self, path: &str, to: &std::path::Path) -> io::Result<()> {
        // Written beside `to` and renamed once complete, so a failed copy
        // never leaves a partial file under the final name.
        let mut partial = to.as_os_str().to_owned();
        partial.push(".part");
        let partial = std::path::PathBuf::from(partial);
        self.copy_into(path, &mut std::fs::File::create(&partial)?)?;
        std::fs::rename(&partial, to)
    }

    /// The whole of a file on the agent's machine, of any size, read in
    /// chunks as [`AgentClient::copy_file`] reads it.
    ///
    /// # Errors
    ///
    /// Returns an error if a request fails or the file cannot be read.
    pub fn read_whole_file(&mut self, path: &str) -> io::Result<Vec<u8>> {
        let mut contents = Vec::new();
        self.copy_into(path, &mut contents)?;
        Ok(contents)
    }

    fn copy_into(&mut self, path: &str, out: &mut impl io::Write) -> io::Result<()> {
        let mut offset = 0u64;
        loop {
            let chunk = match self.request(Request::ReadFileChunk {
                path: path.to_owned(),
                offset,
            })? {
                Frame::Reply {
                    payload: ReplyPayload::FileContents { data_base64 },
                    ..
                } => STANDARD.decode(data_base64).map_err(io::Error::other)?,
                other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                    return Err(unexpected("ReadFileChunk", &other));
                }
            };
            if chunk.is_empty() {
                return Ok(());
            }
            out.write_all(&chunk)?;
            offset += chunk.len() as u64;
        }
    }

    /// Lists the names of the files directly inside a directory on the agent's machine.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the directory cannot be
    /// read.
    pub fn list_files(&mut self, path: &str) -> io::Result<Vec<String>> {
        match self.request(Request::ListFiles {
            path: path.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FileNames { names },
                ..
            } => Ok(names),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ListFiles", &other))
            }
        }
    }

    /// Lists the names of the folders directly inside `path` on the agent's machine.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn list_folders(&mut self, path: &str) -> io::Result<Vec<String>> {
        match self.request(Request::ListFolders {
            path: path.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FileNames { names },
                ..
            } => Ok(names),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ListFolders", &other))
            }
        }
    }

    /// Deletes a folder and everything in it on the agent's machine; one already gone
    /// is not an error.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, for example because a process
    /// still has the folder open.
    pub fn delete_folder(&mut self, path: &str) -> io::Result<()> {
        match self.request(Request::DeleteFolder {
            path: path.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FolderDeleted,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("DeleteFolder", &other))
            }
        }
    }
}
