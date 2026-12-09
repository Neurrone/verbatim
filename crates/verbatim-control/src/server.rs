//! The control-plane server: a named-pipe listener that speaks the v0
//! protocol (decision D8; `books/dev/src/explanation/architecture.md`, "Standing rules without a number", `protocol.rs`).
//!
//! [`ControlServer::start`] runs an accept loop on its own thread, spawning
//! a reader thread and a writer thread per connection. The reader thread
//! parses [`RequestEnvelope`]s and dispatches them against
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

use std::collections::HashMap;
use std::io::{self, BufRead, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use tracing::warn;
use verbatim_model::{
    Backend, NormalizedEvent, Pid, TraceId, UtteranceEnding, UtteranceId, WindowFacts,
    peer::end::ChildEnd,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL,
    LocalFree, WAIT_EVENT, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, OpenProcessToken, SetEvent, WaitForMultipleObjects,
    WaitForSingleObject,
};
use windows::core::{HRESULT, PCWSTR, PWSTR};

use crate::protocol::{
    FocusReport, Frame, LatencyRecord, PIPE_NAME, PROTOCOL_VERSION, Program, ReplyPayload, Request,
    RequestEnvelope, StatusInfo, read_message, write_message,
};
use crate::send_keys;

/// Depth of the per-connection outbound queue. A subscriber whose queue is
/// full when a broadcast arrives is disconnected (with a `tracing::warn`)
/// rather than backing up or silently missing frames; replies are also sent through this queue but are never
/// dropped by application logic (only if the connection is already gone).
pub(crate) const OUTBOUND_QUEUE_DEPTH: usize = 256;

/// Answers [`Request::DumpTree`], given whether locations are read: the
/// tree, and whether it is incomplete; `Err` carries a human-readable
/// reason reported to the client as [`Frame::Error`].
type DumpTreeHandler =
    Box<dyn Fn(bool) -> Result<(verbatim_model::TreeNode, bool), String> + Send + Sync>;

/// Callbacks injected by the application so this crate never depends on it.
///
/// Each field answers one family of [`Request`]s; `ControlServer` calls
/// these from connection threads, never from the accept thread itself, so
/// a slow handler stalls at most one client's requests.
pub struct ServerHandlers {
    /// Answers [`Request::Status`].
    pub status: Box<dyn Fn() -> StatusInfo + Send + Sync>,
    /// Answers [`Request::OpenMenu`]; `Err` carries a human-readable
    /// reason reported to the client as [`Frame::Error`].
    pub open_menu: Box<dyn Fn() -> Result<(), String> + Send + Sync>,
    /// Answers [`Request::Latency`], given `last_n`.
    pub latency: Box<dyn Fn(u32) -> Vec<LatencyRecord> + Send + Sync>,
    /// Answers [`Request::DumpTree`].
    pub dump_tree: DumpTreeHandler,
    /// Answers [`Request::DumpRecorder`] with the path the dump was written
    /// to.
    pub dump_recorder: Box<dyn Fn() -> Result<String, String> + Send + Sync>,
    /// Answers [`Request::Quit`] by asking the application to exit.
    pub quit: Box<dyn Fn() + Send + Sync>,
    /// Answers [`Request::AwaitIdle`], given the input to wait for and the
    /// time to wait: `Ok` once Core is idle, else what was outstanding.
    /// Called on the connection's own thread, which it blocks while it
    /// waits, so every frame broadcast meanwhile reaches the connection
    /// before the answer does.
    pub await_idle: Box<dyn Fn(Option<u64>, Duration) -> Result<(), String> + Send + Sync>,
    /// Answers [`Request::DumpFocus`].
    pub dump_focus: Box<dyn Fn() -> Result<FocusReport, String> + Send + Sync>,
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

/// The old app's answer to `DumpFocus`: protocol version 6's focus report
/// holds facts, such as each line entry's window and program, that the old
/// app does not keep. The end-to-end harness writes this answer as the
/// focus until it runs the rewrite's Core.
pub const NO_FOCUS_REPORT: &str = "the old app does not report its focus in protocol version 6";

/// The most speech frames kept for the first subscriber: far more than
/// Verbatim says at startup, so a long wait before anyone subscribes cannot
/// grow the history without bound.
pub(crate) const STARTUP_HISTORY_LIMIT: usize = 1024;

/// Live pipe instances, transport-specific and separate from [`Registry`]
/// (which stays transport-agnostic so [`run_session`] is testable without a
/// real pipe). Used only so [`ControlServer`]'s `Drop` can force-disconnect
/// every live client.
type Connections = Arc<Mutex<HashMap<ConnectionId, Arc<RawPipe>>>>;

/// Runs the request-dispatch loop for one connection until the peer closes
/// it, a malformed message arrives, or the first request is not
/// [`Request::Hello`].
///
/// Registers a [`ConnectionEntry`] under `conn_id` for the duration of the
/// call (removed again before returning), so broadcasts issued concurrently
/// from other threads reach this connection while it is subscribed.
fn run_session<R: BufRead>(
    mut reader: R,
    conn_id: ConnectionId,
    handlers: &ServerHandlers,
    (registry, history): (&Registry, &SpeechHistory),
    outbound: &Sender<Frame>,
) {
    let events_subscribed = Arc::new(AtomicBool::new(false));
    let speech_subscribed = Arc::new(AtomicBool::new(false));
    registry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(
            conn_id,
            ConnectionEntry {
                outbound: outbound.clone(),
                events_subscribed: Arc::clone(&events_subscribed),
                speech_subscribed: Arc::clone(&speech_subscribed),
            },
        );

    let mut hello_seen = false;
    loop {
        let envelope: RequestEnvelope = match read_message(&mut reader) {
            Ok(Some(envelope)) => envelope,
            Ok(None) => break,
            Err(error) => {
                warn!(%error, "malformed control-plane request; closing connection");
                break;
            }
        };

        if !hello_seen {
            if let Request::Hello { protocol_version } = envelope.request {
                hello_seen = true;
                let negotiated = negotiate_protocol_version(protocol_version);
                let reply = Frame::Reply {
                    to: envelope.id,
                    payload: ReplyPayload::Hello {
                        protocol_version: negotiated,
                    },
                };
                if outbound.send(reply).is_err() {
                    break;
                }
                continue;
            }
            let _ = outbound.send(Frame::Error {
                to: envelope.id,
                message: "first request on a connection must be Hello".to_owned(),
            });
            break;
        }

        if matches!(envelope.request, Request::SubscribeSpeech) {
            if subscribe_speech(envelope.id, registry, history, outbound, &speech_subscribed) {
                continue;
            }
            break;
        }

        // A quit has no reply: the connection's end answers it.
        let Some(frame) =
            dispatch_request(envelope.id, envelope.request, handlers, &events_subscribed)
        else {
            continue;
        };
        if outbound.send(frame).is_err() {
            break;
        }
    }

    registry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&conn_id);
}

/// Subscribes this connection to speech: answers request `id`, then, for
/// the first subscription, sends the speech frames broadcast before it
/// ([`SpeechHistory`]), then marks the connection subscribed. All of it
/// happens under the registry's lock, which every broadcast takes too, so
/// no frame is both in the history and sent live, and none falls between.
/// Returns whether the connection is still there.
fn subscribe_speech(
    id: u64,
    registry: &Registry,
    history: &SpeechHistory,
    outbound: &Sender<Frame>,
    speech_subscribed: &AtomicBool,
) -> bool {
    let _registry = registry.lock().unwrap_or_else(PoisonError::into_inner);
    let earlier = history
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .unwrap_or_default();
    let reply = Frame::Reply {
        to: id,
        payload: ReplyPayload::Ok,
    };
    // Info, not debug: when a test harness reports hearing nothing,
    // whether the subscription was ever registered is the first
    // question, and this line in the captured stderr answers it.
    tracing::info!(
        replayed = earlier.len(),
        "speech subscribed on a control connection"
    );
    let sent = std::iter::once(reply)
        .chain(earlier)
        .all(|frame| outbound.try_send(frame).is_ok());
    speech_subscribed.store(true, Ordering::Relaxed);
    sent
}

/// Negotiates the protocol version for a connection: the lower of what the
/// client offers and what this build speaks. Every version but the third
/// only adds fields, which an older peer ignores and a newer one reads as
/// empty, so the server speaks the same vocabulary whatever the client
/// offers; the third removed a request, and an older client that sends
/// it has its connection closed, as for any malformed request.
pub(crate) fn negotiate_protocol_version(client_version: u32) -> u32 {
    client_version.min(PROTOCOL_VERSION)
}

/// Dispatches one already-validated (post-Hello) request to a [`Frame`]
/// reply or error, applying subscription side effects along the way; none
/// for a quit, which the connection's end answers.
fn dispatch_request(
    id: u64,
    request: Request,
    handlers: &ServerHandlers,
    events_subscribed: &AtomicBool,
) -> Option<Frame> {
    let frame = match request {
        Request::Hello { protocol_version } => Frame::Reply {
            to: id,
            payload: ReplyPayload::Hello {
                protocol_version: negotiate_protocol_version(protocol_version),
            },
        },
        Request::Status => Frame::Reply {
            to: id,
            payload: ReplyPayload::Status((handlers.status)()),
        },
        Request::SubscribeEvents => {
            events_subscribed.store(true, Ordering::Relaxed);
            Frame::Reply {
                to: id,
                payload: ReplyPayload::Ok,
            }
        }
        Request::SubscribeSpeech => Frame::Error {
            to: id,
            message: "a speech subscription is answered by its session".to_owned(),
        },
        Request::OpenMenu => match (handlers.open_menu)() {
            Ok(()) => Frame::Reply {
                to: id,
                payload: ReplyPayload::Ok,
            },
            Err(message) => Frame::Error { to: id, message },
        },
        Request::SendKeys { keys } => match send_keys::parse_all(&keys) {
            Ok(combos) => match send_keys::inject(&combos) {
                Ok(()) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::Ok,
                },
                Err(error) => Frame::Error {
                    to: id,
                    message: error.to_string(),
                },
            },
            Err(message) => Frame::Error { to: id, message },
        },
        Request::Latency { last_n } => Frame::Reply {
            to: id,
            payload: ReplyPayload::Latency((handlers.latency)(last_n)),
        },
        Request::DumpTree { locations } => match (handlers.dump_tree)(locations) {
            Ok((root, truncated)) => Frame::Reply {
                to: id,
                payload: ReplyPayload::DumpTree {
                    root: crate::protocol::DumpedNode::of(root),
                    truncated,
                    locations,
                },
            },
            Err(message) => Frame::Error { to: id, message },
        },
        Request::DumpRecorder => match (handlers.dump_recorder)() {
            Ok(path) => Frame::Reply {
                to: id,
                payload: ReplyPayload::DumpRecorder { path },
            },
            Err(message) => Frame::Error { to: id, message },
        },
        Request::Quit => {
            (handlers.quit)();
            return None;
        }
        Request::AwaitIdle {
            after_input,
            timeout_ms,
        } => match (handlers.await_idle)(after_input, Duration::from_millis(timeout_ms)) {
            Ok(()) => Frame::Reply {
                to: id,
                payload: ReplyPayload::Idle,
            },
            Err(message) => Frame::Error { to: id, message },
        },
        Request::DumpFocus => match (handlers.dump_focus)() {
            Ok(report) => Frame::Reply {
                to: id,
                payload: ReplyPayload::Focus(report),
            },
            Err(message) => Frame::Error { to: id, message },
        },
    };
    Some(frame)
}

/// A raw named-pipe instance, closed and disconnected on drop.
///
/// Holds one overlapped handle to the pipe instance, shared by the
/// connection's reader and writer threads, plus one completion event per
/// direction; the module documentation explains why overlapped I/O, not a
/// duplicated handle, keeps a pending read from blocking a write.
struct RawPipe {
    handle: OwnedHandle,
    /// Dedicated to `ConnectNamedPipe` (issued once, from the accept
    /// thread, before handoff, and waited on beside the server's
    /// [`ShutdownEvent`]) and every subsequent `ReadFile` (issued
    /// serially thereafter from the connection's reader thread). One event
    /// per direction is required: overlapped operations on the same handle
    /// in different directions can be genuinely concurrent, and each needs
    /// its own completion signal.
    read_event: OwnedHandle,
    /// Dedicated to every `WriteFile`, issued serially from the
    /// connection's writer thread.
    write_event: OwnedHandle,
}

// Each handle is an `OwnedHandle`, which the standard library makes `Send`
// and `Sync`, so `RawPipe` is too with no claim of its own. `handle` is
// used from two threads (the connection's reader and writer), each issuing
// only its own direction of I/O (`ReadFile`/`ConnectNamedPipe` versus
// `WriteFile`) with its own `OVERLAPPED` and event, Microsoft's documented
// pattern for one handle shared by threads that each perform a different
// kind of operation on it. `disconnect` (`DisconnectNamedPipe`) is also
// called from the writer thread and from `ControlServer`'s drop while a
// read is pending; the pending operations then complete with an error,
// each waited for before its stack `OVERLAPPED` goes away.

/// How [`RawPipe::connect`] ended without an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Connected {
    /// A client attached to the instance.
    Client,
    /// The server's [`ShutdownEvent`] was set first; the connect was
    /// cancelled, and any client that attached meanwhile is disconnected
    /// when the instance is dropped.
    Shutdown,
}

impl RawPipe {
    /// The pipe instance's handle, for a call; it stays owned here.
    fn handle(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }

    /// The event of `ConnectNamedPipe` and the reads.
    fn read_event(&self) -> HANDLE {
        HANDLE(self.read_event.as_raw_handle())
    }

    /// The event of the writes.
    fn write_event(&self) -> HANDLE {
        HANDLE(self.write_event.as_raw_handle())
    }

    /// Connects this instance, blocking the calling thread until a client
    /// attaches or `shutdown` is set. Uses `read_event` since it runs
    /// before handoff to the reader thread, which reuses the same event for
    /// its `ReadFile` calls.
    fn connect(&self, shutdown: &ShutdownEvent) -> windows::core::Result<Connected> {
        let mut overlapped = OVERLAPPED {
            hEvent: self.read_event(),
            ..OVERLAPPED::default()
        };
        // SAFETY: `overlapped` stays valid until the connect has completed:
        // every path below that leaves it pending waits for it first.
        let result = unsafe { ConnectNamedPipe(self.handle(), Some(&raw mut overlapped)) };
        match result {
            Ok(()) => return Ok(Connected::Client),
            Err(error) if error.code() == HRESULT::from_win32(ERROR_PIPE_CONNECTED.0) => {
                return Ok(Connected::Client);
            }
            Err(error) if error.code() == HRESULT::from_win32(ERROR_IO_PENDING.0) => {}
            Err(error) => return Err(error),
        }
        // The connect is pending. When both events are signalled the wait
        // reports the connect, the lower index; the accept loop then sees
        // the shutdown and drops the client.
        // SAFETY: both handles are valid events: `read_event` is owned by
        // this instance, and `shutdown` is borrowed for the whole call.
        let woke = unsafe {
            WaitForMultipleObjects(&[self.read_event(), shutdown.raw()], false, INFINITE)
        };
        let mut transferred = 0u32;
        if woke == WAIT_OBJECT_0 {
            // SAFETY: `overlapped` is still valid, and the connect has
            // completed, so this does not wait.
            return unsafe {
                GetOverlappedResult(
                    self.handle(),
                    &raw const overlapped,
                    &raw mut transferred,
                    false,
                )
            }
            .map(|()| Connected::Client);
        }
        // Shutdown, or a failed wait, whose error is taken before the calls
        // below replace it: cancel the connect and wait for it to finish
        // before `overlapped` goes away. The cancel fails harmlessly when a
        // client attached in the meantime, and the wait then reports that
        // connect; either way this instance is not handed on.
        let wait_error =
            (woke != WAIT_EVENT(WAIT_OBJECT_0.0 + 1)).then(windows::core::Error::from_thread);
        // SAFETY: `overlapped` is the pending operation's own, still valid.
        let _ = unsafe { CancelIoEx(self.handle(), Some(&raw const overlapped)) };
        // SAFETY: as above; this blocks until the connect has completed or
        // been cancelled.
        let _ = unsafe {
            GetOverlappedResult(
                self.handle(),
                &raw const overlapped,
                &raw mut transferred,
                true,
            )
        };
        wait_error.map_or(Ok(Connected::Shutdown), Err)
    }

    fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        let mut overlapped = OVERLAPPED {
            hEvent: self.read_event(),
            ..OVERLAPPED::default()
        };
        // SAFETY: `buf` and `overlapped` are valid, exclusively-borrowed
        // for the duration of this call (including the blocking wait
        // below); this thread is the only one that ever issues `ReadFile`
        // on this handle. The count comes from `GetOverlappedResult`, so
        // none is asked for here, as the documentation advises for an
        // overlapped read.
        let result = unsafe { ReadFile(self.handle(), Some(buf), None, Some(&raw mut overlapped)) };
        if let Err(error) = &result {
            if error.code() == HRESULT::from_win32(ERROR_BROKEN_PIPE.0) {
                return Ok(0);
            }
            if error.code() != HRESULT::from_win32(ERROR_IO_PENDING.0) {
                return Err(io::Error::other(error.clone()));
            }
        }
        let mut transferred = 0u32;
        // SAFETY: `overlapped` is still valid; blocks until the read (which
        // may have already completed above) finishes.
        match unsafe {
            GetOverlappedResult(
                self.handle(),
                &raw const overlapped,
                &raw mut transferred,
                true,
            )
        } {
            Ok(()) => usize::try_from(transferred).map_err(io::Error::other),
            Err(error) if error.code() == HRESULT::from_win32(ERROR_BROKEN_PIPE.0) => Ok(0),
            Err(error) => Err(io::Error::other(error)),
        }
    }

    fn write_all(&self, mut buf: &[u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let mut overlapped = OVERLAPPED {
                hEvent: self.write_event(),
                ..OVERLAPPED::default()
            };
            // SAFETY: `buf` and `overlapped` are valid for the duration of
            // this call (including the blocking wait below); this thread
            // is the only one that ever issues `WriteFile` on this handle.
            // The count comes from `GetOverlappedResult`, as for a read.
            let result =
                unsafe { WriteFile(self.handle(), Some(buf), None, Some(&raw mut overlapped)) };
            if let Err(error) = &result
                && error.code() != HRESULT::from_win32(ERROR_IO_PENDING.0)
            {
                return Err(io::Error::other(error.clone()));
            }
            let mut transferred = 0u32;
            // SAFETY: `overlapped` is still valid; blocks until the write
            // (which may have already completed above) finishes.
            unsafe {
                GetOverlappedResult(
                    self.handle(),
                    &raw const overlapped,
                    &raw mut transferred,
                    true,
                )
            }
            .map_err(io::Error::other)?;
            let written = usize::try_from(transferred).map_err(io::Error::other)?;
            buf = buf.get(written..).ok_or_else(|| {
                io::Error::other(format!("a write of {} bytes reported {written}", buf.len()))
            })?;
        }
        Ok(())
    }

    /// Forces any blocked `ReadFile`/`WriteFile` on this instance (on any
    /// thread) to fail, and disconnects the client.
    fn disconnect(&self) {
        // SAFETY: `self.handle` is a valid named-pipe server handle.
        unsafe {
            let _ = DisconnectNamedPipe(self.handle());
        }
    }
}

impl Drop for RawPipe {
    fn drop(&mut self) {
        // Disconnected first; its handles then close as its fields drop.
        self.disconnect();
    }
}

/// A `Read` view of one end of a [`RawPipe`], for wrapping in `BufReader`.
struct PipeReader(Arc<RawPipe>);

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

/// A `Write` view of one end of a [`RawPipe`], owned by the writer thread.
struct PipeWriter(Arc<RawPipe>);

impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Owns a security descriptor allocated by
/// `ConvertStringSecurityDescriptorToSecurityDescriptorW`, freed with
/// `LocalFree` on drop.
pub(crate) struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the underlying block is heap memory with no thread affinity; it
// is only ever read by `CreateNamedPipeW`.
unsafe impl Send for SecurityDescriptor {}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was allocated by
            // `ConvertStringSecurityDescriptorToSecurityDescriptorW`, which
            // documents `LocalFree` as the correct release call.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }
}

/// Renders the current process token's user SID as a string, for building
/// the owner-only SDDL security descriptor below.
fn current_user_sid_string() -> io::Result<String> {
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle valid for the
    // lifetime of the process; no cleanup is required for it.
    let process = unsafe { GetCurrentProcess() };
    let mut token = HANDLE::default();
    // SAFETY: `token` is a valid out-pointer for the duration of the call.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) }.map_err(io::Error::other)?;

    let result = (|| {
        let mut needed = 0u32;
        // SAFETY: a null buffer with `needed` as the size out-pointer is
        // the documented way to ask `GetTokenInformation` for the required
        // buffer size; it is expected to report `ERROR_INSUFFICIENT_BUFFER`.
        let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &raw mut needed) };
        // `Vec<u64>`, not `Vec<u8>`, so the buffer is 8-byte aligned: it is
        // read back below as a `TOKEN_USER`, which contains a pointer-sized
        // field and would otherwise be under-aligned.
        let mut buffer = vec![0u64; usize::try_from(needed.div_ceil(8)).map_err(io::Error::other)?];
        // SAFETY: `buffer` is sized to `needed` (rounded up) as reported
        // above, and valid for writes of that length.
        unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                needed,
                &raw mut needed,
            )
        }
        .map_err(io::Error::other)?;

        // SAFETY: `buffer` was filled by `GetTokenInformation` above with a
        // `TOKEN_USER` (guaranteed by the `TokenUser` information class),
        // is large enough because we sized it from that same call, and is
        // suitably aligned because it is backed by a `Vec<u64>`.
        let token_user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
        let mut sid_string = PWSTR::null();
        // SAFETY: `token_user.User.Sid` is a valid SID for as long as
        // `buffer` is alive, which outlives this call.
        unsafe { ConvertSidToStringSidW(token_user.User.Sid, &raw mut sid_string) }
            .map_err(io::Error::other)?;
        // SAFETY: `sid_string` was just allocated by the call above and is
        // a valid, null-terminated wide string.
        let rendered = unsafe { sid_string.to_string() }.map_err(io::Error::other);
        // SAFETY: `sid_string` was allocated by `ConvertSidToStringSidW`,
        // which documents `LocalFree` as the correct release call.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(sid_string.0.cast())));
        }
        rendered
    })();

    // SAFETY: `token` was opened by `OpenProcessToken` above and is not
    // used again after this point.
    unsafe {
        let _ = CloseHandle(token);
    }
    result
}

/// Builds a security descriptor granting full access only to the current
/// interactive user, via SDDL (`ConvertStringSecurityDescriptorToSecurityDescriptorW`
/// with `D:P(A;;GA;;;<sid>)`): a protected DACL containing one ACE that
/// grants `GENERIC_ALL` to the owning user's SID and nobody else. This is
/// documented as equivalent to, and simpler than, building the ACL by hand
/// with `InitializeSecurityDescriptor`/`SetSecurityDescriptorDacl`.
pub(crate) fn build_owner_only_security_descriptor() -> io::Result<SecurityDescriptor> {
    let sid = current_user_sid_string()?;
    let sddl = format!("D:P(A;;GA;;;{sid})");
    let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `wide` is a valid, null-terminated wide string for the
    // duration of this call; `descriptor` is a valid out-pointer.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(wide.as_ptr()),
            SDDL_REVISION_1,
            &raw mut descriptor,
            None,
        )
    }
    .map_err(io::Error::other)?;
    Ok(SecurityDescriptor(descriptor))
}

/// Creates one named-pipe server instance, ready to accept a connection.
/// The `first` instance insists on being the pipe's first: if the name
/// already exists, it was created by someone else, whose server clients
/// would otherwise reach, so the call fails instead.
fn create_pipe_instance(
    pipe_name: &str,
    security: &SecurityDescriptor,
    first: bool,
) -> io::Result<RawPipe> {
    let handle = pipe_handle(pipe_name, security, first)?;
    let create_event = || -> io::Result<OwnedHandle> {
        // SAFETY: manual-reset, initially-unsignaled, unnamed event; no
        // preconditions.
        let event =
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(io::Error::other)?;
        // SAFETY: the event was just created, and nothing else owns it.
        Ok(unsafe { OwnedHandle::from_raw_handle(event.0) })
    };
    let read_event = create_event()?;
    let write_event = create_event()?;

    Ok(RawPipe {
        handle,
        read_event,
        write_event,
    })
}

/// One overlapped, duplex, byte-mode instance of the pipe `pipe_name`,
/// open to its owner alone and to no remote client; the first instance
/// when `first`, which fails when another process holds the name.
pub(crate) fn pipe_handle(
    pipe_name: &str,
    security: &SecurityDescriptor,
    first: bool,
) -> io::Result<OwnedHandle> {
    let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(std::mem::size_of::<SECURITY_ATTRIBUTES>())
            .map_err(io::Error::other)?,
        lpSecurityDescriptor: security.0.0,
        bInheritHandle: false.into(),
    };
    // `FILE_FLAG_OVERLAPPED` is set (see this module's doc comment for why:
    // a synchronous handle serializes reads and writes at the driver level
    // even across independent handles to the same instance).
    let mut open_mode = PIPE_ACCESS_DUPLEX;
    open_mode.0 |= FILE_FLAG_OVERLAPPED.0;
    if first {
        open_mode.0 |= FILE_FLAG_FIRST_PIPE_INSTANCE.0;
    }
    // SAFETY: `wide` is a valid, null-terminated wide string; `attributes`
    // is valid for the duration of this call and points at a security
    // descriptor kept alive by the caller.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            4096,
            4096,
            0,
            Some(&raw const attributes),
        )
    };
    if handle.is_invalid() {
        // The thread's last error, which `CreateNamedPipeW` set: a pipe held
        // by another process is `ERROR_ACCESS_DENIED`.
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle was just created, and nothing else owns it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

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
            warn!(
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
    tracing::info!(conn_id, frames, "control-plane connection writer finished");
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
                warn!(%error, "failed to create a control-plane pipe instance; accept loop stopping");
                break;
            }
        };

        match raw.connect(shutdown) {
            Ok(Connected::Client) => {}
            // Dropping the instance disconnects any client that attached
            // while the connect was being cancelled.
            Ok(Connected::Shutdown) => break,
            Err(error) => {
                warn!(%error, "a control-plane pipe instance failed to connect; trying a new one");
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
            warn!(conn_id, %error, "a control-plane connection's threads did not start");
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
            warn!(%error, "failed to set the control-plane shutdown event");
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

    /// Whether any connection is subscribed via [`Request::SubscribeEvents`],
    /// so a caller can skip copying an event nobody will receive.
    #[must_use]
    pub fn has_event_subscribers(&self) -> bool {
        any_subscribed(&self.registry, |entry| {
            entry.events_subscribed.load(Ordering::Relaxed)
        })
    }

    /// Whether any connection is subscribed via [`Request::SubscribeSpeech`],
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
    /// subscribed via [`Request::SubscribeEvents`].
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
    /// [`Request::SubscribeSpeech`].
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

    /// Fans a [`Frame::SpeechStarted`] out to every speech subscriber.
    pub fn broadcast_speech_started(&self, utterance: UtteranceId, at_ms: u64) {
        let frame = Frame::SpeechStarted { utterance, at_ms };
        self.fan_out_speech(&frame);
    }

    /// Fans a [`Frame::SpeechEnded`] out to every speech subscriber.
    pub fn broadcast_speech_ended(&self, utterance: UtteranceId, ending: UtteranceEnding) {
        let frame = Frame::SpeechEnded { utterance, ending };
        self.fan_out_speech(&frame);
    }

    /// Fans a [`Frame::OutpostEnded`] out to every connection subscribed
    /// to events.
    pub fn broadcast_outpost_ended(&self, program: Program, end: ChildEnd) {
        let frame = Frame::OutpostEnded { program, end };
        self.fan_out(&frame, |entry| {
            entry.events_subscribed.load(Ordering::Relaxed)
        });
    }

    /// Fans a [`Frame::Sound`] out to every speech subscriber.
    pub fn broadcast_sound(&self, indication: String, at_ms: u64) {
        let frame = Frame::Sound { indication, at_ms };
        self.fan_out_speech(&frame);
    }

    /// Fans a [`Frame::SpeechPaused`] out to every speech subscriber.
    pub fn broadcast_speech_paused(&self, paused: bool, at_ms: u64) {
        let frame = Frame::SpeechPaused { paused, at_ms };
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
                    tracing::debug!(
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
                    warn!(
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
                    warn!(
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
mod tests {
    use std::time::Duration;

    use verbatim_model::NodeId;

    use super::*;

    /// Handlers with fixed, predictable answers for dispatch tests.
    fn test_handlers() -> ServerHandlers {
        ServerHandlers {
            status: Box::new(|| StatusInfo {
                pid: Pid(4242),
                version: "test".to_owned(),
                active_synth: None,
                outposts: Vec::new(),
                ready: true,
            }),
            open_menu: Box::new(|| Err("the GUI is not up".to_owned())),
            latency: Box::new(|_last_n| Vec::new()),
            dump_tree: Box::new(|_| Err("dump_tree not exercised by this test".to_owned())),
            dump_recorder: Box::new(|| Err("dump_recorder not exercised by this test".to_owned())),
            quit: Box::new(|| {}),
            await_idle: Box::new(|_, _| Ok(())),
            dump_focus: Box::new(|| Err("dump_focus not exercised by this test".to_owned())),
        }
    }

    /// Reads the next frame with a generous timeout, so a stuck dispatch
    /// fails the test instead of hanging the suite.
    fn recv_frame(outbound_rx: &Receiver<Frame>) -> Frame {
        outbound_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a frame within the timeout")
    }

    // Exercises `run_session` directly (no real pipe): the reader half of
    // `std::io::pipe` stands in for the client-to-server direction, kept
    // open across several requests so the session stays live while we
    // interleave a direct broadcast against the registry it populated —
    // exactly what `ControlServer::broadcast_event` does over a real
    // connection.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "a single connected session exercising several request kinds in sequence"
    )]
    fn session_dispatches_requests_and_delivers_a_broadcast_to_a_subscriber() {
        let (reader, mut writer) = io::pipe().expect("creates an in-process pipe pair");
        let registry: Registry = Arc::new(Mutex::new(HashMap::new()));
        let handlers = test_handlers();
        let (outbound_tx, outbound_rx) = bounded::<Frame>(OUTBOUND_QUEUE_DEPTH);

        let session_registry = Arc::clone(&registry);
        let session = thread::spawn(move || {
            run_session(
                io::BufReader::new(reader),
                1,
                &handlers,
                (&session_registry, &Arc::new(Mutex::new(None))),
                &outbound_tx,
            );
        });

        write_message(
            &mut writer,
            &RequestEnvelope {
                id: 1,
                request: Request::Hello {
                    protocol_version: 0,
                },
            },
        )
        .expect("writes Hello");
        assert_eq!(
            recv_frame(&outbound_rx),
            Frame::Reply {
                to: 1,
                payload: ReplyPayload::Hello {
                    protocol_version: 0
                },
            }
        );

        write_message(
            &mut writer,
            &RequestEnvelope {
                id: 2,
                request: Request::Status,
            },
        )
        .expect("writes Status");
        match recv_frame(&outbound_rx) {
            Frame::Reply {
                to: 2,
                payload: ReplyPayload::Status(status),
            } => assert_eq!(status.pid, Pid(4242)),
            other @ (Frame::Reply { .. }
            | Frame::Error { .. }
            | Frame::Event { .. }
            | Frame::Speech { .. }
            | Frame::SpeechStarted { .. }
            | Frame::SpeechEnded { .. }
            | Frame::OutpostEnded { .. }
            | Frame::Sound { .. }
            | Frame::SpeechPaused { .. }) => panic!("unexpected reply to Status: {other:?}"),
        }

        write_message(
            &mut writer,
            &RequestEnvelope {
                id: 3,
                request: Request::SubscribeEvents,
            },
        )
        .expect("writes SubscribeEvents");
        assert_eq!(
            recv_frame(&outbound_rx),
            Frame::Reply {
                to: 3,
                payload: ReplyPayload::Ok,
            }
        );
        assert!(any_subscribed(&registry, |entry| entry
            .events_subscribed
            .load(Ordering::Relaxed)));
        assert!(!any_subscribed(&registry, |entry| entry
            .speech_subscribed
            .load(Ordering::Relaxed)));

        // The session registered itself under connection id 1; broadcast
        // against the registry directly, the same call
        // `ControlServer::broadcast_event` makes.
        let trace_id = TraceId::mint();
        {
            let registry = registry.lock().unwrap_or_else(PoisonError::into_inner);
            let entry = registry.get(&1).expect("connection is registered");
            assert!(entry.events_subscribed.load(Ordering::Relaxed));
            entry
                .outbound
                .try_send(Frame::Event {
                    trace_id,
                    source: Pid(999),
                    backend: Backend::Uia,
                    window: None,
                    event: NormalizedEvent::ValueChanged {
                        node_id: NodeId::new(1),
                        value: Some("hello".to_owned()),
                    },
                })
                .expect("queues onto the connection's outbound channel");
        }
        match recv_frame(&outbound_rx) {
            Frame::Event { trace_id: got, .. } => assert_eq!(got, trace_id),
            other @ (Frame::Reply { .. }
            | Frame::Error { .. }
            | Frame::Speech { .. }
            | Frame::SpeechStarted { .. }
            | Frame::SpeechEnded { .. }
            | Frame::OutpostEnded { .. }
            | Frame::Sound { .. }
            | Frame::SpeechPaused { .. }) => panic!("unexpected frame: {other:?}"),
        }

        write_message(
            &mut writer,
            &RequestEnvelope {
                id: 4,
                request: Request::OpenMenu,
            },
        )
        .expect("writes OpenMenu");
        match recv_frame(&outbound_rx) {
            Frame::Error { to: 4, message } => assert_eq!(message, "the GUI is not up"),
            other @ (Frame::Reply { .. }
            | Frame::Error { .. }
            | Frame::Event { .. }
            | Frame::Speech { .. }
            | Frame::SpeechStarted { .. }
            | Frame::SpeechEnded { .. }
            | Frame::OutpostEnded { .. }
            | Frame::Sound { .. }
            | Frame::SpeechPaused { .. }) => {
                panic!("expected the handler's error for OpenMenu: {other:?}")
            }
        }

        drop(writer);
        session.join().expect("session thread does not panic");
        assert!(
            registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty(),
            "the connection entry is removed once the session ends"
        );
    }

    #[test]
    fn first_request_must_be_hello() {
        let (reader, mut writer) = io::pipe().expect("creates an in-process pipe pair");
        let registry: Registry = Arc::new(Mutex::new(HashMap::new()));
        let handlers = test_handlers();
        let (outbound_tx, outbound_rx) = bounded::<Frame>(OUTBOUND_QUEUE_DEPTH);

        let session = thread::spawn(move || {
            run_session(
                io::BufReader::new(reader),
                1,
                &handlers,
                (&registry, &Arc::new(Mutex::new(None))),
                &outbound_tx,
            );
        });

        write_message(
            &mut writer,
            &RequestEnvelope {
                id: 1,
                request: Request::Status,
            },
        )
        .expect("writes Status");
        match recv_frame(&outbound_rx) {
            Frame::Error { to: 1, .. } => {}
            other @ (Frame::Reply { .. }
            | Frame::Error { .. }
            | Frame::Event { .. }
            | Frame::Speech { .. }
            | Frame::SpeechStarted { .. }
            | Frame::SpeechEnded { .. }
            | Frame::OutpostEnded { .. }
            | Frame::Sound { .. }
            | Frame::SpeechPaused { .. }) => {
                panic!("expected an error for a non-Hello first request: {other:?}")
            }
        }

        drop(writer);
        session.join().expect("session thread does not panic");
    }

    /// A pipe name of this test process's own, so tests running at once,
    /// in this process or another, never contend for one pipe, nor with a
    /// running Verbatim.
    fn test_pipe_name(test: &str) -> String {
        format!(
            r"\\.\pipe\verbatim-control-test-{test}-{}",
            std::process::id()
        )
    }

    /// Connects to the server just started on `pipe_name`: the pipe exists
    /// once `ControlServer::start_on` returns, so the first attempt must
    /// succeed.
    fn connect(pipe_name: &str) -> (std::fs::File, io::BufReader<std::fs::File>) {
        let client = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_name)
            .expect("connects to the test pipe");
        let reader = io::BufReader::new(client.try_clone().expect("duplicates the pipe handle"));
        (client, reader)
    }

    /// Sends request `id` and returns the next frame, which must be there.
    fn ask(
        (client, reader): &mut (std::fs::File, io::BufReader<std::fs::File>),
        id: u64,
        request: Request,
    ) -> Frame {
        write_message(client, &RequestEnvelope { id, request }).expect("writes the request");
        read_message(reader).expect("reads").expect("not EOF")
    }

    /// With no subscriber, the history closes once it holds its limit,
    /// so no utterance after it is copied for the control plane.
    #[test]
    fn the_startup_history_closes_once_full_with_no_subscriber() {
        let pipe_name = test_pipe_name("history-full");
        let server = ControlServer::start_on(&pipe_name, test_handlers()).expect("starts");
        for _ in 1..STARTUP_HISTORY_LIMIT {
            server.broadcast_speech_ended(UtteranceId(1), UtteranceEnding::Completed);
        }
        assert!(server.has_speech_subscribers());
        server.broadcast_speech_ended(UtteranceId(1), UtteranceEnding::Completed);
        assert!(!server.has_speech_subscribers());
    }

    // Exercises the real named-pipe transport end to end.
    #[test]
    fn integration_hello_status_subscribe_and_broadcast_over_a_real_pipe() {
        let pipe_name = test_pipe_name("ws-e");
        let server = ControlServer::start_on(&pipe_name, test_handlers()).expect("starts");
        let mut connection = connect(&pipe_name);

        assert_eq!(
            ask(
                &mut connection,
                1,
                Request::Hello {
                    protocol_version: PROTOCOL_VERSION,
                },
            ),
            Frame::Reply {
                to: 1,
                payload: ReplyPayload::Hello {
                    protocol_version: PROTOCOL_VERSION,
                },
            }
        );
        assert_eq!(
            ask(&mut connection, 2, Request::Status),
            Frame::Reply {
                to: 2,
                payload: ReplyPayload::Status(StatusInfo {
                    pid: Pid(4242),
                    version: "test".to_owned(),
                    active_synth: None,
                    outposts: Vec::new(),
                    ready: true,
                }),
            }
        );
        assert_eq!(
            ask(&mut connection, 3, Request::SubscribeEvents),
            Frame::Reply {
                to: 3,
                payload: ReplyPayload::Ok,
            }
        );

        let trace_id = TraceId::mint();
        let event = NormalizedEvent::ValueChanged {
            node_id: NodeId::new(1),
            value: Some("hi".to_owned()),
        };
        server.broadcast_event(trace_id, Pid(999), Backend::Msaa, None, event.clone());
        let event_frame: Frame = read_message(&mut connection.1)
            .expect("reads")
            .expect("not EOF");
        assert_eq!(
            event_frame,
            Frame::Event {
                trace_id,
                source: Pid(999),
                backend: Backend::Msaa,
                window: None,
                event,
            }
        );

        drop(connection);
        drop(server);
    }

    // A speech subscriber that stops reading must be disconnected, not left
    // connected and silently missing frames: a test waiting for an
    // utterance's ending would otherwise wait for a frame that was dropped.
    #[test]
    fn a_subscriber_that_falls_behind_is_disconnected_not_skipped() {
        const SENT: u64 = 20_000;
        let pipe_name = test_pipe_name("slow-subscriber");
        let server = ControlServer::start_on(&pipe_name, test_handlers()).expect("starts");
        let mut connection = connect(&pipe_name);
        assert_eq!(
            ask(
                &mut connection,
                1,
                Request::Hello {
                    protocol_version: PROTOCOL_VERSION,
                },
            ),
            Frame::Reply {
                to: 1,
                payload: ReplyPayload::Hello {
                    protocol_version: PROTOCOL_VERSION,
                },
            }
        );
        assert_eq!(
            ask(&mut connection, 2, Request::SubscribeSpeech),
            Frame::Reply {
                to: 2,
                payload: ReplyPayload::Ok,
            }
        );

        // Far more frames than the connection's queue and the pipe's buffer
        // hold, with nobody reading.
        for index in 0..SENT {
            server.broadcast_speech_ended(UtteranceId(index), UtteranceEnding::Completed);
        }

        // Reading now finds every frame in order, from the first, with none
        // skipped, until the connection ends: what the pipe still held when
        // the server disconnected it is gone with it, so the read fails as
        // a pipe with no server does.
        let mut received = 0;
        let ended = loop {
            match read_message::<_, Frame>(&mut connection.1) {
                Ok(Some(frame)) => {
                    assert_eq!(
                        frame,
                        Frame::SpeechEnded {
                            utterance: UtteranceId(received),
                            ending: UtteranceEnding::Completed,
                        },
                        "frames arrive in order, none skipped"
                    );
                    received += 1;
                }
                ended => break ended,
            }
        };
        assert!(
            received < SENT,
            "the subscriber was cut off, after {received} frames"
        );
        let error = ended.expect_err("the connection ends by being cut off");
        assert_eq!(
            error.raw_os_error(),
            Some(
                i32::try_from(windows::Win32::Foundation::ERROR_PIPE_NOT_CONNECTED.0)
                    .expect("small")
            ),
            "the server disconnected the pipe: {error}"
        );
        drop(server);
    }

    // Dropping the server while a client is connected ends the accept
    // thread's pending connect (the drop returns only once that thread has
    // been joined) and disconnects the client.
    #[test]
    fn dropping_the_server_with_a_client_connected_stops_it_and_disconnects_the_client() {
        let pipe_name = test_pipe_name("drop-connected");
        let server = ControlServer::start_on(&pipe_name, test_handlers()).expect("starts");
        let mut connection = connect(&pipe_name);
        assert_eq!(
            ask(
                &mut connection,
                1,
                Request::Hello {
                    protocol_version: PROTOCOL_VERSION,
                },
            ),
            Frame::Reply {
                to: 1,
                payload: ReplyPayload::Hello {
                    protocol_version: PROTOCOL_VERSION,
                },
            }
        );

        drop(server);

        let error = read_message::<_, Frame>(&mut connection.1)
            .expect_err("the connection ends when the server is dropped");
        assert_eq!(
            error.raw_os_error(),
            Some(
                i32::try_from(windows::Win32::Foundation::ERROR_PIPE_NOT_CONNECTED.0)
                    .expect("small")
            ),
            "the server disconnected the pipe: {error}"
        );
    }
}
