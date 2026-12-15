//! A frame: its header, its body and its raw section, encoded in place and
//! read whole from a blocking reader.

use std::io::{self, BufRead};

/// The largest frame, its body and raw section together, its header aside:
/// a terminal's output can be megabytes; anything larger is a fault.
pub const MAX_FRAME_BYTES: usize = 32 * 1024 * 1024;

/// The buffer of an event pipe in the direction its data flows, so a focus
/// read with its ancestors, or a reply with a line of text, completes its
/// write at once (`books/dev/src/reference/crates/verbatim-process.md`, "Why the transport is built this way").
pub const EVENT_PIPE_BUFFER: u32 = 64 * 1024;

/// What a header starts with, what starts its raw section's line, what
/// parts its lines, and what ends it.
const HEADER_NAME: &[u8] = b"Content-Length: ";
const RAW_NAME: &[u8] = b"Raw-Length: ";
const LINE_END: &[u8] = b"\r\n";
pub(super) const HEADER_END: &[u8] = b"\r\n\r\n";

/// The width of each length a writer puts in the header.
const LENGTH_DIGITS: usize = 10;

/// The longest header a reader accepts.
pub(super) const MAX_HEADER_BYTES: usize = 64;

/// A frame's two parts as a reader hands them out: its body, a JSON
/// message, and its raw section, `None` when its header names none. A
/// message that gives places in a raw section is decoded from both; every
/// other message from its body alone, refusing a raw section
/// ([`without_raw`](Self::without_raw)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts<'a> {
    /// The body.
    pub body: &'a [u8],
    /// The raw section, when the header names one, empty or not.
    pub raw: Option<&'a [u8]>,
}

impl<'a> Parts<'a> {
    /// A body with no raw section.
    #[must_use]
    pub fn body(body: &'a [u8]) -> Self {
        Self { body, raw: None }
    }

    /// The body of a frame that may not have a raw section.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::InvalidData`] when the frame has one.
    pub fn without_raw(self) -> io::Result<&'a [u8]> {
        match self.raw {
            None => Ok(self.body),
            Some(_) => Err(invalid(
                "a frame has a raw section its message does not take",
            )),
        }
    }

    /// A copy of the frame, for a caller that keeps it.
    #[must_use]
    pub fn into_owned(self) -> OwnedFrame {
        OwnedFrame {
            body: self.body.to_vec(),
            raw: self.raw.map(<[u8]>::to_vec),
        }
    }
}

/// Appends a frame without a raw section to `buffer`: the header, then the
/// body `put_body` appends. What `buffer` held before is kept, so several
/// frames can be put in one buffer and written with one write
/// ([`Sender::send_all`](super::sender::Sender::send_all)).
///
/// # Errors
///
/// Returns `put_body`'s error, or [`io::ErrorKind::InvalidInput`] for a
/// body larger than [`MAX_FRAME_BYTES`]; `buffer` is then left as it was.
pub fn put_frame(
    buffer: &mut Vec<u8>,
    put_body: impl FnOnce(&mut Vec<u8>) -> io::Result<()>,
) -> io::Result<()> {
    let start = buffer.len();
    let framed = append_frame(buffer, put_body, None::<fn(&mut Vec<u8>) -> io::Result<()>>);
    if framed.is_err() {
        buffer.truncate(start);
    }
    framed
}

/// Appends a frame with a raw section to `buffer`, as [`put_frame`] does:
/// the header with its `Raw-Length` line, the body `put_body` appends, then
/// the raw section `put_raw` appends after it, which may be empty.
///
/// # Errors
///
/// Returns `put_body`'s or `put_raw`'s error, or
/// [`io::ErrorKind::InvalidInput`] for a body and raw section larger
/// together than [`MAX_FRAME_BYTES`]; `buffer` is then left as it was.
pub fn put_frame_with_raw(
    buffer: &mut Vec<u8>,
    put_body: impl FnOnce(&mut Vec<u8>) -> io::Result<()>,
    put_raw: impl FnOnce(&mut Vec<u8>) -> io::Result<()>,
) -> io::Result<()> {
    let start = buffer.len();
    let framed = append_frame(buffer, put_body, Some(put_raw));
    if framed.is_err() {
        buffer.truncate(start);
    }
    framed
}

fn append_frame(
    buffer: &mut Vec<u8>,
    put_body: impl FnOnce(&mut Vec<u8>) -> io::Result<()>,
    put_raw: Option<impl FnOnce(&mut Vec<u8>) -> io::Result<()>>,
) -> io::Result<()> {
    buffer.extend_from_slice(HEADER_NAME);
    let digits = buffer.len();
    buffer.extend_from_slice(&[b'0'; LENGTH_DIGITS]);
    let raw_digits = put_raw.is_some().then(|| {
        buffer.extend_from_slice(LINE_END);
        buffer.extend_from_slice(RAW_NAME);
        let at = buffer.len();
        buffer.extend_from_slice(&[b'0'; LENGTH_DIGITS]);
        at
    });
    buffer.extend_from_slice(HEADER_END);
    let body = buffer.len();
    put_body(buffer)?;
    let length = appended(buffer, body)?;
    let raw_length = match put_raw {
        Some(put_raw) => {
            let raw = buffer.len();
            put_raw(buffer)?;
            appended(buffer, raw)?
        }
        None => 0,
    };
    // Saturating: a sum past `usize` is past the limit too.
    let whole = length.saturating_add(raw_length);
    if whole > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "a frame of {whole} bytes is larger than the {MAX_FRAME_BYTES} a frame may take"
            ),
        ));
    }
    let mut fill = |at: usize, length: usize| {
        let length = format!("{length:0LENGTH_DIGITS$}");
        buffer
            .get_mut(at..)
            .and_then(|rest| rest.get_mut(..LENGTH_DIGITS))
            .ok_or_else(|| io::Error::other("a frame's header was cut by its contents"))?
            .copy_from_slice(length.as_bytes());
        Ok::<(), io::Error>(())
    };
    fill(digits, length)?;
    if let Some(at) = raw_digits {
        fill(at, raw_length)?;
    }
    Ok(())
}

/// How many bytes were appended to `buffer` since it was `start` long.
///
/// # Errors
///
/// Returns an error when `buffer` is shorter than it was: a closure that
/// was to append cut it instead.
fn appended(buffer: &[u8], start: usize) -> io::Result<usize> {
    buffer
        .len()
        .checked_sub(start)
        .ok_or_else(|| io::Error::other("a frame's contents cut the frame before them"))
}

/// A frame read whole and kept: its body, and its raw section when it has
/// one.
#[derive(Debug, PartialEq, Eq)]
pub struct OwnedFrame {
    body: Vec<u8>,
    raw: Option<Vec<u8>>,
}

impl OwnedFrame {
    /// Its two parts.
    #[must_use]
    pub fn parts(&self) -> Parts<'_> {
        Parts {
            body: &self.body,
            raw: self.raw.as_deref(),
        }
    }
}

/// Reads one frame. Returns `Ok(None)` when the stream ends before a frame
/// begins: the writer closed its end.
///
/// # Errors
///
/// Returns an error for I/O failures; [`io::ErrorKind::UnexpectedEof`] when
/// the stream ends inside a frame; and [`io::ErrorKind::InvalidData`] for a
/// header that is not one, or lengths over [`MAX_FRAME_BYTES`], read no
/// further than the header.
pub fn read_frame<R: BufRead>(reader: &mut R) -> io::Result<Option<OwnedFrame>> {
    let Some(lengths) = read_header(reader)? else {
        return Ok(None);
    };
    let mut body = vec![0; lengths.body];
    reader.read_exact(&mut body)?;
    let raw = lengths
        .raw
        .map(|length| {
            let mut raw = vec![0; length];
            reader.read_exact(&mut raw).map(|()| raw)
        })
        .transpose()?;
    Ok(Some(OwnedFrame { body, raw }))
}

/// The lengths a header gives: its body's, and its raw section's when it
/// names one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lengths {
    pub(super) body: usize,
    pub(super) raw: Option<usize>,
}

impl Lengths {
    /// The body's and the raw section's together.
    pub(super) fn whole(self) -> usize {
        // Each is at most `MAX_FRAME_BYTES` (`parse_header`), so the sum
        // never saturates.
        self.body.saturating_add(self.raw.unwrap_or(0))
    }
}

/// Reads a header and returns the lengths it gives, or `None` at the end of
/// the stream before any of it.
fn read_header<R: BufRead>(reader: &mut R) -> io::Result<Option<Lengths>> {
    let mut header = Vec::with_capacity(MAX_HEADER_BYTES);
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            if header.is_empty() {
                return Ok(None);
            }
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the stream ended inside a frame's header",
            ));
        }
        // Take bytes up to the header's end, if it is in view, so nothing
        // of the body is consumed.
        let mut taken = 0usize;
        let mut ended = false;
        for &byte in available {
            header.push(byte);
            // At most the bytes in view.
            taken = taken.saturating_add(1);
            if header.ends_with(HEADER_END) {
                ended = true;
                break;
            }
            if header.len() > MAX_HEADER_BYTES {
                break;
            }
        }
        reader.consume(taken);
        if ended {
            return parse_header(&header).map(Some);
        }
        if header.len() > MAX_HEADER_BYTES {
            return Err(invalid("a frame's header is too long"));
        }
    }
}

/// The lengths a complete header gives.
pub(super) fn parse_header(header: &[u8]) -> io::Result<Lengths> {
    let not_one = || invalid("a frame's header is not a Content-Length header");
    let lines = header
        .strip_prefix(HEADER_NAME)
        .and_then(|rest| rest.strip_suffix(HEADER_END))
        .ok_or_else(not_one)?;
    let (body, raw) = match lines
        .windows(LINE_END.len())
        .position(|candidate| candidate == LINE_END)
    {
        None => (lines, None),
        Some(at) => {
            let (body, rest) = lines.split_at_checked(at).ok_or_else(not_one)?;
            let raw = rest
                .strip_prefix(LINE_END)
                .and_then(|rest| rest.strip_prefix(RAW_NAME))
                .ok_or_else(not_one)?;
            (body, Some(raw))
        }
    };
    let length = |digits: &[u8]| {
        if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
            return Err(not_one());
        }
        std::str::from_utf8(digits)
            .ok()
            .and_then(|digits| digits.parse::<usize>().ok())
            .filter(|&length| length <= MAX_FRAME_BYTES)
            .ok_or_else(too_large)
    };
    let lengths = Lengths {
        body: length(body)?,
        raw: raw.map(length).transpose()?,
    };
    if lengths.whole() > MAX_FRAME_BYTES {
        return Err(too_large());
    }
    Ok(lengths)
}

fn too_large() -> io::Error {
    invalid(&format!(
        "a frame is larger than the {MAX_FRAME_BYTES} bytes a frame may take"
    ))
}

pub(super) fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}
