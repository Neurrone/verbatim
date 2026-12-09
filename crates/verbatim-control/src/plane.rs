//! The control plane of the rewrite's Core: one thread of its own, which
//! owns the pipe's instances and every connection, with its session,
//! subscriptions and outgoing queue, and the startup speech history, and
//! waits on one completion port where every pipe operation completes and
//! other threads post (`books/dev/src/reference/crates/verbatim-control.md`,
//! "The control plane").
//!
//! It answers what needs nothing of Core's itself, and hands the rest to
//! Core through a [`CoreSink`] with a [`Responder`] whose answer, or drop,
//! posts the one reply back. Core's thread only posts to it
//! ([`PlaneInbox`]) and takes no lock. A connection's requests are answered
//! one at a time, in order: while one is out to Core, the next line waits
//! in the connection's bytes.

use std::collections::BTreeMap;
use std::io;
use std::mem;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use verbatim_process::link::{Inbox, PipeWriter, RootPort, Unposted, Unsent, Woke, WriterState};
use verbatim_process::overlapped::{
    Completion, Connects, InFlight, PipeIo, PortFile, Reads, Started,
};

use crate::protocol::{Frame, ReplyPayload, Request, RequestEnvelope, StatusInfo};
use crate::send_keys;
use crate::server::{
    OUTBOUND_QUEUE_DEPTH, STARTUP_HISTORY_LIMIT, SecurityDescriptor,
    build_owner_only_security_descriptor, negotiate_protocol_version, pipe_handle,
};

/// How many bytes one read of a connection asks for.
const READ_SIZE: usize = 4096;

/// What the plane answers a request for the trace of inputs, until the
/// trace is built.
pub const NO_RECORDER: &str = "no input ring in this build";

/// What the plane answers a request for latency records, until logging and
/// latency are built.
pub const NO_LATENCY: &str = "no latency records in this build";

/// What the plane answers a request to open Verbatim's menu, until the tray
/// icon is built.
pub const NO_MENU: &str = "Verbatim's menu is not built in the rewrite's Core";

/// What a client reads when Core drops its request unanswered.
pub const ABANDONED: &str = "Core dropped the request unanswered";

/// A request the plane hands to Core, each with the one way to answer it,
/// or Core's end; the plane's failure.
#[derive(Debug)]
pub enum Forwarded {
    /// [`Request::Status`]: answered with [`ReplyPayload::Status`], whose
    /// active synthesizer the plane fills in as it writes the reply.
    Status(Responder),
    /// [`Request::DumpFocus`]: answered with [`ReplyPayload::Focus`].
    DumpFocus(Responder),
    /// [`Request::AwaitIdle`].
    AwaitIdle {
        /// The numbered input to wait for, if any.
        after: Option<u64>,
        /// How long Core waits, on its own clock.
        within: Duration,
        /// Its answer.
        reply: Responder,
    },
    /// [`Request::DumpTree`].
    DumpTree {
        /// Whether locations are read.
        locations: bool,
        /// Its answer.
        reply: Responder,
    },
    /// [`Request::Quit`], which the connection's end answers.
    Quit,
    /// The plane's port wait failed: its thread has returned, and no
    /// request will come.
    PlaneFailed(io::Error),
}

/// Where the plane hands Core what it forwards: the shell's post to Core's
/// inbox. A request Core's inbox refuses is dropped, and its responder's
/// drop answers it.
pub type CoreSink = Box<dyn FnMut(Forwarded) + Send>;

/// Reads the active synthesizer's id as a `Status` reply is written, on
/// the plane's thread.
pub type SynthName = Box<dyn Fn() -> Option<String> + Send>;

/// Core's answer to a forwarded request.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "an answer is built once per request and written, never stored in bulk"
)]
pub enum Answer {
    /// Written as [`Frame::Reply`].
    Reply(ReplyPayload),
    /// Written as [`Frame::Error`].
    Error(String),
}

/// What became of a forwarded request.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "an answer is built once per request and written, never stored in bulk"
)]
enum Answered {
    Given(Answer),
    Abandoned,
}

/// The one way to answer a forwarded request: answered once
/// ([`Responder::answer`]), or, dropped unanswered, answered "abandoned".
/// Either posts to the plane, which never waits on it.
#[derive(Debug)]
pub struct Responder {
    /// Taken by the answer, so the drop posts only when unanswered.
    to: Option<(Inbox<ToPlane>, Ticket)>,
}

/// Which connection's which request a responder answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ticket {
    connection: usize,
    request: u64,
}

impl Responder {
    fn new(inbox: Inbox<ToPlane>, ticket: Ticket) -> Self {
        Self {
            to: Some((inbox, ticket)),
        }
    }

    /// Answers the request.
    pub fn answer(mut self, answer: Answer) {
        self.post(Answered::Given(answer));
    }

    fn post(&mut self, answered: Answered) {
        let Some((inbox, ticket)) = self.to.take() else {
            return;
        };
        if let Err(unposted) = inbox.send(ToPlane::Answer { ticket, answered }) {
            log_unposted("an answer", &unposted);
        }
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        self.post(Answered::Abandoned);
    }
}

/// Who a broadcast frame goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Audience {
    Speech,
    Events,
}

impl Audience {
    /// Who `frame` goes to, or none for a reply or error, which answers
    /// one request and is never broadcast.
    const fn of(frame: &Frame) -> Option<Self> {
        match frame {
            Frame::Speech { .. }
            | Frame::SpeechStarted { .. }
            | Frame::SpeechEnded { .. }
            | Frame::Sound { .. }
            | Frame::SpeechPaused { .. } => Some(Self::Speech),
            Frame::Event { .. } | Frame::OutpostEnded { .. } => Some(Self::Events),
            Frame::Reply { .. } | Frame::Error { .. } => None,
        }
    }
}

/// What other threads post to the plane.
#[derive(Debug)]
enum ToPlane {
    Broadcast { frame: Frame, audience: Audience },
    Answer { ticket: Ticket, answered: Answered },
    Finish { done: mpsc::Sender<()> },
}

/// Why a frame was not posted.
#[derive(Debug)]
pub enum Refused {
    /// A reply or an error, which answers one request through its
    /// [`Responder`] and is never broadcast.
    NotBroadcast(Box<Frame>),
    /// The plane's thread is gone, or the port refused the wake.
    Unposted,
}

/// Where any thread posts the frames the plane broadcasts. Never blocks.
#[derive(Clone, Debug)]
pub struct PlaneInbox(Inbox<ToPlane>);

impl PlaneInbox {
    /// Posts `frame`, which the plane writes to each connection subscribed
    /// to its kind: speech frames to speech subscribers, and to the startup
    /// history while it is kept, the rest to event subscribers.
    ///
    /// # Errors
    ///
    /// Refuses a reply or an error, and any frame once the plane's thread
    /// is gone.
    pub fn post(&self, frame: Frame) -> Result<(), Refused> {
        let Some(audience) = Audience::of(&frame) else {
            return Err(Refused::NotBroadcast(Box::new(frame)));
        };
        self.0
            .send(ToPlane::Broadcast { frame, audience })
            .map_err(|unposted| {
                log_unposted("a frame", &unposted);
                Refused::Unposted
            })
    }
}

fn log_unposted(what: &str, unposted: &Unposted<ToPlane>) {
    match unposted {
        Unposted::Gone(_) => {
            tracing::debug!("{what} for the control plane was dropped: its thread has ended");
        }
        Unposted::Wake(error) => {
            tracing::error!(%error, "{what} for the control plane was dropped: the port refused its wake");
        }
    }
}

/// How [`ControlPlane::finish`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finished {
    /// Every connection was closed with its frames written.
    Done,
    /// The bound passed with a connection still writing.
    TimedOut,
    /// The plane's thread had already ended.
    Gone,
}

/// The control plane's thread, as Core's shell holds it.
#[derive(Debug)]
pub struct ControlPlane {
    inbox: PlaneInbox,
    thread: JoinHandle<()>,
}

impl ControlPlane {
    /// Starts the plane on the pipe `name`: makes its first instance on the
    /// calling thread, so a pipe another process holds fails the call, then
    /// starts the plane's thread, which hands Core each request through
    /// `core` and reads the active synthesizer through `synth`.
    ///
    /// # Errors
    ///
    /// Returns the error if the pipe is held or cannot be made, or the
    /// thread or its port cannot start.
    pub fn start_on(name: &str, core: CoreSink, synth: SynthName) -> io::Result<Self> {
        let security = build_owner_only_security_descriptor()?;
        let first = pipe_handle(name, &security, true)?;
        let (started, start) = mpsc::channel();
        tracing::info!(pipe = name, "control plane listening");
        let name = name.to_owned();
        let thread = thread::Builder::new()
            .name("verbatim-control-plane".to_owned())
            .spawn(move || {
                let mut port = match RootPort::new() {
                    Ok(port) => port,
                    Err(error) => {
                        let _ = started.send(Err(error));
                        return;
                    }
                };
                let file = match port.associate(first) {
                    Ok(file) => file,
                    Err(error) => {
                        let _ = started.send(Err(error));
                        return;
                    }
                };
                let inbox = port.inbox();
                if started.send(Ok(inbox.clone())).is_err() {
                    return;
                }
                let mut plane = Plane {
                    port,
                    name,
                    security,
                    inbox,
                    accepting: Accepting::Stopped,
                    connections: BTreeMap::new(),
                    history: History::Keeping(Vec::new()),
                    life: Life::Serving,
                    core,
                    synth,
                };
                plane.accept(file);
                plane.run();
            })?;
        let inbox = start.recv().map_err(|_ended| {
            io::Error::other("the control plane's thread ended as it started")
        })??;
        Ok(Self {
            inbox: PlaneInbox(inbox),
            thread,
        })
    }

    /// Where other threads post frames.
    #[must_use]
    pub fn inbox(&self) -> PlaneInbox {
        self.inbox.clone()
    }

    /// Ends the plane: stops accepting and reading, writes every frame
    /// posted before this call to each connection, and closes it; waits up
    /// to `bound` for that.
    #[must_use]
    pub fn finish(self, bound: Duration) -> Finished {
        let (done, finished) = mpsc::channel();
        if self.inbox.0.send(ToPlane::Finish { done }).is_err() {
            return Finished::Gone;
        }
        match finished.recv_timeout(bound) {
            Ok(()) => {
                if self.thread.join().is_err() {
                    tracing::error!("the control plane's thread panicked as it finished");
                }
                Finished::Done
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Finished::TimedOut,
            Err(mpsc::RecvTimeoutError::Disconnected) => Finished::Gone,
        }
    }
}

/// The plane's records, its thread's alone.
struct Plane {
    port: RootPort<ToPlane>,
    name: String,
    security: SecurityDescriptor,
    inbox: Inbox<ToPlane>,
    accepting: Accepting,
    /// Keyed by the port key of the connection's file, which is never
    /// given twice.
    connections: BTreeMap<usize, Connection>,
    history: History,
    life: Life,
    core: CoreSink,
    synth: SynthName,
}

/// The pipe instance waiting for its client.
enum Accepting {
    Pending {
        file: PortFile,
        connect: InFlight<PortFile, Connects>,
    },
    Stopped,
}

/// The speech frames posted before the first speech subscription, for it.
enum History {
    Keeping(Vec<Frame>),
    Dropped,
}

enum Life {
    Serving,
    Finishing { done: mpsc::Sender<()> },
}

/// One client's connection: its read and its writer, one record, so
/// neither outlives the other.
struct Connection {
    /// The handle the reads go through; the writer holds a duplicate.
    file: PortFile,
    reading: Reading,
    writer: PipeWriter,
    /// Bytes read after the last whole line.
    bytes: Vec<u8>,
    session: Session,
    events: bool,
    speech: bool,
    /// Frames written to it, for its end's log line.
    frames: u64,
}

enum Reading {
    InFlight(InFlight<PortFile, Reads>),
    /// Its client ended, its read failed, or the plane stopped it.
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Session {
    /// Before `Hello`.
    Greeting,
    /// No request out: the next line is parsed.
    Serving,
    /// A request out to Core: the next line waits.
    Answering { to: u64 },
    /// `Quit` was sent; the connection's end answers it, and no further
    /// line is read.
    Quitting,
    /// It is closing: a malformed line, a first request not `Hello`, or a
    /// subscriber fallen behind. Nothing more is parsed or written.
    Closing,
}

impl Plane {
    fn run(&mut self) {
        loop {
            match self.port.wait(None) {
                Ok(Woke::Io(completion)) => self.completed(&completion),
                Ok(Woke::Inbox(items)) => {
                    for item in items {
                        self.take(item);
                    }
                }
                // No wait has a timeout, so none runs out; but the port
                // says so, and nothing is to be done.
                Ok(Woke::Due) => {}
                Err(error) => {
                    tracing::error!(%error, "the control plane's port wait failed");
                    (self.core)(Forwarded::PlaneFailed(error));
                    return;
                }
            }
            if self.finished() {
                return;
            }
        }
    }

    /// Whether the plane is finishing and nothing is left: then it says
    /// so, and its thread returns.
    fn finished(&mut self) -> bool {
        if !self.connections.is_empty() || matches!(self.accepting, Accepting::Pending { .. }) {
            return false;
        }
        match mem::replace(&mut self.life, Life::Serving) {
            Life::Finishing { done } => {
                let _ = done.send(());
                true
            }
            Life::Serving => false,
        }
    }

    /// Waits for a client on the instance `file`.
    fn accept(&mut self, file: PortFile) {
        match PipeIo::new(0).connect(&file) {
            Started::Pending(connect) => self.accepting = Accepting::Pending { file, connect },
            Started::Done(..) => {
                self.accepting = Accepting::Stopped;
                self.connected(file);
            }
            Started::Failed(_, error) => {
                tracing::error!(%error, "the control pipe's instance could not wait for a client; accepting stops");
                self.accepting = Accepting::Stopped;
            }
        }
    }

    /// A client connected to `file`: it becomes a connection, and a new
    /// instance waits for the next client.
    fn connected(&mut self, file: PortFile) {
        match file.duplicate() {
            Ok(written) => {
                let key = file.key();
                let mut connection = Connection {
                    file,
                    reading: Reading::Ended,
                    writer: PipeWriter::new(written),
                    bytes: Vec::new(),
                    session: Session::Greeting,
                    events: false,
                    speech: false,
                    frames: 0,
                };
                connection.read(PipeIo::new(READ_SIZE));
                self.connections.insert(key, connection);
                self.serve(key);
            }
            Err(error) => {
                tracing::error!(%error, "a control connection's handle could not be duplicated; it is closed");
            }
        }
        self.listen();
    }

    /// Makes a new instance for the next client.
    fn listen(&mut self) {
        if matches!(self.life, Life::Finishing { .. }) {
            return;
        }
        let made = pipe_handle(&self.name, &self.security, false)
            .and_then(|handle| self.port.associate(handle));
        match made {
            Ok(file) => self.accept(file),
            Err(error) => {
                tracing::error!(%error, "a control pipe instance could not be made; accepting stops");
            }
        }
    }

    fn completed(&mut self, completion: &Completion) {
        if let Accepting::Pending { file, .. } = &self.accepting
            && file.key() == completion.key
        {
            let Accepting::Pending { file, connect } =
                mem::replace(&mut self.accepting, Accepting::Stopped)
            else {
                return;
            };
            match connect.complete(&file, completion) {
                Ok((_, Ok(_))) if matches!(self.life, Life::Serving) => self.connected(file),
                Ok((_, Ok(_))) => drop(file),
                Ok((_, Err(error))) => {
                    tracing::debug!(%error, "a control pipe instance's wait for a client ended");
                    drop(file);
                    self.listen();
                }
                Err(connect) => self.accepting = Accepting::Pending { file, connect },
            }
            return;
        }
        let key = completion.key;
        let Some(connection) = self.connections.get_mut(&key) else {
            tracing::debug!(key, "a completion for a control connection that has ended");
            return;
        };
        if connection.writer.owns(completion) {
            if let Err(error) = connection.writer.complete(completion) {
                tracing::debug!(%error, "a control connection's write failed");
            }
        } else if let Reading::InFlight(read) =
            mem::replace(&mut connection.reading, Reading::Ended)
        {
            match read.complete(&connection.file, completion) {
                Ok((slot, Ok(moved))) if moved > 0 => {
                    connection.took(&slot);
                    if matches!(self.life, Life::Serving) && connection.session != Session::Closing
                    {
                        connection.read(slot);
                    }
                }
                Ok((_, ended)) => {
                    if let Err(error) = ended {
                        tracing::debug!(%error, "a control connection's read ended");
                    }
                    connection.writer.close();
                }
                Err(read) => connection.reading = Reading::InFlight(read),
            }
            self.serve(key);
        } else {
            tracing::error!(
                key,
                "a control connection's completion is neither its read's nor its write's"
            );
        }
        self.reap(key);
    }

    /// Drops the connection `key` once it has ended: its read ended and
    /// its writer closed or failed.
    fn reap(&mut self, key: usize) {
        let ended = self.connections.get(&key).is_some_and(|connection| {
            matches!(connection.reading, Reading::Ended)
                && matches!(
                    connection.writer.state(),
                    WriterState::Closed | WriterState::Failed
                )
        });
        if ended && let Some(connection) = self.connections.remove(&key) {
            tracing::debug!(frames = connection.frames, "a control connection ended");
        }
    }

    fn take(&mut self, item: ToPlane) {
        match item {
            ToPlane::Broadcast { frame, audience } => self.broadcast(&frame, audience),
            ToPlane::Answer { ticket, answered } => self.answered(ticket, answered),
            ToPlane::Finish { done } => self.finish(done),
        }
    }

    fn finish(&mut self, done: mpsc::Sender<()>) {
        if let Accepting::Pending { file, connect } = &self.accepting {
            connect.cancel(file);
        }
        for connection in self.connections.values_mut() {
            if let Reading::InFlight(read) = &connection.reading {
                read.cancel(&connection.file);
            }
            connection.writer.close();
        }
        self.life = Life::Finishing { done };
        let keys: Vec<usize> = self.connections.keys().copied().collect();
        for key in keys {
            self.reap(key);
        }
    }

    fn broadcast(&mut self, frame: &Frame, audience: Audience) {
        if matches!(self.life, Life::Finishing { .. }) {
            tracing::debug!("a frame posted after the control plane began to finish is dropped");
            return;
        }
        let line = match line_of(frame) {
            Ok(line) => line,
            Err(error) => {
                tracing::error!(%error, "a control frame could not be encoded");
                return;
            }
        };
        if audience == Audience::Speech
            && let History::Keeping(frames) = &mut self.history
        {
            frames.push(frame.clone());
            if frames.len() >= STARTUP_HISTORY_LIMIT {
                tracing::debug!(
                    "the startup speech history is full with no subscriber; it is no longer kept"
                );
                self.history = History::Dropped;
            }
        }
        for connection in self.connections.values_mut() {
            let wants = match audience {
                Audience::Speech => connection.speech,
                Audience::Events => connection.events,
            };
            if !wants || connection.session == Session::Closing {
                continue;
            }
            if connection.writer.queued() >= OUTBOUND_QUEUE_DEPTH {
                tracing::warn!(
                    frames = connection.frames,
                    "a control subscriber fell {OUTBOUND_QUEUE_DEPTH} frames behind; it is dropped"
                );
                connection.close();
                continue;
            }
            connection.write(line.clone());
        }
        let keys: Vec<usize> = self.connections.keys().copied().collect();
        for key in keys {
            self.reap(key);
        }
    }

    fn answered(&mut self, ticket: Ticket, answered: Answered) {
        if matches!(self.life, Life::Finishing { .. }) {
            tracing::debug!("an answer posted after the control plane began to finish is dropped");
            return;
        }
        let Some(connection) = self.connections.get_mut(&ticket.connection) else {
            tracing::debug!("an answer for a control connection that has ended is dropped");
            return;
        };
        if connection.session != (Session::Answering { to: ticket.request }) {
            tracing::error!(
                ?connection.session,
                request = ticket.request,
                "an answer for a request the control connection is not waiting on"
            );
            return;
        }
        let to = ticket.request;
        let frame = match answered {
            Answered::Given(Answer::Reply(ReplyPayload::Status(status))) => Frame::Reply {
                to,
                payload: ReplyPayload::Status(StatusInfo {
                    active_synth: (self.synth)(),
                    ..status
                }),
            },
            Answered::Given(Answer::Reply(payload)) => Frame::Reply { to, payload },
            Answered::Given(Answer::Error(message)) => Frame::Error { to, message },
            Answered::Abandoned => Frame::Error {
                to,
                message: ABANDONED.to_owned(),
            },
        };
        connection.session = Session::Serving;
        connection.send(&frame);
        self.serve(ticket.connection);
        self.reap(ticket.connection);
    }

    /// Parses the connection's whole lines while its session takes them.
    fn serve(&mut self, key: usize) {
        loop {
            let Some(connection) = self.connections.get_mut(&key) else {
                return;
            };
            if !matches!(connection.session, Session::Greeting | Session::Serving) {
                return;
            }
            let Some(line) = connection.line() else {
                return;
            };
            let envelope: RequestEnvelope = match serde_json::from_slice(&line) {
                Ok(envelope) => envelope,
                Err(error) => {
                    tracing::warn!(%error, "malformed control-plane request; closing connection");
                    connection.close();
                    return;
                }
            };
            self.request(key, envelope);
        }
    }

    fn request(&mut self, key: usize, envelope: RequestEnvelope) {
        let inbox = self.inbox.clone();
        let Some(connection) = self.connections.get_mut(&key) else {
            return;
        };
        let to = envelope.id;
        let reply = |payload| Frame::Reply { to, payload };
        let error = |message: &str| Frame::Error {
            to,
            message: message.to_owned(),
        };
        if connection.session == Session::Greeting {
            if let Request::Hello { protocol_version } = envelope.request {
                connection.session = Session::Serving;
                connection.send(&reply(ReplyPayload::Hello {
                    protocol_version: negotiate_protocol_version(protocol_version),
                }));
            } else {
                connection.send(&error("first request on a connection must be Hello"));
                connection.close();
            }
            return;
        }
        let responder = || {
            Responder::new(
                inbox.clone(),
                Ticket {
                    connection: key,
                    request: to,
                },
            )
        };
        let forwarded = match envelope.request {
            Request::Hello { protocol_version } => {
                connection.send(&reply(ReplyPayload::Hello {
                    protocol_version: negotiate_protocol_version(protocol_version),
                }));
                return;
            }
            Request::SubscribeEvents => {
                connection.events = true;
                connection.send(&reply(ReplyPayload::Ok));
                return;
            }
            Request::SubscribeSpeech => {
                connection.send(&reply(ReplyPayload::Ok));
                let earlier = match mem::replace(&mut self.history, History::Dropped) {
                    History::Keeping(frames) => frames,
                    History::Dropped => Vec::new(),
                };
                tracing::info!(
                    replayed = earlier.len(),
                    "speech subscribed on a control connection"
                );
                for frame in &earlier {
                    connection.send(frame);
                }
                connection.speech = true;
                return;
            }
            Request::SendKeys { keys } => {
                let frame = match send_keys::parse_all(&keys) {
                    Ok(combos) => match send_keys::inject(&combos) {
                        Ok(()) => reply(ReplyPayload::Ok),
                        Err(failed) => error(&failed.to_string()),
                    },
                    Err(message) => error(&message),
                };
                connection.send(&frame);
                return;
            }
            Request::OpenMenu => {
                connection.send(&error(NO_MENU));
                return;
            }
            Request::Latency { .. } => {
                connection.send(&error(NO_LATENCY));
                return;
            }
            Request::DumpRecorder => {
                connection.send(&error(NO_RECORDER));
                return;
            }
            Request::DumpFocus => {
                connection.session = Session::Answering { to };
                Forwarded::DumpFocus(responder())
            }
            Request::Quit => {
                connection.session = Session::Quitting;
                Forwarded::Quit
            }
            Request::Status => {
                connection.session = Session::Answering { to };
                Forwarded::Status(responder())
            }
            Request::AwaitIdle {
                after_input,
                timeout_ms,
            } => {
                connection.session = Session::Answering { to };
                Forwarded::AwaitIdle {
                    after: after_input,
                    within: Duration::from_millis(timeout_ms),
                    reply: responder(),
                }
            }
            Request::DumpTree { locations } => {
                connection.session = Session::Answering { to };
                Forwarded::DumpTree {
                    locations,
                    reply: responder(),
                }
            }
        };
        (self.core)(forwarded);
    }
}

impl Connection {
    /// Reads on with `slot`, taking what completes at once, until a read
    /// waits or the connection's read ends.
    fn read(&mut self, mut slot: PipeIo) {
        loop {
            match slot.read(&self.file) {
                Started::Done(done, moved) if moved > 0 => {
                    self.took(&done);
                    slot = done;
                }
                Started::Done(..) => {
                    self.reading = Reading::Ended;
                    self.writer.close();
                    return;
                }
                Started::Pending(read) => {
                    self.reading = Reading::InFlight(read);
                    return;
                }
                Started::Failed(_, error) => {
                    tracing::debug!(%error, "a control connection's read ended");
                    self.reading = Reading::Ended;
                    self.writer.close();
                    return;
                }
            }
        }
    }

    /// Keeps the bytes `slot` read.
    fn took(&mut self, slot: &PipeIo) {
        match slot.data() {
            Ok(data) => self.bytes.extend_from_slice(data),
            Err(error) => tracing::error!(%error, "a control connection's read"),
        }
    }

    /// The next whole line, without its newline.
    fn line(&mut self) -> Option<Vec<u8>> {
        let end = self.bytes.iter().position(|&byte| byte == b'\n')?;
        let mut line: Vec<u8> = self.bytes.drain(..=end).collect();
        line.pop();
        Some(line)
    }

    fn send(&mut self, frame: &Frame) {
        match line_of(frame) {
            Ok(line) => self.write(line),
            Err(error) => tracing::error!(%error, "a control frame could not be encoded"),
        }
    }

    fn write(&mut self, line: Vec<u8>) {
        match self.writer.send(line) {
            Ok(()) => self.frames = self.frames.saturating_add(1),
            Err(Unsent::Failed(error)) => {
                tracing::debug!(%error, "a control connection's write failed");
                self.close();
            }
            Err(Unsent::Ended) => {
                tracing::debug!("a frame for a control connection that is closing is dropped");
            }
        }
    }

    /// Stops it: its read is cancelled and its writer closed, after the
    /// frames it has queued.
    fn close(&mut self) {
        self.session = Session::Closing;
        if let Reading::InFlight(read) = &self.reading {
            read.cancel(&self.file);
        }
        self.writer.close();
    }
}

/// `frame` as one JSON line.
fn line_of(frame: &Frame) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(frame).map_err(io::Error::other)?;
    line.push(b'\n');
    Ok(line)
}

#[cfg(test)]
mod tests;
