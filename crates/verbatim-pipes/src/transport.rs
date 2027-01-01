//! The transport for the pipes between verbatim.exe and its outposts,
//! listener and synthesizer hosts: how a message is framed, and how a thread
//! reads and writes an overlapped end: blocking ([`BlockingReader`],
//! [`BlockingWriter`]), through a completion port ([`PortReader`], with
//! [`PipeWriter`](crate::link::PipeWriter) for its writes), or by waiting on its
//! event with others ([`EventReader`], [`EventWriter`]).
//!
//! A frame is a text header giving the body's length, as the Language
//! Server Protocol's, then the body, a JSON message, and then, when the
//! header names one, a raw section of bytes the message gives the places
//! of: a terminal's text and colours, or a synthesizer host's samples
//! ([`Parts`]). The header is `Content-Length: ` and the body's length in
//! ten decimal digits; for a frame with a raw section, a line break and
//! `Raw-Length: ` with the raw section's length in ten digits; then a blank
//! line (`\r\n\r\n`). A frame without a raw section has no `Raw-Length`
//! line. The lengths have a fixed width so a frame can be encoded in
//! place, its body and raw section after a header whose digits are filled
//! in once their lengths are known; a reader takes any number of digits.
//! A frame is written with one write and read whole: the reader takes the
//! header, then asks for the whole rest of the frame at once. The end of a
//! pipe in the middle of a frame is an error, never a message.
//!
//! Each writing end has one thread. A `PipeWriter` writes a frame at once
//! when no write is in flight. A write the pipe cannot take at once pends;
//! the frames sent meanwhile wait behind it, and its thread writes them in
//! order as it takes that write's completion off its port. Nothing cancels a
//! write.

mod blocking;
mod events;
mod frame;
mod port_reader;

pub use blocking::{BlockingReader, BlockingWriter};
pub use events::{EventReader, EventWriter, Taken};
pub use frame::{
    EVENT_PIPE_BUFFER, MAX_FRAME_BYTES, OwnedFrame, Parts, put_frame, put_frame_with_raw,
    read_frame,
};
pub use port_reader::{PortReader, Reading, Took};

#[cfg(test)]
mod tests;
