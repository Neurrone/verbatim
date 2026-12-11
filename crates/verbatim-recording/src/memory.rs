//! A recorder into memory, for the tests of a writer in another crate: a
//! writer that takes its recorder as `&'static Recorder` is handed this
//! one's, and the test reads back what it wrote through the loader, as a
//! recording's reader would.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::ids::LogId;
use crate::line::{
    Apartment, Header, Kind, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart,
    Windows,
};
use crate::load::{LoadError, Log, load_log};
use crate::recorder::{Appended, Recorder, Sink};
use crate::utf16::Utf16;

/// A recorder whose log is kept in memory, its clock counting one
/// microsecond a read.
pub struct Memory {
    /// The recorder, leaked so that a writer may hold it for the process's
    /// life, as it holds the installed one.
    pub recorder: &'static Recorder,
    id: LogId,
    bytes: Arc<Mutex<Vec<u8>>>,
}

/// The buffer a memory recorder appends to.
type Bytes = Arc<Mutex<Vec<u8>>>;

/// The sink: every line appended to one buffer.
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Sink for Buffer {
    fn append(&mut self, line: &[u8]) -> Appended {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(line);
        Appended::Written
    }

    fn append_last(&mut self, lines: &[u8]) -> Appended {
        self.append(lines)
    }

    fn abandon(&mut self) {}
}

impl Memory {
    /// A recorder of `id`'s log, started on the calling thread.
    ///
    /// # Errors
    ///
    /// The recorder could not start ([`Recorder::start`]).
    pub fn start(id: LogId) -> Result<Self, String> {
        let (recorder, bytes) = Self::recorder(id)?;
        Ok(Self {
            recorder: Box::leak(Box::new(recorder)),
            id,
            bytes,
        })
    }

    /// A recorder of `id`'s log, started on the calling thread and
    /// installed as the process's own, for a test of what reads the
    /// installed one, [`crate::recorder::quit`] and a panic's line, run as a
    /// test binary of its own since a process installs one recorder.
    ///
    /// # Errors
    ///
    /// The recorder could not start, or the process has one installed.
    pub fn install(id: LogId) -> Result<Self, String> {
        let (recorder, bytes) = Self::recorder(id)?;
        let recorder = crate::recorder::install(recorder).map_err(|(_, refused)| {
            drop(refused);
            "the process has a recorder installed".to_owned()
        })?;
        Ok(Self {
            recorder,
            id,
            bytes,
        })
    }

    /// The recorder and the buffer it appends to.
    fn recorder(id: LogId) -> Result<(Recorder, Bytes), String> {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let clock = AtomicU64::new(1);
        let header = Header {
            version: VERSION,
            commit: "memory".to_owned(),
            profile: Profile::Debug,
            windows: Windows {
                build: 1,
                revision: 0,
                display_version: Utf16::from("memory"),
                uia_core: Utf16::from("memory"),
            },
            frequency: NonZeroU64::MIN,
            offset: 0,
            video: VideoStart::None,
        };
        let recorder = Recorder::start(
            Box::new(Buffer(Arc::clone(&bytes))),
            id,
            &header,
            ProcessStart {
                pid: NonZeroU32::MIN,
                image: Utf16::from("memory.exe"),
                created: 1,
                start: crate::start::Start::Unreplayed,
            },
            ThreadStart {
                name: Some("test".to_owned()),
                role: ThreadRole::Named("test".to_owned()),
                apartment: Apartment::None,
            },
            Box::new(move || clock.fetch_add(1, Ordering::Relaxed)),
        )?;
        Ok((recorder, bytes))
    }

    /// The log written so far, read by the loader.
    ///
    /// # Errors
    ///
    /// The loader refused it.
    pub fn log(&self) -> Result<Log, LoadError> {
        let bytes = self
            .bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        load_log(self.id, &[(NonZeroU32::MIN, &bytes)])
    }

    /// The bytes written so far.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        self.bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// `text` loaded as this recorder's log, for a test that changes what
    /// was written to show the loader refusing it.
    ///
    /// # Errors
    ///
    /// The loader refused it.
    pub fn load_text(&self, text: &str) -> Result<Log, LoadError> {
        load_log(self.id, &[(NonZeroU32::MIN, text.as_bytes())])
    }

    /// The kinds of the log's lines after its process and thread lines,
    /// each with its content as written.
    ///
    /// # Errors
    ///
    /// The loader refused the log, or a line's content could not be
    /// written back as JSON.
    pub fn written(&self) -> Result<Vec<(&'static str, String)>, String> {
        let log = self.log().map_err(|error| format!("{error:?}"))?;
        log.lines
            .iter()
            .filter(|numbered| !matches!(numbered.line.kind, Kind::Process(_) | Kind::Thread(_)))
            .map(|numbered| {
                let kind = &numbered.line.kind;
                kind.content()
                    .map(|content| (kind.name(), content))
                    .map_err(|error| error.to_string())
            })
            .collect()
    }
}
