//! A typed host-side client for the test agent's protocol
//! (`verbatim_agent::protocol`).
//!
//! Connects over TCP, completes the agent's `Hello` handshake, and exposes
//! the request vocabulary as plain methods.
//! [`AgentClient::open_control_tunnel`] is the seam into Verbatim's own
//! control plane: it hands the same TCP connection to
//! [`verbatim_control::client::Client`] via the tunnel handoff the agent
//! protocol defines, so from that point on the connection speaks the
//! control protocol instead.
//!
//! Every request that waits on the agent's side (for a window, a process,
//! a file, or an event) is read with a timeout longer than the wait it
//! asks for, so a wait that runs out is answered as such on a live
//! connection, and only an agent that stops answering altogether ends the
//! request with a read timeout.

mod files;
mod launching;
mod reading;
mod typing;
mod windows;

use std::fmt::{self, Write as _};
use std::io::{self, BufReader};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use verbatim_agent::protocol::{
    AGENT_PROTOCOL_VERSION, Frame, ReplyPayload, Request, RequestEnvelope,
};
use verbatim_control::client::Client as ControlClient;
use verbatim_control::protocol::{MessageReader, write_message};

/// Read timeout of a control-plane tunnel that is waiting for the reply
/// to a request, such as `Status`, `DumpFocus` or `DumpRecorder`: every
/// tunnel reads with it from when it opens, and the primary connection
/// always does. It exists only to detect a Verbatim that has hung, so a
/// failure is a named timeout rather than a suite that never ends, and it
/// is the same bound [`AGENT_REPLY_TIMEOUT`] puts on the agent's replies,
/// far above how long any reply takes. A tighter bound would fail a
/// scenario over a reply that is merely slow on a loaded machine, as
/// one that waits for a dump to be written is.
pub const CONTROL_REPLY_TIMEOUT: Duration = Duration::from_secs(20);

/// Bounds every reply and write on the agent's own protocol for a request
/// that does not wait, so an agent that stops answering fails the caller's
/// request instead of hanging the suite.
const AGENT_REPLY_TIMEOUT: Duration = Duration::from_secs(20);

/// How much longer than the wait it asked for a waiting request's reply
/// may take: the agent answers when its wait ends, so this only covers
/// the round trip.
const WAIT_REPLY_MARGIN: Duration = Duration::from_secs(10);

/// Cap on establishing the TCP connection itself.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// A process the agent launched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Launched {
    /// Its OS process id.
    pub pid: u32,
    /// Whether Windows let the agent allow it to take the foreground with
    /// its first window, as a program a user starts may.
    pub foreground_allowed: bool,
}

/// A connection to the test agent, past its `Hello` handshake.
pub struct AgentClient {
    stream: TcpStream,
    reader: MessageReader<BufReader<TcpStream>>,
    next_id: u64,
}

impl AgentClient {
    /// Connects to the agent at `addr` and completes its `Hello` handshake.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection cannot be established, or the
    /// handshake fails or is refused (a protocol-version mismatch).
    pub fn connect<A: ToSocketAddrs>(addr: A) -> io::Result<Self> {
        let socket_addr = addr
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| io::Error::other("the agent address resolved to no socket address"))?;
        let stream = TcpStream::connect_timeout(&socket_addr, CONNECT_TIMEOUT)?;
        stream.set_read_timeout(Some(AGENT_REPLY_TIMEOUT))?;
        stream.set_write_timeout(Some(AGENT_REPLY_TIMEOUT))?;
        let reader = MessageReader::new(BufReader::new(stream.try_clone()?));
        let mut client = Self {
            stream,
            reader,
            next_id: 1,
        };
        match client.request(Request::Hello {
            protocol_version: AGENT_PROTOCOL_VERSION,
        })? {
            Frame::Reply {
                payload: ReplyPayload::Hello { .. },
                ..
            } => Ok(client),
            Frame::Error { message, .. } => Err(io::Error::other(format!(
                "agent Hello was refused: {message}"
            ))),
            other @ Frame::Reply { .. } => Err(unexpected("Hello", &other)),
        }
    }

    /// Sends a request that is answered [`ReplyPayload::Done`]. One whose fields the
    /// caller has as they are needs no method of its own beside this.
    pub(crate) fn done(&mut self, request: Request) -> io::Result<()> {
        let name = request_name(&request);
        match self.request(request)? {
            Frame::Reply {
                payload: ReplyPayload::Done,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => Err(unexpected(&name, &other)),
        }
    }

    /// Sends one request and waits for its matching reply or error. A
    /// failure to send it or read its answer, a read that times out or a
    /// connection the agent closed, names the request, its id, and the
    /// read timeout, keeping the error's kind.
    fn request(&mut self, request: Request) -> io::Result<Frame> {
        let id = self.next_id;
        self.next_id += 1;
        let envelope = RequestEnvelope { id, request };
        if let Err(error) = write_message(&mut self.stream, &envelope) {
            return Err(io::Error::new(
                error.kind(),
                format!(
                    "could not send {} (request {id}) to the agent: {error}",
                    request_name(&envelope.request)
                ),
            ));
        }
        loop {
            let read: io::Result<Option<Frame>> = self.reader.read();
            let frame = match read {
                Ok(Some(frame)) => frame,
                Ok(None) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        format!(
                            "the agent closed the connection before answering {} (request {id})",
                            request_name(&envelope.request)
                        ),
                    ));
                }
                Err(error) => {
                    let timeout = self
                        .reader
                        .get_ref()
                        .get_ref()
                        .read_timeout()
                        .ok()
                        .flatten()
                        .map_or_else(String::new, |timeout| {
                            format!(" within the read timeout of {timeout:?}")
                        });
                    return Err(io::Error::new(
                        error.kind(),
                        format!(
                            "no answer to {} (request {id}) was read from the agent{timeout}: {error}",
                            request_name(&envelope.request)
                        ),
                    ));
                }
            };
            match &frame {
                Frame::Reply { to, .. } | Frame::Error { to, .. } if *to == id => return Ok(frame),
                Frame::Reply { .. } | Frame::Error { .. } => {}
            }
        }
    }

    /// Sends a request that waits on the agent's side for up to `wait`, and
    /// reads its reply with a timeout [`WAIT_REPLY_MARGIN`] longer.
    fn request_waiting(&mut self, request: Request, wait: Duration) -> io::Result<Frame> {
        self.set_read_timeout(wait + WAIT_REPLY_MARGIN)?;
        let frame = self.request(request);
        self.set_read_timeout(AGENT_REPLY_TIMEOUT)?;
        frame
    }

    /// Sets the read timeout of the socket replies are read from: the
    /// reader's own duplicate of the connection's handle, whose timeout is
    /// its own.
    fn set_read_timeout(&self, timeout: Duration) -> io::Result<()> {
        self.reader
            .get_ref()
            .get_ref()
            .set_read_timeout(Some(timeout))
    }

    /// Asks the agent to stop speaking its own protocol on this connection
    /// and relay Verbatim's control-plane pipe instead, then completes the
    /// control protocol's own `Hello` on the same socket and returns a
    /// ready [`ControlClient`], reading with [`CONTROL_REPLY_TIMEOUT`].
    ///
    /// # Errors
    ///
    /// Returns an error if the agent cannot open Verbatim's control pipe,
    /// or if the control protocol's own handshake fails.
    pub fn open_control_tunnel(mut self) -> io::Result<ControlClient> {
        match self.request(Request::OpenControlTunnel)? {
            Frame::Reply {
                payload: ReplyPayload::TunnelReady,
                ..
            } => {}
            Frame::Error { message, .. } => {
                return Err(io::Error::other(format!(
                    "OpenControlTunnel refused: {message}"
                )));
            }
            other @ Frame::Reply { .. } => return Err(unexpected("OpenControlTunnel", &other)),
        }
        // No more agent-protocol reads happen on this connection: drop the
        // reader before handing the plain stream to the control client, so
        // nothing it wrote is left stranded in this reader's own buffer.
        drop(self.reader);
        self.stream.set_read_timeout(Some(CONTROL_REPLY_TIMEOUT))?;
        ControlClient::from_tcp_stream(self.stream)
    }
}

/// `duration` in whole microseconds, for the protocol.
fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

/// The error for `frame`, an answer to `request_name` that is not the
/// reply it expects: the agent's own error, as the agent gives it, or a
/// reply of another kind.
fn unexpected(request_name: &str, frame: &Frame) -> io::Error {
    match frame {
        Frame::Error { message, .. } => io::Error::other(format!(
            "the agent could not carry out {request_name}: {message}"
        )),
        Frame::Reply { .. } => {
            io::Error::other(format!("unexpected reply to {request_name}: {frame:?}"))
        }
    }
}

/// The name of `request`'s kind, such as `MinimizeAll`, for an error. Its fields,
/// which may hold a file's contents, are not formatted.
fn request_name(request: &Request) -> String {
    /// What is written up to the first character of no name, where it fails, which
    /// ends the formatting.
    struct Name(String);

    impl fmt::Write for Name {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            let end = text.find(|character: char| !character.is_alphanumeric());
            let (name, rest) = text.split_at(end.unwrap_or(text.len()));
            self.0.push_str(name);
            if rest.is_empty() {
                Ok(())
            } else {
                Err(fmt::Error)
            }
        }
    }

    let mut name = Name(String::new());
    // It fails for every request that has fields, once its name is written.
    let _ended = write!(name, "{request:?}");
    name.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_named_by_its_kind_alone() {
        let path = "a.txt".to_owned();
        assert_eq!(request_name(&Request::DeleteFile { path }), "DeleteFile");
        assert_eq!(request_name(&Request::ReadCounter), "ReadCounter");
    }
}
