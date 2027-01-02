//! The plane's thread: its connections, each one's reads and writes, and its
//! end.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;
use std::{io, mem};

use verbatim_input::combo::parse_all;
use verbatim_log::{self as log, Category};
use verbatim_pipes::link::{PipeWriter, RootPort, Unsent, Woke, WriterState};
use verbatim_pipes::overlapped::{
    Completion, Connects, InFlight, PipeIo, PortFile, Reads, Started,
};
use verbatim_pipes::port_queue::Poster;
use verbatim_rule_types::ModuleName;

use super::faults::{BuildKind, FAULTS_REFUSED, Injecting, Keyboard, NO_HOOK, injecting};
use super::keys;
use super::pipe::{SecurityDescriptor, pipe_handle};
use super::posting::{Answer, Answered, Audience, Broadcast, Responder, Ticket, ToPlane};
use super::{
    ABANDONED, CoreSink, Forwarded, LATENCY_KEPT, OUTBOUND_QUEUE_DEPTH, READ_SIZE,
    STARTUP_HISTORY_LIMIT, no_module_name,
};
use crate::protocol::{
    Asked, Frame, LatencyRecord, PROTOCOL_VERSION, Read, ReloadOf, ReplyPayload, Request,
    RequestEnvelope, StatusInfo,
};

/// The plane's records, its thread's alone.
pub(super) struct Plane {
    pub(super) port: RootPort<ToPlane>,
    pub(super) name: String,
    pub(super) security: SecurityDescriptor,
    pub(super) inbox: Poster<ToPlane>,
    pub(super) accepting: Accepting,
    /// Keyed by the port key of the connection's file, which is never
    /// given twice.
    pub(super) connections: BTreeMap<usize, Connection>,
    pub(super) history: History,
    pub(super) life: Life,
    pub(super) core: CoreSink,
    /// Whether Core installed its keyboard hook, as Core told the plane
    /// at its start.
    pub(super) keyboard: Keyboard,
    pub(super) synthesizer: Synthesizer,
    /// The newest [`LATENCY_KEPT`] finished latency records, oldest first.
    pub(super) latency: VecDeque<LatencyRecord>,
}

/// The synthesizer a `Status` reply names.
pub(super) enum Synthesizer {
    /// None has been told: the reply names none.
    NotStarted,
    /// The one that runs, by its id.
    Running(String),
}

/// The pipe instance waiting for its client.
pub(super) enum Accepting {
    Pending {
        file: PortFile,
        connect: InFlight<PortFile, Connects>,
    },
    Stopped,
}

/// The speech frames posted before the first speech subscription, for it.
pub(super) enum History {
    Keeping(Vec<Frame>),
    Dropped,
}

pub(super) enum Life {
    Serving,
    Finishing,
}

/// One client's connection: its read and its writer, one record, so
/// neither outlives the other.
pub(super) struct Connection {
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
    /// `Quit`, or a debug build's `InjectFault`, was sent: the
    /// connection's end as Core's process ends answers it, and no further
    /// line is read.
    Ending,
    /// It is closing: a malformed line, a first request not `Hello`, or a
    /// subscriber fallen behind. Nothing more is parsed or written.
    Closing,
}

impl Plane {
    /// The plane of the pipe `name`, which takes no client before
    /// [`accept`](Self::accept).
    pub(super) fn new(
        port: RootPort<ToPlane>,
        name: String,
        security: SecurityDescriptor,
        keyboard: Keyboard,
        core: CoreSink,
    ) -> Self {
        Self {
            inbox: port.inbox(),
            port,
            name,
            security,
            accepting: Accepting::Stopped,
            connections: BTreeMap::new(),
            history: History::Keeping(Vec::new()),
            life: Life::Serving,
            core,
            keyboard,
            synthesizer: Synthesizer::NotStarted,
            latency: VecDeque::with_capacity(LATENCY_KEPT),
        }
    }

    pub(super) fn run(&mut self) {
        loop {
            match self.port.wait(None) {
                Ok(Woke::Io(completion)) => self.completed(&completion),
                Ok(Woke::Item(item)) => self.take(item),
                // No wait has a timeout, so none runs out; but the port
                // says so, and nothing is to be done.
                Ok(Woke::Due) => {}
                Err(error) => {
                    log::error!(Category::Control, %error, "the control plane's port wait failed");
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
        matches!(self.life, Life::Finishing)
    }

    /// Waits for a client on the instance `file`, or, where that fails, on a new one:
    /// it fails for a client that connected to `file` and left before the wait. Only a
    /// failure to make an instance ends the accepting.
    pub(super) fn accept(&mut self, mut file: PortFile) {
        loop {
            match PipeIo::new(0).connect(&file) {
                Started::Pending(connect) => {
                    self.accepting = Accepting::Pending { file, connect };
                    return;
                }
                Started::Done(..) => {
                    self.accepting = Accepting::Stopped;
                    self.connected(file);
                    return;
                }
                Started::Failed(_, error) => {
                    log::handled!(
                        Category::Control,
                        %error, "a control pipe instance could not wait for a client"
                    );
                }
            }
            let Some(next) = self.instance() else {
                self.accepting = Accepting::Stopped;
                return;
            };
            // The last is dropped only now, so that the pipe never has no instance, for
            // which a client would be told that it does not exist.
            file = next;
        }
    }

    /// A client connected to `file`: a new instance waits for the next
    /// client first, then `file` becomes a connection. In that order
    /// because the connection's first read can complete at once, with a
    /// request the client wrote as it opened, and be answered before this
    /// returns: a client that opens its next connection on that answer
    /// would otherwise find no instance waiting, and be refused with
    /// `ERROR_PIPE_BUSY`.
    pub(super) fn connected(&mut self, file: PortFile) {
        self.listen();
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
                // Its read may have ended at once, which brings no completion.
                self.reap(key);
            }
            Err(error) => {
                log::error!(
                    Category::Control,
                    %error, "a control connection's handle could not be duplicated; it is closed"
                );
            }
        }
    }

    /// Waits for the next client on a new instance.
    fn listen(&mut self) {
        if let Some(file) = self.instance() {
            self.accept(file);
        }
    }

    /// A new instance for the next client: none once the plane is finishing, or where
    /// it cannot be made.
    fn instance(&mut self) -> Option<PortFile> {
        if matches!(self.life, Life::Finishing) {
            return None;
        }
        let made = pipe_handle(&self.name, &self.security, false)
            .and_then(|handle| self.port.associate(handle));
        match made {
            Ok(file) => Some(file),
            Err(error) => {
                log::error!(
                    Category::Control,
                    %error, "a control pipe instance could not be made; accepting stops"
                );
                None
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
                    if matches!(self.life, Life::Serving) {
                        log::handled!(
                            Category::Control,
                            %error, "a control pipe instance's wait for a client failed"
                        );
                    } else {
                        log::debug!(
                            Category::Control,
                            %error, "a control pipe instance's wait for a client ended"
                        );
                    }
                    // The new one first, as in `accept`.
                    self.listen();
                    drop(file);
                }
                Err(connect) => self.accepting = Accepting::Pending { file, connect },
            }
            return;
        }
        let key = completion.key;
        let Some(connection) = self.connections.get_mut(&key) else {
            log::debug!(
                Category::Control,
                key,
                "a completion for a control connection that has ended"
            );
            return;
        };
        if connection.writer.owns(completion) {
            if let Err(error) = connection.writer.complete(completion) {
                log::handled!(Category::Control, %error, "a control connection's write failed");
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
                        log_read_ended(&error, connection.session);
                    }
                    connection.writer.close();
                }
                Err(read) => connection.reading = Reading::InFlight(read),
            }
            self.serve(key);
        } else {
            log::error!(
                Category::Control,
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
            log::debug!(
                Category::Control,
                frames = connection.frames,
                "a control connection ended"
            );
        }
    }

    fn take(&mut self, item: ToPlane) {
        match item {
            ToPlane::Broadcast(Broadcast { frame, audience }) => self.broadcast(&frame, audience),
            ToPlane::Answer { ticket, answered } => self.answered(ticket, answered),
            ToPlane::Synthesizer(id) => self.synthesizer = Synthesizer::Running(id),
            ToPlane::Latency(record) => {
                if self.latency.len() == LATENCY_KEPT {
                    self.latency.pop_front();
                }
                self.latency.push_back(record);
            }
            ToPlane::Finish => self.finish(),
        }
    }

    fn finish(&mut self) {
        if let Accepting::Pending { file, connect } = &self.accepting {
            connect.cancel(file);
        }
        for connection in self.connections.values_mut() {
            if let Reading::InFlight(read) = &connection.reading {
                read.cancel(&connection.file);
            }
            connection.writer.close();
        }
        self.life = Life::Finishing;
        let keys: Vec<usize> = self.connections.keys().copied().collect();
        for key in keys {
            self.reap(key);
        }
    }

    fn broadcast(&mut self, frame: &Frame, audience: Audience) {
        if matches!(self.life, Life::Finishing) {
            log::debug!(
                Category::Control,
                "a frame posted after the control plane began to finish is dropped"
            );
            return;
        }
        let kept = audience == Audience::Speech && matches!(self.history, History::Keeping(_));
        let mut connections = self.connections.values();
        if !kept && !connections.any(|connection| connection.takes(audience)) {
            // Most entries start with no one watching: nothing is encoded.
            return;
        }
        let line = match line_of(frame) {
            Ok(line) => line,
            Err(error) => {
                log::error!(Category::Control, %error, "a control frame could not be encoded");
                return;
            }
        };
        if audience == Audience::Speech
            && let History::Keeping(frames) = &mut self.history
        {
            frames.push(frame.clone());
            if frames.len() >= STARTUP_HISTORY_LIMIT {
                log::debug!(
                    Category::Control,
                    "the startup speech history is full with no subscriber; it is no longer kept"
                );
                self.history = History::Dropped;
            }
        }
        for connection in self.connections.values_mut() {
            if !connection.takes(audience) {
                continue;
            }
            if connection.writer.queued() >= OUTBOUND_QUEUE_DEPTH {
                log::handled!(
                    Category::Control,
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
        if matches!(self.life, Life::Finishing) {
            log::debug!(
                Category::Control,
                "an answer posted after the control plane began to finish is dropped"
            );
            return;
        }
        let Some(connection) = self.connections.get_mut(&ticket.connection) else {
            log::debug!(
                Category::Control,
                "an answer for a control connection that has ended is dropped"
            );
            return;
        };
        match connection.session {
            Session::Answering { to } if to == ticket.request => {}
            Session::Closing => {
                log::debug!(
                    Category::Control,
                    "an answer for a control connection that is closing is dropped"
                );
                return;
            }
            session @ (Session::Greeting
            | Session::Serving
            | Session::Answering { .. }
            | Session::Ending) => {
                log::error!(
                    Category::Control,
                    ?session,
                    request = ticket.request,
                    "an answer for a request the control connection is not waiting on"
                );
                return;
            }
        }
        let to = ticket.request;
        let frame = match answered {
            Answered::Given(Answer::Status(status)) => Frame::Reply {
                to,
                payload: ReplyPayload::Status(StatusInfo {
                    pid: status.pid,
                    version: status.version,
                    active_synth: match &self.synthesizer {
                        Synthesizer::NotStarted => None,
                        Synthesizer::Running(id) => Some(id.clone()),
                    },
                    outposts: status.outposts,
                    ready: status.ready,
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
                    log::handled!(
                        Category::Control,
                        %error, "malformed control-plane request; closing connection"
                    );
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
                if let Err(refused) = hello(protocol_version) {
                    connection.send(&error(&refused));
                    connection.close();
                    return;
                }
                connection.session = Session::Serving;
                connection.send(&reply(ReplyPayload::Hello { protocol_version }));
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
        let asked = match envelope.request {
            Request::Hello { protocol_version } => {
                match hello(protocol_version) {
                    Ok(()) => connection.send(&reply(ReplyPayload::Hello { protocol_version })),
                    Err(refused) => {
                        connection.send(&error(&refused));
                        connection.close();
                    }
                }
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
                log::debug!(
                    Category::Control,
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
                let frame = match parse_all(&keys) {
                    Ok(combos) => match keys::press(&combos) {
                        Ok(()) => reply(ReplyPayload::Ok),
                        Err(failed) => error(&failed.to_string()),
                    },
                    Err(message) => error(&message),
                };
                connection.send(&frame);
                return;
            }
            Request::OpenMenu => {
                connection.session = Session::Answering { to };
                Asked::OpenMenu(responder())
            }
            Request::Latency { last_n } => {
                let last_n = usize::try_from(last_n).unwrap_or(usize::MAX);
                let newest = self.latency.iter().rev().take(last_n);
                let records = newest.cloned().collect();
                connection.send(&reply(ReplyPayload::Latency(records)));
                return;
            }
            Request::DumpRecorder => {
                connection.session = Session::Answering { to };
                Asked::DumpRecorder(responder())
            }
            Request::StartRecording { folder, video } => {
                connection.session = Session::Answering { to };
                Asked::StartRecording {
                    folder,
                    video,
                    reply: responder(),
                }
            }
            Request::StopRecording => {
                connection.session = Session::Answering { to };
                Asked::StopRecording(responder())
            }
            Request::DumpFocus => {
                connection.session = Session::Answering { to };
                Asked::Read(Read::Focus(responder()))
            }
            Request::DumpQueue => {
                connection.session = Session::Answering { to };
                Asked::Read(Read::Queue(responder()))
            }
            Request::Quit => {
                connection.session = Session::Ending;
                Asked::Quit
            }
            Request::InjectFault { fault } => {
                match injecting(fault, BuildKind::THIS, self.keyboard) {
                    Injecting::Refused => {
                        connection.send(&error(FAULTS_REFUSED));
                        return;
                    }
                    Injecting::NoHook => {
                        connection.send(&error(NO_HOOK));
                        return;
                    }
                    // The hook panics at the key, before it decides it, and
                    // restarts Core: no message of the plane's reaches its
                    // thread.
                    Injecting::Hook => {
                        match keys::press_fault_key() {
                            Ok(()) => connection.session = Session::Ending,
                            Err(failed) => connection.send(&error(&failed.to_string())),
                        }
                        return;
                    }
                    Injecting::Core(fault) => {
                        connection.session = Session::Ending;
                        Asked::InjectFault(fault)
                    }
                }
            }
            Request::Status => {
                connection.session = Session::Answering { to };
                Asked::Read(Read::Status(responder()))
            }
            Request::AwaitIdle {
                after_input,
                timeout_us,
            } => {
                connection.session = Session::Answering { to };
                Asked::AwaitIdle {
                    after: after_input,
                    within: Duration::from_micros(timeout_us),
                    reply: responder(),
                }
            }
            Request::ReloadRules { of } => {
                let of = match of {
                    ReloadOf::All => ReloadOf::All,
                    ReloadOf::Module(name) => {
                        let Some(name) = ModuleName::new(&name) else {
                            connection.send(&error(&no_module_name(&name)));
                            return;
                        };
                        ReloadOf::Module(name)
                    }
                };
                connection.session = Session::Answering { to };
                Asked::ReloadRules {
                    of,
                    reply: responder(),
                }
            }
            Request::DumpTree { locations } => {
                connection.session = Session::Answering { to };
                Asked::DumpTree {
                    locations,
                    reply: responder(),
                }
            }
        };
        (self.core)(Forwarded::Asked(asked));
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
                    log_read_ended(&error, self.session);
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
            Err(error) => log::error!(Category::Control, %error, "a control connection's read"),
        }
    }

    /// The next whole line, without its newline.
    fn line(&mut self) -> Option<Vec<u8>> {
        let end = self.bytes.iter().position(|&byte| byte == b'\n')?;
        let mut line: Vec<u8> = self.bytes.drain(..=end).collect();
        line.pop();
        Some(line)
    }

    /// Whether it is written the frames broadcast to `audience`.
    fn takes(&self, audience: Audience) -> bool {
        let subscribed = match audience {
            Audience::Speech => self.speech,
            Audience::Events => self.events,
        };
        subscribed && self.session != Session::Closing
    }

    fn send(&mut self, frame: &Frame) {
        match line_of(frame) {
            Ok(line) => self.write(line),
            Err(error) => log::error!(
                Category::Control,
                %error, "a control frame could not be encoded"
            ),
        }
    }

    fn write(&mut self, line: Vec<u8>) {
        match self.writer.send(line) {
            Ok(()) => self.frames = self.frames.saturating_add(1),
            Err(Unsent::Failed(error)) => {
                log::handled!(Category::Control, %error, "a control connection's write failed");
                self.close();
            }
            Err(Unsent::Ended) => {
                log::debug!(
                    Category::Control,
                    "a frame for a control connection that is closing is dropped"
                );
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

/// Whether the plane speaks the version a client's `Hello` names: only its
/// own, [`PROTOCOL_VERSION`], since it writes no other version's
/// vocabulary; any other is refused, with why.
fn hello(client_version: u32) -> Result<(), String> {
    if client_version == PROTOCOL_VERSION {
        Ok(())
    } else {
        Err(format!(
            "this plane speaks control protocol version {PROTOCOL_VERSION}, not {client_version}"
        ))
    }
}

/// Logs a read that ended with `error`: as routine when the client left, or
/// when the plane cancelled it, its session closing; else as a failure.
fn log_read_ended(error: &io::Error, session: Session) {
    if session == Session::Closing || error.kind() == io::ErrorKind::BrokenPipe {
        log::debug!(Category::Control, %error, "a control connection's read ended");
    } else {
        log::handled!(Category::Control, %error, "a control connection's read failed");
    }
}

#[cfg(test)]
/// The job of every event frame a plane of this process has encoded.
pub(super) static EVENTS_ENCODED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// `frame` as one JSON line.
fn line_of(frame: &Frame) -> io::Result<Vec<u8>> {
    #[cfg(test)]
    if let Frame::JobStarted { job, .. } = frame {
        EVENTS_ENCODED.lock().expect("held").push(job.clone());
    }
    let mut line = serde_json::to_vec(frame).map_err(io::Error::other)?;
    line.push(b'\n');
    Ok(line)
}
