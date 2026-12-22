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
use crate::load::{LoadError, Log, load_log};
use crate::recorder::{
    Appended, Losses, NumberedLine, Offered, Placed, Recorder, Sink, Store, Window,
};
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
    /// Kept outside its log's buffer, as a recording's `blobs` folder is,
    /// so the buffer took none of its bytes.
    fn put(&self, hash: Hash, _: &str, bytes: &[u8]) -> Result<u64, String> {
        if self.fails {
            return Err("the test's store refuses every store".to_owned());
        }
        self.blobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(hash)
            .or_insert_with(|| bytes.to_vec());
        Ok(0)
    }
}

/// The buffer a memory recorder appends to.
type Bytes = Arc<Mutex<Vec<u8>>>;

/// The sink: every line appended to one buffer, which keeps them all, and
/// the window and losses it gives its recorder.
struct Buffer(Arc<Mutex<Vec<u8>>>, Window, Losses);

impl Sink for Buffer {
    fn append(&mut self, line: Offered<'_>) -> Appended {
        let text = line.text();
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(text);
        Appended::Written {
            at: Placed::NotInRing,
            took: u64::try_from(text.len()).unwrap_or(u64::MAX),
        }
    }

    fn append_last(&mut self, lines: &[NumberedLine<'_>]) -> Appended {
        let mut bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let before = bytes.len();
        for line in lines {
            bytes.extend_from_slice(line.text);
        }
        Appended::Written {
            at: Placed::NotInRing,
            took: u64::try_from(bytes.len().saturating_sub(before)).unwrap_or(u64::MAX),
        }
    }

    fn abandon(&mut self) {}

    fn window(&self) -> Window {
        self.1
    }

    fn losses(&self) -> Losses {
        self.2
    }
}

/// A ring's sink with a buffer beside it, which takes each line the ring
/// wrote, so that it holds the log the recorder believes written.
#[cfg(any(test, feature = "test-support"))]
struct Tee {
    buffer: Buffer,
    ring: Box<dyn Sink>,
}

#[cfg(any(test, feature = "test-support"))]
impl Sink for Tee {
    fn append(&mut self, line: Offered<'_>) -> Appended {
        let appended = self.ring.append(line);
        if matches!(appended, Appended::Written { .. }) {
            self.buffer.append(line);
        }
        appended
    }

    fn append_last(&mut self, lines: &[NumberedLine<'_>]) -> Appended {
        let appended = self.ring.append_last(lines);
        if matches!(appended, Appended::Written { .. }) {
            self.buffer.append_last(lines);
        }
        appended
    }

    fn begun(&mut self) {
        self.ring.begun();
    }

    fn abandon(&mut self) {
        self.ring.abandon();
    }

    fn window(&self) -> Window {
        self.ring.window()
    }

    fn losses(&self) -> Losses {
        self.ring.losses()
    }
}

/// A ring's store with a memory store beside it.
#[cfg(any(test, feature = "test-support"))]
struct TeeStore {
    memory: MemoryStore,
    ring: Box<dyn Store>,
}

#[cfg(any(test, feature = "test-support"))]
impl Store for TeeStore {
    /// The ring's bytes: the memory store's are outside the sink.
    fn put(&self, hash: Hash, part: &str, bytes: &[u8]) -> Result<u64, String> {
        self.memory.put(hash, part, bytes)?;
        self.ring.put(hash, part, bytes)
    }
}

/// A clock that counts one microsecond a read.
fn counting() -> crate::recorder::ClockFn {
    let clock = AtomicU64::new(1);
    Box::new(move || clock.fetch_add(1, Ordering::Relaxed))
}

impl Memory {
    /// A recorder of `id`'s log, started on the calling thread.
    ///
    /// # Errors
    ///
    /// The recorder could not start ([`Recorder::start`]).
    pub fn start(id: LogId) -> Result<Self, String> {
        Self::start_storing_into(id, MemoryStore::default())
    }

    /// A recorder of `id`'s log, started on the calling thread, storing its
    /// blobs into `store`.
    ///
    /// # Errors
    ///
    /// The recorder could not start ([`Recorder::start`]).
    pub fn start_storing_into(id: LogId, store: MemoryStore) -> Result<Self, String> {
        Self::start_with(id, store, Window::Whole)
    }

    /// A recorder of `id`'s log, started on the calling thread, whose sink
    /// holds every line as a recording's segments do: a line lost ends the
    /// log ([`Losses::EndTheLog`]).
    ///
    /// # Errors
    ///
    /// The recorder could not start ([`Recorder::start`]).
    pub fn holding_every_line(id: LogId) -> Result<Self, String> {
        let (recorder, bytes, store) = Self::recorder(
            id,
            MemoryStore::default(),
            (Window::Whole, Losses::EndTheLog),
        )?;
        Ok(Self {
            recorder: Box::leak(Box::new(recorder)),
            id,
            bytes,
            store,
        })
    }

    /// A recorder of `id`'s log, started on the calling thread, whose sink
    /// gives `window`, so that a test sees checkpoints come due.
    ///
    /// # Errors
    ///
    /// The recorder could not start ([`Recorder::start`]).
    pub fn windowed(id: LogId, window: Window) -> Result<Self, String> {
        Self::start_with(id, MemoryStore::default(), window)
    }

    /// A recorder of `id`'s log storing into `store` through a sink of
    /// `window`.
    fn start_with(id: LogId, store: MemoryStore, window: Window) -> Result<Self, String> {
        let (recorder, bytes, store) = Self::recorder(id, store, (window, Losses::Counted))?;
        Ok(Self {
            recorder: Box::leak(Box::new(recorder)),
            id,
            bytes,
            store,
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
        let (recorder, bytes, store) =
            Self::recorder(id, MemoryStore::default(), (Window::Whole, Losses::Counted))?;
        let recorder = crate::recorder::install(recorder).map_err(|(_, refused)| {
            drop(refused);
            "the process has a recorder installed".to_owned()
        })?;
        Ok(Self {
            recorder,
            id,
            bytes,
            store,
        })
    }

    /// The recorder, the buffer it appends to and its blob store.
    fn recorder(
        id: LogId,
        store: MemoryStore,
        (window, losses): (Window, Losses),
    ) -> Result<(Recorder, Bytes, MemoryStore), String> {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let recorder = Self::started(
            id,
            Box::new(Buffer(Arc::clone(&bytes), window, losses)),
            Box::new(store.clone()),
            counting(),
        )?;
        Ok((recorder, bytes, store))
    }

    /// A recorder of `id`'s log, started on the calling thread, whose lines
    /// take their times from `clock`: a test of a thread's turns shares it
    /// with their reads.
    ///
    /// # Errors
    ///
    /// The recorder could not start ([`Recorder::start`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn clocked(id: LogId, clock: crate::recorder::ClockFn) -> Result<Self, String> {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let store = MemoryStore::default();
        let sink = Buffer(Arc::clone(&bytes), Window::Whole, Losses::Counted);
        let recorder = Self::started(id, Box::new(sink), Box::new(store.clone()), clock)?;
        Ok(Self {
            recorder: Box::leak(Box::new(recorder)),
            id,
            bytes,
            store,
        })
    }

    /// A recorder of `id`'s log whose lines and blobs go to `ring` and
    /// `ring_store` too, its buffer holding each line `ring` wrote: a
    /// ring's test compares its dump with this log.
    ///
    /// # Errors
    ///
    /// The recorder could not start ([`Recorder::start`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn teeing(
        id: LogId,
        ring: Box<dyn Sink>,
        ring_store: Box<dyn Store>,
    ) -> Result<Self, String> {
        Self::teeing_clocked(id, ring, ring_store, counting())
    }

    /// [`Memory::teeing`], its times read from `clock`.
    ///
    /// # Errors
    ///
    /// The recorder could not start ([`Recorder::start`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn teeing_clocked(
        id: LogId,
        ring: Box<dyn Sink>,
        ring_store: Box<dyn Store>,
        clock: crate::recorder::ClockFn,
    ) -> Result<Self, String> {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let store = MemoryStore::default();
        let sink = Tee {
            buffer: Buffer(Arc::clone(&bytes), Window::Whole, Losses::Counted),
            ring,
        };
        let tee_store = TeeStore {
            memory: store.clone(),
            ring: ring_store,
        };
        let recorder = Self::started(id, Box::new(sink), Box::new(tee_store), clock)?;
        Ok(Self {
            recorder: Box::leak(Box::new(recorder)),
            id,
            bytes,
            store,
        })
    }

    /// A recorder of `id`'s log through `sink` and `store`, started on the
    /// calling thread.
    fn started(
        id: LogId,
        sink: Box<dyn Sink>,
        store: Box<dyn Store>,
        clock: crate::recorder::ClockFn,
    ) -> Result<Recorder, String> {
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
        Recorder::start(
            sink,
            store,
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
            clock,
        )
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
        load_log(self.id, &[(NonZeroU32::MIN, &bytes)], &self.store.blobs())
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
    pub fn load_text(&self, text: &str) -> Result<Log, LoadError> {
        load_log(
            self.id,
            &[(NonZeroU32::MIN, text.as_bytes())],
            &self.store.blobs(),
        )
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
