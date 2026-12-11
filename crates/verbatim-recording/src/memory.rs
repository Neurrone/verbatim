//! A recorder into memory, for the tests of a writer in another crate: a
//! writer that takes its recorder as `&'static Recorder` is handed this
//! one's, and the test reads back what it wrote through the loader, as a
//! recording's reader would.

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::blob::Hash;
use crate::ids::LogId;
use crate::line::{
    Apartment, Header, Kind, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart,
    Windows,
};
use crate::load::{LoadError, Log, TypedLines, load_log};
use crate::recorder::{Appended, InputLines, Recorder, Sink, Store};
use crate::utf16::Utf16;

/// A recorder whose log is kept in memory, its clock counting one
/// microsecond a read.
pub struct Memory {
    /// The recorder, leaked so that a writer may hold it for the process's
    /// life, as it holds the installed one.
    pub recorder: &'static Recorder,
    id: LogId,
    bytes: Arc<Mutex<Vec<u8>>>,
    store: MemoryStore,
}

/// A blob store in memory: each content once, by its hash. One made
/// [`failing`](Self::failing) refuses every store, as a full disk does.
#[derive(Clone, Debug, Default)]
pub struct MemoryStore {
    blobs: Arc<Mutex<BTreeMap<Hash, Vec<u8>>>>,
    fails: bool,
}

impl MemoryStore {
    /// A store that refuses every store.
    #[must_use]
    pub fn failing() -> Self {
        Self {
            blobs: Arc::default(),
            fails: true,
        }
    }

    /// What it holds.
    #[must_use]
    pub fn blobs(&self) -> BTreeMap<Hash, Vec<u8>> {
        self.blobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Store for MemoryStore {
    fn put(&self, hash: Hash, _: &str, bytes: &[u8]) -> Result<(), String> {
        if self.fails {
            return Err("the test's store refuses every store".to_owned());
        }
        self.blobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(hash)
            .or_insert_with(|| bytes.to_vec());
        Ok(())
    }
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
    /// A recorder of `id`'s log, started on the calling thread, with its
    /// input lines' capability.
    ///
    /// # Errors
    ///
    /// The recorder could not start ([`Recorder::start`]).
    pub fn start(id: LogId) -> Result<(Self, InputLines), String> {
        Self::start_storing_into(id, MemoryStore::default())
    }

    /// A recorder of `id`'s log, started on the calling thread, storing its
    /// blobs into `store`.
    ///
    /// # Errors
    ///
    /// The recorder could not start ([`Recorder::start`]).
    pub fn start_storing_into(id: LogId, store: MemoryStore) -> Result<(Self, InputLines), String> {
        let (recorder, lines, bytes, store) = Self::recorder(id, store)?;
        let memory = Self {
            recorder: Box::leak(Box::new(recorder)),
            id,
            bytes,
            store,
        };
        Ok((memory, lines))
    }

    /// A recorder of `id`'s log, started on the calling thread and
    /// installed as the process's own, for a test of what reads the
    /// installed one, [`crate::recorder::quit`] and a panic's line, run as a
    /// test binary of its own since a process installs one recorder.
    ///
    /// # Errors
    ///
    /// The recorder could not start, or the process has one installed.
    pub fn install(id: LogId) -> Result<(Self, InputLines), String> {
        let (recorder, lines, bytes, store) = Self::recorder(id, MemoryStore::default())?;
        let recorder = crate::recorder::install(recorder).map_err(|(_, refused)| {
            drop(refused);
            "the process has a recorder installed".to_owned()
        })?;
        let memory = Self {
            recorder,
            id,
            bytes,
            store,
        };
        Ok((memory, lines))
    }

    /// The recorder, its input lines' capability, the buffer it appends to
    /// and its blob store.
    fn recorder(
        id: LogId,
        store: MemoryStore,
    ) -> Result<(Recorder, InputLines, Bytes, MemoryStore), String> {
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
        let (recorder, lines) = Recorder::start(
            Box::new(Buffer(Arc::clone(&bytes))),
            Box::new(store.clone()),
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
        Ok((recorder, lines, bytes, store))
    }

    /// The log written so far, read by the loader, its typed lines read by
    /// `typed`.
    ///
    /// # Errors
    ///
    /// The loader refused it.
    pub fn log(&self, typed: &dyn TypedLines) -> Result<Log, LoadError> {
        let bytes = self
            .bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        load_log(
            self.id,
            &[(NonZeroU32::MIN, &bytes)],
            &self.store.blobs(),
            typed,
        )
    }

    /// Its blob store.
    #[must_use]
    pub const fn store(&self) -> &MemoryStore {
        &self.store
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
    pub fn load_text(&self, text: &str, typed: &dyn TypedLines) -> Result<Log, LoadError> {
        load_log(
            self.id,
            &[(NonZeroU32::MIN, text.as_bytes())],
            &self.store.blobs(),
            typed,
        )
    }

    /// The kinds of the log's lines after its process and thread lines,
    /// each with its content as written, its typed lines read by `typed`.
    ///
    /// # Errors
    ///
    /// The loader refused the log, or a line's content could not be
    /// written back as JSON.
    pub fn written(&self, typed: &dyn TypedLines) -> Result<Vec<(&'static str, String)>, String> {
        let log = self.log(typed).map_err(|error| format!("{error:?}"))?;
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
