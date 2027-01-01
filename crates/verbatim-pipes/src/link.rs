//! What a thread that exchanges messages by pipes is built from (ADR 0007, "The
//! rewrite", "How Core asks the readers"): one completion port per
//! thread with an inbox ([`RootPort`]), a pipe's writing end owned by one
//! thread ([`PipeWriter`]), and the codec of a message ([`encode`],
//! [`decode`]).
//!
//! Nothing here merges, ranks or drops a message: a writer writes every
//! frame it is given, first in, first out, and a reader's coalescing is its
//! `Outbox`'s, under the window. Reading uses the transport's
//! [`PortReader`](crate::transport::PortReader), so a frame's framing is the transport's.
//!
//! Each item posted to a thread's port is one packet, taken in the order the
//! packets reached it, whichever thread posted each ([`crate::port_queue`]):
//! what a key caused is taken behind the key.

mod pipe_writer;
mod root_port;

use std::io;

use serde::Serialize;
use serde::de::DeserializeOwned;
use verbatim_log::json_error;
use verbatim_windows_calls::json::Body;

use crate::transport::{Parts, put_frame};

pub use pipe_writer::{PipeWriter, Unsent, WriterState};
pub use root_port::{RootPort, SleepTimer, Slept, Woke};

/// A frame whose body did not decode as the message expected: why, quoting
/// none of the body ([`json_error`]).
#[derive(Debug)]
pub struct Undecoded(pub String);

/// `message` as a frame, its body JSON, with no raw section.
///
/// # Errors
///
/// Returns the error if the message cannot be written as JSON, or is
/// larger than a frame may be.
pub fn encode<M: Serialize>(message: &M) -> io::Result<Vec<u8>> {
    framed(&Body::of(message)?)
}

/// The frame of `body`, with no raw section.
///
/// # Errors
///
/// None that a [`Body`] can meet: it is no larger than a frame may be.
pub fn framed(body: &Body) -> io::Result<Vec<u8>> {
    let mut frame = Vec::new();
    put_frame(&mut frame, |buffer| {
        buffer.extend_from_slice(body.bytes());
        Ok(())
    })?;
    Ok(frame)
}

/// The message a frame's parts hold.
///
/// # Errors
///
/// Returns [`Undecoded`] when the frame has a raw section or its body is
/// not the message.
pub fn decode<M: DeserializeOwned>(parts: Parts<'_>) -> Result<M, Undecoded> {
    let body = parts
        .without_raw()
        .map_err(|error| Undecoded(error.to_string()))?;
    serde_json::from_slice(body).map_err(|error| Undecoded(json_error(&error)))
}

#[cfg(test)]
mod tests;
