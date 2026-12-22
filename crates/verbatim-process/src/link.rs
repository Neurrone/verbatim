//! The rewrite's transport between Core and its readers
//! (ADR 0007, "The rewrite", "How Core asks the readers"): one completion port per
//! thread with an inbox ([`RootPort`]), a pipe's writing end owned by one
//! thread ([`PipeWriter`]), the codec of the peer messages ([`encode`],
//! [`decode`]), and the set of message pipes Core's I/O thread reads
//! ([`ReadSet`]).
//!
//! Nothing here merges, ranks or drops a message: a writer writes every
//! frame it is given, first in, first out, and a reader's coalescing is its
//! `Outbox`'s, under the window. Reading uses the transport's
//! [`PortReader`](crate::transport::PortReader), so a frame's framing is the transport's.
//!
//! An inbox posts a packet with no pointer: the items wait on a channel,
//! and the packet only wakes the port's thread, which drains the channel
//! (`CLAUDE.md`, "Design principles").

mod pipe_writer;
mod read_set;
mod root_port;

use std::io;

use serde::Serialize;
use serde::de::DeserializeOwned;
use verbatim_log::json_error;
use verbatim_windows_calls::json::Body;

use crate::transport::{Parts, put_frame};

pub use pipe_writer::{PipeWriter, Unsent, WriterState};
pub use read_set::{Arrived, CoreGone, ReadControl, ReadSet};
pub use root_port::{
    Inbox, RingPoster, RingRefused, RingSent, RingTaker, RingWaker, RootPort, SleepTimer, Slept,
    Unposted, Woke,
};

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

/// How a pipe's frames are decoded: as the message of the pair its peer
/// writes, turned into the one type Core's inbox takes.
pub type Decode<M> = fn(Parts<'_>) -> Result<M, Undecoded>;

#[cfg(test)]
mod tests;
