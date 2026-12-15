//! The transport for the pipes between verbatim.exe and its outposts,
//! listener and synthesizer hosts (`books/dev/src/reference/crates/verbatim-process.md`, "Why the transport is built this way"): how a message is framed, how a thread reads an overlapped end,
//! blocking ([`BlockingReader`]), through a completion port
//! ([`PortReader`]), or by waiting on its event with others
//! ([`EventReader`], with [`EventWriter`] for its writes), and the
//! [`Sender`] through which verbatim.exe writes a child's commands.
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
//! A [`Sender`] writes a frame inline, on the thread that sends it, when no
//! write is in flight and nothing waits ahead of it, so in the common case
//! no other thread wakes. A write the pipe cannot take at once pends; the
//! frames sent meanwhile wait in the sender's [`Backlog`], under the
//! caller's overflow policy, and the thread finishing its writes, woken
//! only by that write's completion, writes them in order: a thread of the
//! sender's own, or one serving a port the sender shares, as verbatim.exe's
//! relay does. A frame once started is always finished: nothing cancels a
//! write.

mod blocking;
mod child_io;
mod events;
mod frame;
mod port_reader;
mod sender;

pub use blocking::{BlockingReader, BlockingWriter};
pub use child_io::{ChildIo, Served, Serving};
pub use events::{EventReader, EventWriter, Taken};
pub use frame::{
    EVENT_PIPE_BUFFER, MAX_FRAME_BYTES, OwnedFrame, Parts, put_frame, put_frame_with_raw,
    read_frame,
};
pub use port_reader::{PortReader, Reading};
pub use sender::{Backlog, SendError, Sender};

#[cfg(test)]
mod tests;
