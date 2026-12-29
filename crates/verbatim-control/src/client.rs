//! A client connection to Verbatim's control plane: the `Hello` handshake, correlation-id reply matching, and a
//! transport that is either the well-known named pipe or a TCP socket.
//!
//! Single-threaded by design — one call to [`Client::request`] or
//! [`Client::next_frame`] at a time — which is why sharing the underlying
//! handle between the reader and a fresh writer via `try_clone` is safe
//! here, unlike the server's overlapped-I/O pipe (see `server`'s module
//! doc). The one exception is [`Client::split`], which only a TCP
//! transport allows: a socket serves a read on one thread and a write on
//! another at once, where a synchronous pipe handle serializes them, so a
//! write would wait for a pending read to finish.

use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_PIPE_BUSY, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, SECURITY_IDENTIFICATION};
use windows::Win32::System::Pipes::{GetNamedPipeServerProcessId, WaitNamedPipeW};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::core::HSTRING;

use crate::protocol::{
    Frame, MessageReader, PIPE_NAME, PROTOCOL_VERSION, ReplyPayload, Request, RequestEnvelope,
    write_message,
};

/// The two transports a [`Client`] can speak: the local named pipe, or a
/// TCP socket that carries the control protocol. Verbatim itself never
/// listens on TCP; the one such socket in this workspace is the test
/// agent's control tunnel, handed over with [`Client::from_tcp_stream`].
enum Transport {
    Pipe(File),
    Tcp(TcpStream),
}

impl Transport {
    fn try_clone(&self) -> io::Result<Self> {
        match self {
            Self::Pipe(file) => file.try_clone().map(Self::Pipe),
            Self::Tcp(stream) => stream.try_clone().map(Self::Tcp),
        }
    }
}

impl Read for Transport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Pipe(file) => file.read(buf),
            Self::Tcp(stream) => stream.read(buf),
        }
    }
}

impl Write for Transport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Pipe(file) => file.write(buf),
            Self::Tcp(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Pipe(file) => file.flush(),
            Self::Tcp(stream) => stream.flush(),
        }
    }
}

/// An open connection to Verbatim's control plane, past the `Hello`
/// handshake.
pub struct Client {
    sender: Sender,
    receiver: Receiver,
}

/// The writing half of a [`Client`] on a TCP transport, from
/// [`Client::split`]: sends requests while the [`Receiver`] reads on
/// another thread.
pub struct Sender {
    writer: Transport,
    next_id: u64,
}

/// The reading half of a [`Client`] on a TCP transport, from
/// [`Client::split`]: reads frames while the [`Sender`] writes on another
/// thread.
pub struct Receiver {
    /// A [`MessageReader`] because a TCP transport may carry a read timeout
    /// (the end-to-end suite sets one): a timeout partway through a frame
    /// must not lose the part already read.
    reader: MessageReader<BufReader<Transport>>,
}

impl Sender {
    /// Sends one request without waiting for its reply, and returns the id
    /// its reply will carry, as [`Client::send`] does.
    ///
    /// # Errors
    ///
    /// Returns an error if writing fails.
    pub fn send(&mut self, request: Request) -> io::Result<u64> {
        let id = self.next_id;
        // A u64 counted once per request never wraps in practice, so each
        // request's id is unique.
        self.next_id = self.next_id.wrapping_add(1);
        write_message(&mut self.writer, &RequestEnvelope { id, request })?;
        Ok(id)
    }

    /// Shuts the connection down in both directions, so a read pending
    /// on the [`Receiver`], on any thread, returns at once with an error.
    ///
    /// # Errors
    ///
    /// Returns an error if the socket refuses the shutdown, as one already
    /// closed does.
    pub fn shutdown(&self) -> io::Result<()> {
        match &self.writer {
            Transport::Tcp(stream) => stream.shutdown(Shutdown::Both),
            Transport::Pipe(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "only a split, TCP control connection is shut down",
            )),
        }
    }
}

impl Receiver {
    /// Reads the next frame of any kind, as [`Client::next_frame`] does.
    ///
    /// # Errors
    ///
    /// As [`Client::next_frame`].
    pub fn next_frame(&mut self) -> io::Result<Frame> {
        self.reader.read()?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Verbatim closed the connection",
            )
        })
    }
}

impl Client {
    /// Opens the well-known control pipe and completes the `Hello`
    /// handshake.
    ///
    /// # Errors
    ///
    /// Returns an error with a clear message if Verbatim is not running
    /// (the pipe does not exist), or if the handshake fails or is refused.
    pub fn connect_pipe() -> io::Result<Self> {
        Self::connect_pipe_named(PIPE_NAME)
    }

    /// Opens `pipe_name` and completes the `Hello` handshake; the override
    /// point tests use to avoid contending with a real, already-running
    /// Verbatim instance.
    ///
    /// # Errors
    ///
    /// Returns an error with a clear message if the pipe does not exist, or
    /// if the handshake fails or is refused.
    pub fn connect_pipe_named(pipe_name: &str) -> io::Result<Self> {
        let file = open_pipe(pipe_name, Io::Blocking)?;
        Self::handshake(Transport::Pipe(file))
    }

    /// Connects to `addr` over TCP and completes the `Hello` handshake at
    /// once, so `addr` must speak the control protocol from the first byte.
    /// Verbatim never listens on TCP, and the test agent speaks its own
    /// protocol until a tunnel is opened, so reaching a Verbatim through the
    /// agent goes through [`Client::from_tcp_stream`] instead.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection cannot be established, or the
    /// handshake fails or is refused.
    pub fn connect_tcp<A: ToSocketAddrs>(addr: A) -> io::Result<Self> {
        let stream = TcpStream::connect(addr)?;
        Self::handshake(Transport::Tcp(stream))
    }

    /// Wraps an already-connected `TcpStream` and completes the `Hello`
    /// handshake, instead of dialing a fresh connection. The seam a
    /// tunneled connection needs: the same socket first speaks a
    /// different protocol (the test agent's, to reach `OpenControlTunnel`),
    /// and only after that handoff does it start speaking the control
    /// protocol from this constructor onward, with no reconnect.
    ///
    /// # Errors
    ///
    /// Returns an error if the handshake fails or is refused.
    pub fn from_tcp_stream(stream: TcpStream) -> io::Result<Self> {
        Self::handshake(Transport::Tcp(stream))
    }

    fn handshake(transport: Transport) -> io::Result<Self> {
        let reader = MessageReader::new(BufReader::new(transport.try_clone()?));
        let mut client = Self {
            sender: Sender {
                writer: transport,
                next_id: 1,
            },
            receiver: Receiver { reader },
        };

        match client.request(Request::Hello {
            protocol_version: PROTOCOL_VERSION,
        })? {
            Frame::Reply {
                payload: ReplyPayload::Hello { protocol_version },
                ..
            } if protocol_version == PROTOCOL_VERSION => Ok(client),
            Frame::Reply {
                payload: ReplyPayload::Hello { protocol_version },
                ..
            } => Err(io::Error::other(format!(
                "Hello was answered for control protocol version {protocol_version}, not {PROTOCOL_VERSION}"
            ))),
            Frame::Error { message, .. } => {
                Err(io::Error::other(format!("Hello was refused: {message}")))
            }
            other @ (Frame::Reply { .. }
            | Frame::JobStarted { .. }
            | Frame::SpeechQueued { .. }
            | Frame::SpeechStarted { .. }
            | Frame::SpeechEnded { .. }
            | Frame::OutpostEnded { .. }
            | Frame::Sound { .. }
            | Frame::SpeechPaused { .. }) => Err(io::Error::other(format!(
                "unexpected reply to Hello: {other:?}"
            ))),
        }
    }

    /// Sends one request and waits for its matching reply or error,
    /// discarding every other frame that arrives first, including event and
    /// speech frames on a connection that has subscribed to them.
    ///
    /// # Errors
    ///
    /// Returns an error if writing fails, the connection closes before a
    /// matching reply arrives, or a message fails to parse.
    pub fn request(&mut self, request: Request) -> io::Result<Frame> {
        let id = self.sender.send(request)?;
        loop {
            match self.next_frame()? {
                frame @ (Frame::Reply { to, .. } | Frame::Error { to, .. }) if to == id => {
                    return Ok(frame);
                }
                Frame::Reply { .. }
                | Frame::Error { .. }
                | Frame::JobStarted { .. }
                | Frame::SpeechQueued { .. }
                | Frame::SpeechStarted { .. }
                | Frame::SpeechEnded { .. }
                | Frame::OutpostEnded { .. }
                | Frame::Sound { .. }
                | Frame::SpeechPaused { .. } => {}
            }
        }
    }

    /// Sends one request without waiting for its reply, and returns the id
    /// its reply will carry: for a subscribed connection that reads its
    /// frames with [`Client::next_frame`] and must not lose any of them
    /// while it waits, such as the end-to-end harness's speech connection
    /// asking whether Verbatim is idle.
    ///
    /// # Errors
    ///
    /// Returns an error if writing fails.
    pub fn send(&mut self, request: Request) -> io::Result<u64> {
        self.sender.send(request)
    }

    /// Sets the read timeout of a TCP transport, which every later read
    /// observes; a pipe transport has none, and is left as it is.
    ///
    /// # Errors
    ///
    /// Returns an error if the socket refuses the timeout.
    pub fn set_read_timeout(&self, timeout: Option<std::time::Duration>) -> io::Result<()> {
        // The reader reads through its own duplicate of the socket's
        // handle, whose timeout is its own.
        for transport in [
            &self.sender.writer,
            self.receiver.reader.get_ref().get_ref(),
        ] {
            if let Transport::Tcp(stream) = transport {
                stream.set_read_timeout(timeout)?;
            }
        }
        Ok(())
    }

    /// Reads the next frame of any kind, for subscription loops
    /// (`watch-events`, `watch-speech`).
    ///
    /// # Errors
    ///
    /// Returns an error if the connection closes or a message fails to
    /// parse, or if a read timeout set on the transport expires; after a
    /// timeout, calling this again continues the frame it was partway
    /// through.
    pub fn next_frame(&mut self) -> io::Result<Frame> {
        self.receiver.next_frame()
    }

    /// Splits a client on a TCP transport into its writing half and its
    /// reading half, for a subscribed connection that reads its frames on
    /// a thread of their own and sends requests from another, such as the
    /// end-to-end harness's speech connection. A read timeout already set
    /// stays on both halves; any frame already read ahead stays with the
    /// [`Receiver`].
    ///
    /// # Errors
    ///
    /// Returns `Unsupported` for a pipe transport, whose synchronous handle
    /// would hold a write until a pending read finished.
    pub fn split(self) -> io::Result<(Sender, Receiver)> {
        match &self.sender.writer {
            Transport::Tcp(_) => Ok((self.sender, self.receiver)),
            Transport::Pipe(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "only a TCP control connection can be split",
            )),
        }
    }
}

/// Turns a [`Frame::Error`] into a plain `Err`, passing replies through
/// unchanged.
///
/// # Errors
///
/// Returns an error if the frame is a [`Frame::Error`].
pub fn ok_or_error(frame: Frame) -> io::Result<Frame> {
    match frame {
        Frame::Error { message, .. } => Err(io::Error::other(message)),
        reply @ (Frame::Reply { .. }
        | Frame::JobStarted { .. }
        | Frame::SpeechQueued { .. }
        | Frame::SpeechStarted { .. }
        | Frame::SpeechEnded { .. }
        | Frame::OutpostEnded { .. }
        | Frame::Sound { .. }
        | Frame::SpeechPaused { .. }) => Ok(reply),
    }
}

/// How long a client waits for a free instance of the control pipe while
/// every instance is busy: the plane makes its next instance as it takes a
/// connection, so a free one comes within the plane's turn.
const BUSY_BOUND: Duration = Duration::from_secs(5);

/// Opens the client end of `pipe_name` for overlapped reads and writes, as
/// a relay of the control protocol's bytes needs, with the same wait for a
/// busy pipe and the same session check as [`Client::connect_pipe_named`],
/// and no handshake: the relayed client makes its own.
///
/// # Errors
///
/// Returns an error with a clear message if the pipe does not exist or
/// stays busy, or if its server runs in another Windows session.
pub fn open_relayed_pipe(pipe_name: &str) -> io::Result<OwnedHandle> {
    open_pipe(pipe_name, Io::Overlapped).map(OwnedHandle::from)
}

/// How a client end of the control pipe is read and written.
#[derive(Clone, Copy, Debug)]
enum Io {
    /// One operation at a time, as a [`Client`] makes them.
    Blocking,
    /// Overlapped, so that one thread reads while another writes.
    Overlapped,
}

/// Opens the client end of `pipe_name`, the one open of the control pipe
/// every client goes through, and checks that it is served in this
/// session.
fn open_pipe(pipe_name: &str, io: Io) -> io::Result<File> {
    let file = open_free_instance(pipe_name, io).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "Verbatim is not running (could not open the control pipe at {pipe_name}: {error})"
            ),
        )
    })?;
    check_same_session(&file, pipe_name)?;
    Ok(file)
}

/// [`open_pipe`]'s open. While every instance is busy, it waits with
/// `WaitNamedPipeW` for one to listen and opens again, as Microsoft's
/// named pipe client does
/// (<https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-client>),
/// all within [`BUSY_BOUND`], since another client may take the instance
/// first.
fn open_free_instance(pipe_name: &str, io: Io) -> io::Result<File> {
    let began = Instant::now();
    let wide = HSTRING::from(pipe_name);
    let flags = match io {
        Io::Blocking => 0,
        Io::Overlapped => FILE_FLAG_OVERLAPPED.0,
    };
    loop {
        let opened = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(flags)
            // The server may learn who the client is, never act as it: a
            // pipe of the same name created by someone else must not be
            // able to impersonate the caller. (Setting these flags also
            // sets SECURITY_SQOS_PRESENT.)
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(pipe_name);
        let busy = match opened {
            Err(error) if error.raw_os_error() == i32::try_from(ERROR_PIPE_BUSY.0).ok() => error,
            other => return other,
        };
        let left = BUSY_BOUND.saturating_sub(began.elapsed());
        let Ok(millis @ 1..) = u32::try_from(left.as_millis()) else {
            return Err(busy);
        };
        // SAFETY: a valid, NUL-terminated name that outlives the call.
        if let Err(error) = unsafe { WaitNamedPipeW(&wide, millis) }.ok() {
            // A timeout, or a pipe gone meanwhile: the next open says which.
            drop(error);
        }
    }
}

/// [`require_same_session`] for a pipe opened as a [`File`].
fn check_same_session(pipe: &File, pipe_name: &str) -> io::Result<()> {
    require_same_session(HANDLE(pipe.as_raw_handle()), pipe_name)
}

/// Fails unless the process serving the client end `handle` of the pipe
/// `pipe_name` runs in this process's Windows session. The pipe's name is
/// shared by every session on the machine, so one created by another
/// logged-on user must not receive a client's requests. [`open_pipe`]
/// checks it for every client before anything is sent.
///
/// # Errors
///
/// Returns `PermissionDenied` when the server is in another session, or the
/// error from reading either process's session.
fn require_same_session(handle: HANDLE, pipe_name: &str) -> io::Result<()> {
    let mut server_pid = 0u32;
    // SAFETY: `handle` is an open client end of a pipe, which the caller
    // keeps alive for the call; `server_pid` is a valid out pointer.
    unsafe { GetNamedPipeServerProcessId(handle, &raw mut server_pid) }
        .map_err(io::Error::other)?;
    let session_of = |pid: u32| -> io::Result<u32> {
        let mut session = 0u32;
        // SAFETY: a process id and a valid out pointer.
        unsafe { ProcessIdToSessionId(pid, &raw mut session) }.map_err(io::Error::other)?;
        Ok(session)
    };
    let ours = session_of(std::process::id())?;
    let theirs = session_of(server_pid)?;
    if ours == theirs {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "the control pipe at {pipe_name} is served by process {server_pid} in session {theirs}, not this session ({ours})"
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread;

    use super::*;
    use crate::protocol::read_message;

    /// A minimal fake server (`Hello` then always `Ok`) so this test
    /// exercises `Client`'s TCP transport and framing end to end without a
    /// real Verbatim instance.
    #[test]
    fn client_connects_and_round_trips_over_tcp() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binds an ephemeral port");
        let addr = listener.local_addr().expect("has a local address");

        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accepts one connection");
            let mut reader = BufReader::new(stream.try_clone().expect("clones the stream"));
            let mut writer = stream;
            let hello: RequestEnvelope = read_message(&mut reader)
                .expect("reads")
                .expect("not end of stream");
            let Request::Hello { .. } = hello.request else {
                panic!("expected Hello first");
            };
            write_message(
                &mut writer,
                &Frame::Reply {
                    to: hello.id,
                    payload: ReplyPayload::Hello {
                        protocol_version: PROTOCOL_VERSION,
                    },
                },
            )
            .expect("writes Hello reply");

            let second: RequestEnvelope = read_message(&mut reader)
                .expect("reads")
                .expect("not end of stream");
            write_message(
                &mut writer,
                &Frame::Reply {
                    to: second.id,
                    payload: ReplyPayload::Ok,
                },
            )
            .expect("writes second reply");
        });

        let mut client = Client::connect_tcp(addr).expect("connects and completes Hello");
        let reply = ok_or_error(client.request(Request::OpenMenu).expect("sends a request"))
            .expect("not an error");
        assert_eq!(
            reply,
            Frame::Reply {
                to: 2,
                payload: ReplyPayload::Ok,
            }
        );

        server.join().expect("server thread does not panic");
    }

    /// A `Hello` answered for another version is refused by the client,
    /// which speaks only its own.
    #[test]
    fn a_hello_answered_for_another_version_is_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binds an ephemeral port");
        let addr = listener.local_addr().expect("has a local address");
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accepts one connection");
            let mut reader = BufReader::new(stream.try_clone().expect("clones the stream"));
            let mut writer = stream;
            let hello: RequestEnvelope = read_message(&mut reader)
                .expect("reads")
                .expect("not end of stream");
            write_message(
                &mut writer,
                &Frame::Reply {
                    to: hello.id,
                    payload: ReplyPayload::Hello {
                        protocol_version: PROTOCOL_VERSION - 1,
                    },
                },
            )
            .expect("writes Hello reply");
        });
        let Err(refused) = Client::connect_tcp(addr) else {
            panic!("a client of another version connected");
        };
        assert_eq!(
            refused.to_string(),
            format!(
                "Hello was answered for control protocol version {}, not {PROTOCOL_VERSION}",
                PROTOCOL_VERSION - 1
            )
        );
        server.join().expect("server thread does not panic");
    }

    /// A split client's halves work from two threads: the receiver reads,
    /// on a thread of its own, the reply to a request the sender sends,
    /// and a read left pending, which the server never answers, ends with
    /// an error once the sender shuts the connection down. The fake server
    /// answers `Hello` and the one request after it, then waits for the
    /// connection to end.
    #[test]
    fn a_split_client_sends_while_its_receiver_reads_and_shuts_down() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binds an ephemeral port");
        let addr = listener.local_addr().expect("has a local address");
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accepts one connection");
            let mut reader = BufReader::new(stream.try_clone().expect("clones the stream"));
            let mut writer = stream;
            for _ in 0..2 {
                let envelope: RequestEnvelope = read_message(&mut reader)
                    .expect("reads")
                    .expect("not end of stream");
                let payload = match envelope.request {
                    Request::Hello { .. } => ReplyPayload::Hello {
                        protocol_version: PROTOCOL_VERSION,
                    },
                    Request::Status
                    | Request::SubscribeEvents
                    | Request::SubscribeSpeech
                    | Request::OpenMenu
                    | Request::SendKeys { .. }
                    | Request::Latency { .. }
                    | Request::DumpTree { .. }
                    | Request::DumpRecorder
                    | Request::StartRecording { .. }
                    | Request::StopRecording
                    | Request::AwaitIdle { .. }
                    | Request::DumpFocus
                    | Request::DumpQueue
                    | Request::ReloadRules { .. } => ReplyPayload::Ok,
                    Request::Quit | Request::InjectFault { .. } => {
                        panic!("the test sends no Quit and no fault, which have no reply")
                    }
                };
                write_message(
                    &mut writer,
                    &Frame::Reply {
                        to: envelope.id,
                        payload,
                    },
                )
                .expect("writes a reply");
            }
            let after: Option<RequestEnvelope> = read_message(&mut reader).expect("reads");
            assert!(after.is_none(), "nothing follows the request");
        });

        let client = Client::connect_tcp(addr).expect("connects and completes Hello");
        let (mut sender, mut receiver) = client.split().expect("a TCP client splits");
        let (replies, reply) = std::sync::mpsc::channel();
        let reading = thread::spawn(move || {
            replies
                .send(receiver.next_frame().expect("reads the reply"))
                .expect("the test takes the reply");
            receiver.next_frame()
        });
        let id = sender
            .send(Request::OpenMenu)
            .expect("sends while the read is pending");
        let reply = reply.recv().expect("the reading thread reads the reply");
        sender.shutdown().expect("shuts the connection down");
        let after = reading.join().expect("the reading thread does not panic");
        assert_eq!(
            reply,
            Frame::Reply {
                to: id,
                payload: ReplyPayload::Ok,
            }
        );
        assert!(after.is_err(), "the pending read ends: {after:?}");
        server.join().expect("server thread does not panic");
    }
}
