//! The control-plane server: a named-pipe listener that speaks the v0
//! protocol (decision D8; `books/dev/src/explanation/architecture.md`, "Standing rules without a number", `protocol.rs`).
//!
//! [`ControlServer::start`] runs an accept loop on its own thread, spawning
//! a reader thread and a writer thread per connection. The reader thread
//! parses [`RequestEnvelope`](crate::protocol::RequestEnvelope)s and dispatches them against
//! [`ServerHandlers`], the seam that keeps this crate decoupled from the
//! rest of the application. The writer thread owns the pipe's write side
//! and drains a per-connection bounded queue, so a slow or stalled client
//! can never block the app that is broadcasting events and speech
//! ([`ControlServer::broadcast_event`], [`ControlServer::broadcast_speech`]).
//!
//! Every pipe instance is opened with `FILE_FLAG_OVERLAPPED`. A single
//! synchronous (non-overlapped) `HANDLE` serializes its I/O at the driver
//! level: a blocking `ReadFile` pending on one thread measurably blocks a
//! concurrent `WriteFile` on another thread for the same pipe instance,
//! even when the two calls use independent handles obtained via
//! `DuplicateHandle` — confirmed by a minimal repro before this code
//! settled on overlapped I/O. `RawPipe` therefore issues every read, write,
//! and `ConnectNamedPipe` as an overlapped operation and immediately blocks
//! on its completion via `GetOverlappedResult`, so from a caller's
//! perspective every call still behaves synchronously, but the driver
//! tracks the read and write directions independently. The connect alone
//! waits on a second event too, the server's [`ShutdownEvent`], so that
//! dropping the server ends the accept thread's wait directly. One handle is
//! shared between the reader and writer threads (each issues only its own
//! kind of operation on it, with its own dedicated event) — this is
//! Microsoft's documented pattern for one file handle used by multiple
//! threads doing different I/O directions concurrently.
//!
//! The request-dispatch loop ([`run_session`]) is generic over `R: BufRead`
//! and sends every outbound frame through a `Sender<Frame>`, so it can be
//! exercised in tests without a real pipe: feed it a `BufRead` of
//! pre-framed requests (or the reader half of `std::io::pipe`, kept open
//! across several requests) and inspect the frames it produces on a
//! `crossbeam_channel::Receiver<Frame>`. The transport (named pipe,
//! security descriptor, accept loop) is a thin layer on top that the
//! `#[ignore]`d integration test exercises for real.

mod pipe;
mod security;
mod session;

use std::collections::HashMap;
use std::io::{self, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use verbatim_log::{self as log, Category};
use verbatim_model::{
    Backend, NormalizedEvent, Pid, TraceId, UtteranceEnding, UtteranceId, WindowFacts,
};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::core::PCWSTR;

use crate::protocol::{Frame, LatencyRecord, PIPE_NAME, SnapshotFocus, StatusInfo, write_message};

pub(crate) use pipe::pipe_handle;
use pipe::{Connected, PipeReader, PipeWriter, RawPipe, create_pipe_instance};
pub(crate) use security::{SecurityDescriptor, build_owner_only_security_descriptor};
pub(crate) use session::negotiate_protocol_version;
use session::run_session;

/// Depth of the per-connection outbound queue. A subscriber whose queue is
/// full when a broadcast arrives is disconnected (with a warning)
/// rather than backing up or silently missing frames; replies are also sent through this queue but are never
/// dropped by application logic (only if the connection is already gone).
pub(crate) const OUTBOUND_QUEUE_DEPTH: usize = 256;

/// Answers [`Request::DumpTree`](crate::protocol::Request::DumpTree), given whether locations are read: the
/// tree, and whether it is incomplete; `Err` carries a human-readable
/// reason reported to the client as [`Frame::Error`].
type DumpTreeHandler =
    Box<dyn Fn(bool) -> Result<(verbatim_model::TreeNode, bool), String> + Send + Sync>;

/// Callbacks injected by the application so this crate never depends on it.
///
/// Each field answers one family of [`Request`](crate::protocol::Request)s; `ControlServer` calls
/// these from connection threads, never from the accept thread itself, so
/// a slow handler stalls at most one client's requests.
pub struct ServerHandlers {
    /// Answers [`Request::Status`](crate::protocol::Request::Status).
    pub status: Box<dyn Fn() -> StatusInfo + Send + Sync>,
    /// Answers [`Request::OpenMenu`](crate::protocol::Request::OpenMenu); `Err` carries a human-readable
    /// reason reported to the client as [`Frame::Error`].
    pub open_menu: Box<dyn Fn() -> Result<(), String> + Send + Sync>,
    /// Answers [`Request::Latency`](crate::protocol::Request::Latency), given `last_n`.
    pub latency: Box<dyn Fn(u32) -> Vec<LatencyRecord> + Send + Sync>,
    /// Answers [`Request::DumpTree`](crate::protocol::Request::DumpTree).
    pub dump_tree: DumpTreeHandler,
    /// Answers [`Request::DumpRecorder`](crate::protocol::Request::DumpRecorder) with the path the dump was written
    /// to.
    pub dump_recorder: Box<dyn Fn() -> Result<String, String> + Send + Sync>,
    /// Answers [`Request::Quit`](crate::protocol::Request::Quit) by asking the application to exit.
    pub quit: Box<dyn Fn() + Send + Sync>,
    /// Answers [`Request::AwaitIdle`](crate::protocol::Request::AwaitIdle), given the input to wait for and the
    /// time to wait: `Ok` once Core is idle, else what was outstanding.
    /// Called on the connection's own thread, which it blocks while it
    /// waits, so every frame broadcast meanwhile reaches the connection
    /// before the answer does.
    pub await_idle: Box<dyn Fn(Option<u64>, Duration) -> Result<(), String> + Send + Sync>,
    /// Answers [`Request::DumpFocus`](crate::protocol::Request::DumpFocus).
    pub dump_focus: Box<dyn Fn() -> Result<SnapshotFocus, String> + Send + Sync>,
}

/// Identifies one live connection for the [`Registry`].
type ConnectionId = u64;

/// What the registry keeps for one live connection: enough for
/// [`ControlServer::broadcast_event`] and [`ControlServer::broadcast_speech`]
/// to reach it, and nothing transport-specific — this is what makes
/// [`run_session`] testable without a real pipe.
#[derive(Clone)]
struct ConnectionEntry {
    outbound: Sender<Frame>,
    events_subscribed: Arc<AtomicBool>,
    speech_subscribed: Arc<AtomicBool>,
}

/// Live connections, shared between [`run_session`] (which inserts and
/// removes its own entry) and broadcast calls (which fan out to them, and
/// remove a subscriber that is not keeping up or whose writer is gone).
type Registry = Arc<Mutex<HashMap<ConnectionId, ConnectionEntry>>>;

/// The speech frames broadcast before the first connection subscribed to
/// speech: Verbatim's startup sound and words, which come before any client
/// can have connected. The first speech subscription receives them, in
/// order, just after its reply, and from then on nothing more is kept
/// (`None`). Once it reaches [`STARTUP_HISTORY_LIMIT`] frames with no
/// subscriber, it is no longer kept either, so speech is no longer copied
/// for a control plane no one uses.
type SpeechHistory = Arc<Mutex<Option<Vec<Frame>>>>;

/// The most speech frames kept for the first subscriber: far more than
/// Verbatim says at startup, so a long wait before anyone subscribes cannot
/// grow the history without bound.
pub(crate) const STARTUP_HISTORY_LIMIT: usize = 1024;

/// Live pipe instances, transport-specific and separate from [`Registry`]
/// (which stays transport-agnostic so [`run_session`] is testable without a
/// real pipe). Used only so [`ControlServer`]'s `Drop` can force-disconnect
/// every live client.
type Connections = Arc<Mutex<HashMap<ConnectionId, Arc<RawPipe>>>>;

/// Spawns the reader and writer threads for one freshly connected pipe
/// instance, registering it in `registry` for the duration of the session
/// and in `connections` for the duration of the pipe instance's lifetime
/// (the latter is removed by the reader thread once `run_session` returns).
///
/// # Errors
///
/// When either thread cannot be started; the pipe is disconnected and
/// unregistered, and a writer already started ends with it.
fn spawn_connection(
    raw: RawPipe,
    conn_id: ConnectionId,
    handlers: Arc<ServerHandlers>,
    (registry, history): (Registry, SpeechHistory),
    connections: &Connections,
) -> io::Result<()> {
    let raw = Arc::new(raw);
    connections
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(conn_id, Arc::clone(&raw));

    let (outbound_tx, outbound_rx) = bounded::<Frame>(OUTBOUND_QUEUE_DEPTH);

    let writer_raw = Arc::clone(&raw);
    let writer = thread::Builder::new()
        .name(format!("verbatim-control-writer-{conn_id}"))
        .spawn(move || {
            run_writer(PipeWriter(Arc::clone(&writer_raw)), &outbound_rx, conn_id);
            // However the writer ended — the session closing its channel, or
            // a write failing — this connection can never carry another
            // frame, so disconnect the pipe (idempotent). Without this, a
            // write failure left the pipe open with a dead writer behind it:
            // the client saw an apparently healthy connection that would
            // simply never speak again, instead of the end-of-stream that
            // tells it to fail loudly.
            writer_raw.disconnect();
        });
    let unregister = move |connections: &Connections| {
        connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&conn_id);
    };
    if let Err(error) = writer {
        raw.disconnect();
        unregister(connections);
        return Err(error);
    }

    let reader_connections = Arc::clone(connections);
    let reader = thread::Builder::new()
        .name(format!("verbatim-control-reader-{conn_id}"))
        .spawn(move || {
            let reader = io::BufReader::new(PipeReader(raw));
            run_session(
                reader,
                conn_id,
                &handlers,
                (&registry, &history),
                &outbound_tx,
            );
            unregister(&reader_connections);
        });
    // A reader that never started drops its sender with its closure, which
    // ends the writer, and the writer disconnects the pipe.
    if let Err(error) = reader {
        unregister(connections);
        return Err(error);
    }
    Ok(())
}

/// Drains outbound frames onto the wire until the channel disconnects
/// (every sender, including the reader thread's and the registry's own
/// clone, has been dropped) or a write fails (the client is gone, or the
/// transport hiccuped). A failed write is logged, never silent: a writer
/// that dies quietly while its session stays open turns every later
/// broadcast into an invisible drop, which is how a test harness once
/// heard nothing for a whole scenario while speech demonstrably flowed.
fn run_writer<W: Write>(mut writer: W, outbound_rx: &Receiver<Frame>, conn_id: ConnectionId) {
    let mut frames = 0u64;
    while let Ok(frame) = outbound_rx.recv() {
        if let Err(error) = write_message(&mut writer, &frame) {
            log::handled!(
                Category::Control,
                conn_id,
                %error,
                "control-plane write failed; closing this connection's writer"
            );
            break;
        }
        frames = frames.saturating_add(1);
    }
    // One line per connection close: with the agent relay logging its own
    // per-direction totals, this count is the server-side half of the
    // correlation that attributes any future frame loss to a layer.
    log::debug!(
        Category::Control,
        conn_id,
        frames,
        "control-plane connection writer finished"
    );
}

/// Accepts connections until `shutdown` is set, spawning a reader and
/// writer thread pair for each.
fn accept_loop(
    mut first: Option<RawPipe>,
    create: &dyn Fn() -> io::Result<RawPipe>,
    shutdown: &ShutdownEvent,
    (registry, history): (&Registry, &SpeechHistory),
    connections: &Connections,
    handlers: &Arc<ServerHandlers>,
    next_conn_id: &AtomicU64,
) {
    loop {
        if shutdown.is_set() {
            break;
        }
        let created = first.take().map_or_else(create, Ok);
        let raw = match created {
            Ok(raw) => raw,
            Err(error) => {
                log::warning!(
                    Category::Control,
                    %error, "failed to create a control-plane pipe instance; accept loop stopping"
                );
                break;
            }
        };

        match raw.connect(shutdown) {
            Ok(Connected::Client) => {}
            // Dropping the instance disconnects any client that attached
            // while the connect was being cancelled.
            Ok(Connected::Shutdown) => break,
            Err(error) => {
                log::warning!(
                    Category::Control,
                    %error, "a control-plane pipe instance failed to connect; trying a new one"
                );
                continue;
            }
        }

        if shutdown.is_set() {
            // A real client connected as shutdown began; stop accepting,
            // and dropping the instance disconnects it.
            drop(raw);
            break;
        }

        let conn_id = next_conn_id.fetch_add(1, Ordering::Relaxed);
        if let Err(error) = spawn_connection(
            raw,
            conn_id,
            Arc::clone(handlers),
            (Arc::clone(registry), Arc::clone(history)),
            connections,
        ) {
            log::warning!(
                Category::Control,
                conn_id, %error, "a control-plane connection's threads did not start"
            );
        }
    }
}

/// The manual-reset event that stops the accept thread. Once set it stays
/// set, so a connect issued after it was set ends at once, and one pending
/// when it is set ends then.
/// Setting, testing and waiting on an event are thread-safe, which is why
/// the standard library's `OwnedHandle` is `Send` and `Sync`.
struct ShutdownEvent(OwnedHandle);

impl ShutdownEvent {
    fn new() -> io::Result<Self> {
        // SAFETY: manual-reset, initially-unsignaled, unnamed event; no
        // preconditions.
        let event =
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(io::Error::other)?;
        // SAFETY: the event was just created, and nothing else owns it.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(event.0) }))
    }

    /// The event, for a call; it stays owned here.
    fn raw(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    fn set(&self) {
        // SAFETY: the event is valid while `self` owns it.
        if let Err(error) = unsafe { SetEvent(self.raw()) } {
            log::warning!(
                Category::Control,
                %error, "failed to set the control-plane shutdown event"
            );
        }
    }

    fn is_set(&self) -> bool {
        // SAFETY: the event is valid while `self` owns it; a zero timeout
        // only tests it.
        let state = unsafe { WaitForSingleObject(self.raw(), 0) };
        state == WAIT_OBJECT_0
    }
}

/// A running control-plane server: one named-pipe listener plus its live
/// connections.
///
/// Dropping it stops accepting new connections and disconnects every live
/// client (no control plane at all in `--secure` instances, decision D8,
/// and ordinary process shutdown both go through this path).
pub struct ControlServer {
    shutdown: Arc<ShutdownEvent>,
    registry: Registry,
    history: SpeechHistory,
    connections: Connections,
    accept_thread: Option<JoinHandle<()>>,
}

impl ControlServer {
    /// Starts the server on the well-known [`PIPE_NAME`].
    ///
    /// # Errors
    ///
    /// Returns an error if the owner-only security descriptor cannot be
    /// built, the pipe cannot be created, or the accept thread cannot be
    /// spawned. Once this returns, the pipe exists and clients can connect.
    pub fn start(handlers: ServerHandlers) -> io::Result<Self> {
        Self::start_on(PIPE_NAME, handlers)
    }

    /// Starts the server on `pipe_name`, overridable so tests do not
    /// contend with a real, already-running Verbatim instance.
    ///
    /// # Errors
    ///
    /// Returns an error if the owner-only security descriptor cannot be
    /// built, the pipe cannot be created, or the accept thread cannot be
    /// spawned. Once this returns, the pipe exists and clients can connect.
    pub fn start_on(pipe_name: &str, handlers: ServerHandlers) -> io::Result<Self> {
        let security = build_owner_only_security_descriptor()?;
        let shutdown = Arc::new(ShutdownEvent::new()?);
        let registry: Registry = Arc::new(Mutex::new(HashMap::new()));
        let history: SpeechHistory = Arc::new(Mutex::new(Some(Vec::new())));
        let connections: Connections = Arc::new(Mutex::new(HashMap::new()));
        let handlers = Arc::new(handlers);
        let next_conn_id = Arc::new(AtomicU64::new(0));
        // The first instance is created here rather than on the accept
        // thread, so the pipe exists once this returns: a client that
        // connects straight after starting the server finds it.
        let first = create_pipe_instance(pipe_name, &security, true)?;

        let accept_thread = {
            let shutdown = Arc::clone(&shutdown);
            let registry = Arc::clone(&registry);
            let history = Arc::clone(&history);
            let connections = Arc::clone(&connections);
            let pipe_name = pipe_name.to_owned();
            thread::Builder::new()
                .name("verbatim-control-accept".to_owned())
                .spawn(move || {
                    accept_loop(
                        Some(first),
                        &|| create_pipe_instance(&pipe_name, &security, false),
                        &shutdown,
                        (&registry, &history),
                        &connections,
                        &handlers,
                        &next_conn_id,
                    );
                })
                .map_err(io::Error::other)?
        };

        Ok(Self {
            shutdown,
            registry,
            history,
            connections,
            accept_thread: Some(accept_thread),
        })
    }

    /// Whether any connection is subscribed via [`Request::SubscribeSpeech`](crate::protocol::Request::SubscribeSpeech),
    /// so a caller can skip copying an utterance's text nobody will receive.
    #[must_use]
    pub fn has_speech_subscribers(&self) -> bool {
        // The history's guard is released before the registry is locked:
        // `subscribe_speech` and `fan_out` take the registry first, so
        // holding both here in the other order could deadlock.
        let history_open = self
            .history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some();
        history_open
            || any_subscribed(&self.registry, |entry| {
                entry.speech_subscribed.load(Ordering::Relaxed)
            })
    }

    /// Fans a normalized accessibility event out to every connection
    /// subscribed via [`Request::SubscribeEvents`](crate::protocol::Request::SubscribeEvents).
    pub fn broadcast_event(
        &self,
        trace_id: TraceId,
        source: Pid,
        backend: Backend,
        window: Option<WindowFacts>,
        event: NormalizedEvent,
    ) {
        let frame = Frame::Event {
            trace_id,
            source,
            backend,
            window,
            event,
        };
        self.fan_out(&frame, |entry| {
            entry.events_subscribed.load(Ordering::Relaxed)
        });
    }

    /// Fans a queued utterance out to every connection subscribed via
    /// [`Request::SubscribeSpeech`](crate::protocol::Request::SubscribeSpeech).
    pub fn broadcast_speech(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        text: String,
        event_observed_at_ms: Option<u64>,
        queued_at_ms: u64,
    ) {
        let frame = Frame::Speech {
            utterance,
            trace_id,
            text,
            event_observed_at_ms,
            queued_at_ms,
        };
        self.fan_out_speech(&frame);
    }

    /// Fans a [`Frame::SpeechEnded`] out to every speech subscriber.
    pub fn broadcast_speech_ended(&self, utterance: UtteranceId, ending: UtteranceEnding) {
        let frame = Frame::SpeechEnded { utterance, ending };
        self.fan_out_speech(&frame);
    }

    /// Fans a speech frame out to every speech subscriber, keeping it for
    /// the first one while there has been none ([`SpeechHistory`]).
    fn fan_out_speech(&self, frame: &Frame) {
        self.fan_out(frame, |entry| {
            entry.speech_subscribed.load(Ordering::Relaxed)
        });
    }

    fn fan_out(&self, frame: &Frame, subscribed: impl Fn(&ConnectionEntry) -> bool) {
        let mut registry = self.registry.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(
            frame,
            Frame::Speech { .. }
                | Frame::SpeechStarted { .. }
                | Frame::SpeechEnded { .. }
                | Frame::Sound { .. }
                | Frame::SpeechPaused { .. }
        ) {
            let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(frames) = history.as_mut() {
                frames.push(frame.clone());
                if frames.len() >= STARTUP_HISTORY_LIMIT {
                    log::debug!(
                        Category::Control,
                        "the startup speech history is full with no subscriber; it is no longer kept"
                    );
                    *history = None;
                }
            }
        }
        let mut dead: Vec<ConnectionId> = Vec::new();
        for (&conn_id, entry) in registry.iter() {
            if !subscribed(entry) {
                continue;
            }
            match entry.outbound.try_send(frame.clone()) {
                Ok(()) => {}
                // A subscriber relies on seeing every frame: an utterance's
                // ending, above all, must never vanish without a trace. One
                // that cannot keep up is disconnected, so it sees the stream
                // end, rather than silently missing frames.
                Err(TrySendError::Full(_)) => {
                    log::handled!(
                        Category::Control,
                        conn_id,
                        "control-plane client is not keeping up; disconnecting it"
                    );
                    dead.push(conn_id);
                    if let Some(raw) = self
                        .connections
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get(&conn_id)
                    {
                        raw.disconnect();
                    }
                }
                // The connection's writer thread has exited (its receiver is
                // gone) while the reader side still holds the session open —
                // a zombie subscriber. Left in place it would swallow every
                // further broadcast without a trace, which is exactly how a
                // test harness once heard nothing for a whole scenario while
                // speech demonstrably flowed. Prune it and say so.
                Err(TrySendError::Disconnected(_)) => {
                    log::handled!(
                        Category::Control,
                        conn_id,
                        "control-plane connection has a dead writer; dropping it from broadcasts"
                    );
                    dead.push(conn_id);
                }
            }
        }
        for conn_id in dead {
            registry.remove(&conn_id);
        }
    }
}

/// Whether any live connection in `registry` passes `subscribed`.
fn any_subscribed(registry: &Registry, subscribed: impl Fn(&ConnectionEntry) -> bool) -> bool {
    registry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .values()
        .any(subscribed)
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        // Ends the accept thread's pending connect, or its next one.
        self.shutdown.set();

        if let Some(thread) = self.accept_thread.take() {
            let _ = thread.join();
        }

        // Disconnecting every live client forces its reader/writer
        // threads' blocking `ReadFile`/`WriteFile` calls to fail, so those
        // threads exit on their own; we do not join them here, since they
        // hold no resource this process needs back synchronously.
        let connections = self
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for raw in connections.values() {
            raw.disconnect();
        }
    }
}

#[cfg(test)]
mod tests;
