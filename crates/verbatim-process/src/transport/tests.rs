//! The transport's tests: framing, then each reader and writer over real pipes.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::io::OwnedHandle;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::frame::MAX_HEADER_BYTES;
use super::*;
use crate::event::Event;
use crate::overlapped::{Completions, End, Flow, Port, pipe};

fn framed(body: &[u8]) -> Vec<u8> {
    let mut buffer = Vec::new();
    put_frame(&mut buffer, |buffer| {
        buffer.extend_from_slice(body);
        Ok(())
    })
    .expect("framed");
    buffer
}

fn framed_with_raw(body: &[u8], raw: &[u8]) -> Vec<u8> {
    let mut buffer = Vec::new();
    put_frame_with_raw(
        &mut buffer,
        |buffer| {
            buffer.extend_from_slice(body);
            Ok(())
        },
        |buffer| {
            buffer.extend_from_slice(raw);
            Ok(())
        },
    )
    .expect("framed");
    buffer
}

/// The body of the next frame `reader` holds, which has no raw section.
fn read<R: BufRead>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    Ok(read_frame(reader)?.map(|frame| {
        frame
            .parts()
            .without_raw()
            .expect("no raw section")
            .to_vec()
    }))
}

#[test]
fn a_frame_is_a_content_length_header_and_its_body() {
    assert_eq!(
        framed(b"{\"a\":1}"),
        b"Content-Length: 0000000007\r\n\r\n{\"a\":1}".to_vec()
    );
}

#[test]
fn a_frame_with_a_raw_section_names_its_length_on_a_second_line() {
    assert_eq!(
        framed_with_raw(b"{\"a\":1}", b"xyz"),
        b"Content-Length: 0000000007\r\nRaw-Length: 0000000003\r\n\r\n{\"a\":1}xyz".to_vec()
    );
}

#[test]
fn frames_with_and_without_raw_sections_read_back_as_their_parts() {
    let mut bytes = framed_with_raw(b"first", b"raw");
    bytes.extend(framed(b"second"));
    bytes.extend(framed_with_raw(b"third", b""));
    bytes.extend(b"Content-Length: 1\r\nRaw-Length: 2\r\n\r\n4ab");
    let mut reader = BufReader::with_capacity(5, bytes.as_slice());
    let mut next = || read_frame(&mut reader).expect("read").expect("a frame");
    assert_eq!(
        next().parts(),
        Parts {
            body: b"first",
            raw: Some(b"raw")
        }
    );
    assert_eq!(next().parts(), Parts::body(b"second"));
    assert_eq!(
        next().parts(),
        Parts {
            body: b"third",
            raw: Some(b"")
        }
    );
    assert_eq!(
        next().parts(),
        Parts {
            body: b"4",
            raw: Some(b"ab")
        }
    );
    assert_eq!(read_frame(&mut reader).expect("read"), None);
}

#[test]
fn a_raw_section_is_refused_where_its_message_takes_none() {
    let frame = framed_with_raw(b"{}", b"x");
    let frame = read_frame(&mut frame.as_slice())
        .expect("read")
        .expect("a frame");
    assert_eq!(
        frame.parts().without_raw().expect_err("refused").kind(),
        io::ErrorKind::InvalidData
    );
}

#[test]
fn a_body_and_raw_section_over_the_limit_together_are_refused() {
    let half = MAX_FRAME_BYTES / 2 + 1;
    let header = format!("Content-Length: {half}\r\nRaw-Length: {half}\r\n\r\n");
    let mut reader = BufReader::new(header.as_bytes());
    assert_eq!(
        read_frame(&mut reader).expect_err("too large").kind(),
        io::ErrorKind::InvalidData
    );
    let mut buffer = b"kept".to_vec();
    let error = put_frame_with_raw(
        &mut buffer,
        |body| {
            body.resize(body.len() + half, b'a');
            Ok(())
        },
        |raw| {
            raw.resize(raw.len() + half, 0);
            Ok(())
        },
    )
    .expect_err("too large");
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(buffer, b"kept");
}

#[test]
fn frames_are_read_whole_one_after_another_and_the_end_ends_the_stream() {
    let mut bytes = framed(b"first");
    bytes.extend(framed(b""));
    bytes.extend(b"Content-Length: 6\r\n\r\nsecond");
    // A buffer smaller than a header, so each header and body arrives
    // in pieces.
    let mut reader = BufReader::with_capacity(5, bytes.as_slice());
    assert_eq!(read(&mut reader).expect("read"), Some(b"first".to_vec()));
    assert_eq!(read(&mut reader).expect("read"), Some(Vec::new()));
    assert_eq!(read(&mut reader).expect("read"), Some(b"second".to_vec()));
    assert_eq!(read(&mut reader).expect("read"), None);
}

#[test]
fn the_end_inside_a_frame_is_an_error_not_a_message() {
    let whole = framed(b"cut short");
    for cut in [5, whole.len() - 3] {
        let mut reader = BufReader::new(&whole[..cut]);
        let error = read(&mut reader).expect_err("cut");
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof, "cut at {cut}");
    }
}

#[test]
fn a_length_over_the_limit_is_refused_before_any_body_is_read() {
    let header = format!("Content-Length: {}\r\n\r\n", MAX_FRAME_BYTES + 1);
    let mut reader = BufReader::new(header.as_bytes());
    let error = read(&mut reader).expect_err("too large");
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn a_header_that_is_not_one_is_refused() {
    for header in [
        &b"Content-Length: 1x\r\n\r\n"[..],
        b"Length: 1\r\n\r\nx",
        b"Content-Length: 1\r\nRaw: 1\r\n\r\nxy",
        b"Content-Length: 1\r\nRaw-Length: \r\n\r\nx",
        b"Content-Length: 1\r\nRaw-Length: 1\r\nRaw-Length: 1\r\n\r\nxy",
        b"Raw-Length: 1\r\nContent-Length: 1\r\n\r\nxy",
        &[b'9'; MAX_HEADER_BYTES + 1],
    ] {
        let mut reader = BufReader::new(header);
        let error = read(&mut reader).expect_err("refused");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}

#[test]
fn a_blocking_reader_reads_frames_from_an_overlapped_end_until_the_writer_closes() {
    let (ours, theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
    let writer = thread::spawn(move || {
        let mut theirs = File::from(theirs);
        theirs.write_all(&framed(b"one")).expect("written");
        theirs.write_all(&framed(&[7; 10_000])).expect("written");
    });
    let mut reader = BufReader::new(BlockingReader::new(ours).expect("a reader"));
    assert_eq!(read(&mut reader).expect("read"), Some(b"one".to_vec()));
    assert_eq!(read(&mut reader).expect("read"), Some(vec![7; 10_000]));
    writer.join().expect("the writer");
    assert_eq!(read(&mut reader).expect("read"), None);
}

/// A frame's body and raw section as a reader handed them out.
type OwnedParts = (Vec<u8>, Option<Vec<u8>>);

/// A port reader on a pipe whose other end the test writes itself.
struct Fixture {
    port: Port,
    reader: PortReader,
    writer: Option<File>,
    completions: Completions,
}

impl Fixture {
    /// A reader on a new pipe with a buffer of `buffer` bytes, its
    /// first read started.
    fn new(buffer: u32) -> Self {
        let port = Port::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Inbound, buffer, End::Synchronous).expect("a pipe");
        let reader = PortReader::new(port.associate(ours, 3).expect("associated"));
        port.post(3).expect("posted");
        let mut reading = Self {
            port,
            reader,
            writer: Some(File::from(theirs)),
            completions: Completions::with_capacity(4),
        };
        assert_eq!(reading.turn().0, Vec::<OwnedParts>::new());
        reading
    }

    /// One completion's turn: the frames handed out, and whether the
    /// reading ended, and how.
    fn turn(&mut self) -> (Vec<OwnedParts>, Option<io::Result<()>>) {
        assert_eq!(
            self.port
                .wait(&mut self.completions, Some(Duration::from_secs(10)))
                .expect("waited"),
            1,
            "one completion within the bound"
        );
        let completion = self.completions.iter().next().expect("one");
        let mut frames = Vec::new();
        let reading = self.reader.take(&completion, &self.port, |parts| {
            frames.push((parts.body.to_vec(), parts.raw.map(<[u8]>::to_vec)));
            Ok(())
        });
        match reading {
            Reading::Ended(result) => (frames, Some(result)),
            Reading::Waiting | Reading::Yielded => (frames, None),
        }
    }

    /// Writes `bytes`, then takes the turn the read waiting for them
    /// completes.
    fn write(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        self.writer
            .as_mut()
            .expect("open")
            .write_all(bytes)
            .expect("written");
        let (frames, ended) = self.turn();
        assert!(ended.is_none(), "still reading: {ended:?}");
        frames
            .into_iter()
            .map(|(body, raw)| {
                assert_eq!(raw, None, "no raw section");
                body
            })
            .collect()
    }

    /// Closes the writing end, and says how the reading ended.
    fn close(&mut self) -> io::Result<()> {
        self.writer = None;
        let (frames, ended) = self.turn();
        assert_eq!(frames, Vec::<OwnedParts>::new());
        ended.expect("the reading ended")
    }
}

#[test]
fn a_port_reader_hands_out_frames_whole_however_reads_split_them() {
    let mut stream = framed(b"first");
    stream.extend(framed(b""));
    stream.extend(framed(b"second"));
    stream.extend(framed(b"third"));
    let mut reading = Fixture::new(4096);
    // Inside the first header; then on into the second frame's body;
    // then the rest, the end of one frame and another whole.
    assert_eq!(reading.write(&stream[..5]), Vec::<Vec<u8>>::new());
    assert_eq!(
        reading.write(&stream[5..70]),
        [b"first".to_vec(), Vec::new()]
    );
    assert_eq!(
        reading.write(&stream[70..]),
        [b"second".to_vec(), b"third".to_vec()]
    );
    assert!(reading.close().is_ok(), "a clean end between frames");
}

#[test]
fn a_port_reader_reads_a_frame_larger_than_the_pipe_whole() {
    let large = vec![9u8; 300_000];
    let mut stream = framed(&large);
    stream.extend(framed(b"after"));
    let mut reading = Fixture::new(4096);
    let mut writer = reading.writer.take().expect("open");
    let writing = thread::spawn(move || writer.write_all(&stream).expect("written"));
    // The writer closes its end once it has written, so the reading
    // ends after the last frame.
    let mut frames = Vec::new();
    let ended = loop {
        let (more, ended) = reading.turn();
        frames.extend(more);
        if let Some(ended) = ended {
            break ended;
        }
    };
    writing.join().expect("the writer");
    assert_eq!(frames, [(large, None), (b"after".to_vec(), None)]);
    assert!(ended.is_ok(), "{ended:?}");
}

/// A frame larger than one read, gathered in the reader's buffer with
/// nothing after it, is handed out whole and as written.
#[test]
fn a_port_reader_hands_out_a_large_frame_read_whole() {
    let large: Vec<u8> = (0..300_000u32).map(|at| (at % 251) as u8).collect();
    let stream = framed(&large);
    let mut reading = Fixture::new(4096);
    let mut writer = reading.writer.take().expect("open");
    let writing = thread::spawn(move || writer.write_all(&stream).expect("written"));
    let mut frames = Vec::new();
    let ended = loop {
        let (more, ended) = reading.turn();
        frames.extend(more);
        if let Some(ended) = ended {
            break ended;
        }
    };
    writing.join().expect("the writer");
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].1, None, "no raw section");
    assert!(frames[0].0 == large, "the frame whole and as written");
    assert!(ended.is_ok(), "{ended:?}");
}

/// A frame gathered in the reader's buffer with the start of the next
/// after it is lent, the buffer kept for the next; that next frame is
/// handed out once its rest arrives.
#[test]
fn a_port_reader_lends_a_frame_followed_by_the_start_of_another() {
    let mut stream = framed(b"first");
    stream.extend(framed(b"second"));
    let first = framed(b"first").len();
    let mut reading = Fixture::new(4096);
    let mut write = |bytes: &[u8]| {
        reading
            .writer
            .as_mut()
            .expect("open")
            .write_all(bytes)
            .expect("written");
        let (frames, ended) = reading.turn();
        assert!(ended.is_none(), "still reading: {ended:?}");
        frames
    };
    assert_eq!(write(&stream[..5]), []);
    assert_eq!(write(&stream[5..first + 3]), [(b"first".to_vec(), None)]);
    assert_eq!(write(&stream[first + 3..]), [(b"second".to_vec(), None)]);
}

/// A frame with a raw section is handed out with its body and raw
/// section parted: a small one, then a large one gathered over several
/// reads.
#[test]
fn a_port_reader_hands_out_a_frames_raw_section_apart_from_its_body() {
    let large: Vec<u8> = (0..300_000u32).map(|at| (at % 251) as u8).collect();
    let mut stream = framed_with_raw(b"small", b"raw");
    let small = stream.len();
    stream.extend(framed_with_raw(b"large", &large));
    let mut reading = Fixture::new(4096);
    let mut writer = reading.writer.take().expect("open");
    writer.write_all(&stream[..small]).expect("written");
    let (frames, ended) = reading.turn();
    assert!(ended.is_none(), "still reading: {ended:?}");
    assert_eq!(frames, [(b"small".to_vec(), Some(b"raw".to_vec()))]);
    let rest = stream[small..].to_vec();
    let writing = thread::spawn(move || writer.write_all(&rest).expect("written"));
    let mut frames = Vec::new();
    let ended = loop {
        let (more, ended) = reading.turn();
        frames.extend(more);
        if let Some(ended) = ended {
            break ended;
        }
    };
    writing.join().expect("the writer");
    assert_eq!(frames.len(), 1);
    let (body, raw) = &frames[0];
    assert_eq!(body, b"large");
    assert!(
        raw.as_deref() == Some(large.as_slice()),
        "the raw section whole"
    );
    assert!(ended.is_ok(), "{ended:?}");
}

#[test]
fn a_port_reader_reports_the_end_inside_a_frame_as_an_error() {
    let whole = framed(b"cut short");
    let mut reading = Fixture::new(4096);
    assert_eq!(
        reading.write(&whole[..whole.len() - 3]),
        Vec::<Vec<u8>>::new()
    );
    let error = reading.close().expect_err("cut");
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
}

/// A backlog of byte strings, at most `capacity` of them.
struct Strings {
    items: VecDeque<Vec<u8>>,
    capacity: usize,
}

impl Backlog for Strings {
    type Item = Vec<u8>;
    type Refused = ();

    fn push(&mut self, item: Vec<u8>) -> Result<(), ()> {
        if self.items.len() >= self.capacity {
            return Err(());
        }
        self.items.push_back(item);
        Ok(())
    }

    fn pop(&mut self) -> Option<Vec<u8>> {
        self.items.pop_front()
    }

    fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn encode(&mut self, item: Vec<u8>, buffer: &mut Vec<u8>) -> io::Result<()> {
        put_frame(buffer, |buffer| {
            buffer.extend_from_slice(&item);
            Ok(())
        })
    }
}

fn sender(pipe: OwnedHandle, capacity: usize) -> Sender<Strings> {
    Sender::start(
        pipe,
        Strings {
            items: VecDeque::new(),
            capacity,
        },
        "transport-test-finisher",
        || {},
    )
    .expect("a sender")
    .0
}

#[test]
fn frames_sent_while_a_write_pends_are_written_after_it_in_order_and_close_ends_the_stream() {
    // A small buffer and a frame larger than it, so the first write
    // pends until the reader takes it, and later sends wait behind it.
    let (ours, theirs) = pipe(Flow::Outbound, 4096, End::Synchronous).expect("a pipe");
    let sender = sender(ours, 8);
    let large = vec![1u8; 100_000];
    sender.send(large.clone()).expect("sent");
    sender.send(b"second".to_vec()).expect("queued");
    sender.send(b"third".to_vec()).expect("queued");
    sender.close();
    assert_eq!(sender.send(b"late".to_vec()), Err(SendError::Closed));
    let mut reader = BufReader::new(File::from(theirs));
    assert_eq!(read(&mut reader).expect("read"), Some(large));
    assert_eq!(read(&mut reader).expect("read"), Some(b"second".to_vec()));
    assert_eq!(read(&mut reader).expect("read"), Some(b"third".to_vec()));
    assert_eq!(read(&mut reader).expect("read"), None);
}

#[test]
fn the_backlog_policy_refuses_while_a_write_pends() {
    let (ours, theirs) = pipe(Flow::Outbound, 4096, End::Synchronous).expect("a pipe");
    let sender = sender(ours, 1);
    sender.send(vec![1u8; 100_000]).expect("sent, and pending");
    sender.send(b"waits".to_vec()).expect("queued");
    assert_eq!(
        sender.send(b"refused".to_vec()),
        Err(SendError::Refused(()))
    );
    let mut reader = BufReader::new(File::from(theirs));
    assert_eq!(
        read(&mut reader).expect("read").map(|body| body.len()),
        Some(100_000)
    );
    assert_eq!(read(&mut reader).expect("read"), Some(b"waits".to_vec()));
}

#[test]
fn a_sender_whose_reader_stops_delays_no_other_pipe() {
    // Two senders sharing a port nobody serves: the first's reader
    // never reads, so a frame larger than its buffer pends and the next
    // waits behind it; the second's frames are still written at once.
    let port = Arc::new(Port::new().expect("a port"));
    let strings = || Strings {
        items: VecDeque::new(),
        capacity: 8,
    };
    let (stuck, _never_read) = pipe(Flow::Outbound, 4096, End::Synchronous).expect("a pipe");
    let (other, theirs) = pipe(Flow::Outbound, 4096, End::Synchronous).expect("a pipe");
    let stuck = Sender::on_port(stuck, strings(), Arc::clone(&port), 1).expect("a sender");
    let other = Sender::on_port(other, strings(), port, 2).expect("a sender");
    stuck.send(vec![1u8; 100_000]).expect("sent, and pending");
    stuck.send(b"behind".to_vec()).expect("queued");
    other.send(b"first".to_vec()).expect("written");
    other.send(b"second".to_vec()).expect("written");
    let mut reader = BufReader::new(File::from(theirs));
    assert_eq!(read(&mut reader).expect("read"), Some(b"first".to_vec()));
    assert_eq!(read(&mut reader).expect("read"), Some(b"second".to_vec()));
}

#[test]
fn a_send_after_the_reader_has_gone_closes_the_sender() {
    let (ours, theirs) = pipe(Flow::Outbound, 4096, End::Synchronous).expect("a pipe");
    let sender = sender(ours, 8);
    drop(theirs);
    assert_eq!(sender.send(b"nobody".to_vec()), Err(SendError::Closed));
    assert_eq!(sender.send(b"again".to_vec()), Err(SendError::Closed));
}

#[test]
fn a_childs_io_thread_finishes_the_write_in_flight_before_its_shutdown_returns() {
    // The child's last frame is larger than the pipe's buffer and
    // nobody reads it yet, so its write pends; the I/O thread closes
    // the sender and finishes. Dropping everything after `finish` stands
    // in for the child's exit, which would cancel a write still in
    // flight and cut the frame.
    let (commands, _core_commands) = pipe(Flow::Inbound, 4096, End::Overlapped).expect("a pipe");
    let (core, messages) = pipe(Flow::Inbound, 4096, End::Overlapped).expect("a pipe");
    let last = vec![5u8; 200_000];
    let frame = last.clone();
    let io_thread = thread::spawn(move || {
        let (mut io, sender) = ChildIo::new(
            commands,
            messages,
            Strings {
                items: VecDeque::new(),
                capacity: 8,
            },
        )
        .expect("the child's side");
        sender.send(frame).expect("sent, and pending");
        sender.close();
        io.finish(&sender);
        sender.is_finished()
    });
    let mut reader = BufReader::new(BlockingReader::new(core).expect("a reader"));
    assert_eq!(read(&mut reader).expect("read whole"), Some(last));
    assert_eq!(read(&mut reader).expect("read"), None);
    assert!(
        io_thread.join().expect("the I/O thread"),
        "the shutdown returned with everything written"
    );
}

/// Takes from `reader` until it hands out frames or ends, waiting on
/// its event, at most ten seconds, while a read is in flight.
fn take_frames(reader: &mut EventReader) -> (Vec<Vec<u8>>, Option<io::Result<()>>) {
    let mut frames = Vec::new();
    loop {
        match reader.take(|body| {
            frames.push(body.without_raw().expect("no raw section").to_vec());
            Ok(())
        }) {
            Taken::Frames => return (frames, None),
            Taken::Ended(ended) => return (frames, Some(ended)),
            Taken::Waiting => assert_eq!(
                crate::event::wait_any(&[reader.event()], Some(Duration::from_secs(10)))
                    .expect("waited"),
                Some(0),
                "a read finishes"
            ),
        }
    }
}

#[test]
fn an_event_reader_hands_out_frames_whole_and_reports_the_end_inside_one() {
    let (ours, theirs) = pipe(Flow::Inbound, 4096, End::Synchronous).expect("a pipe");
    let mut reader = EventReader::new(ours, 4096).expect("a reader");
    let mut writer = File::from(theirs);
    let mut stream = framed(b"first");
    stream.extend(framed(b"second"));
    let third = framed(b"third");
    // The first frame and part of the second; then the rest of the
    // second and part of the third, which the end cuts short.
    writer.write_all(&stream[..40]).expect("written");
    assert_eq!(take_frames(&mut reader).0, [b"first".to_vec()]);
    writer.write_all(&stream[40..]).expect("written");
    writer.write_all(&third[..10]).expect("written");
    assert_eq!(take_frames(&mut reader).0, [b"second".to_vec()]);
    drop(writer);
    let (frames, ended) = take_frames(&mut reader);
    assert_eq!(frames, Vec::<Vec<u8>>::new());
    let error = ended.expect("ended").expect_err("cut short");
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
}

#[test]
fn an_event_writer_finishes_a_write_larger_than_the_pipe_whole_while_another_event_is_set() {
    let (ours, theirs) = pipe(Flow::Outbound, 4096, End::Overlapped).expect("a pipe");
    let mut writer = EventWriter::new(ours).expect("a writer");
    let mut reader = EventReader::new(theirs, 4096).expect("a reader");
    let large = vec![7u8; 300_000];
    let written = writer
        .start(|buffer| {
            put_frame(buffer, |body| {
                body.extend_from_slice(&large);
                Ok(())
            })?;
            put_frame(buffer, |body| {
                body.extend_from_slice(b"after");
                Ok(())
            })
        })
        .expect("started");
    assert!(!written, "a write larger than the pipe pends");
    // Another event, as a host's command event, set while the write
    // pends: the wait sees it, and the write goes on.
    let command = Event::new().expect("an event");
    command.set();
    assert_eq!(
        crate::event::wait_any(&[writer.event(), &command], None).expect("waited"),
        Some(1)
    );
    assert!(writer.poll().is_none(), "the write is still in flight");
    assert!(
        take_frames(&mut reader).0 == [large],
        "the large frame is read whole"
    );
    assert_eq!(take_frames(&mut reader).0, [b"after".to_vec()]);
    writer.finish().expect("the write finished whole");
    drop(writer);
    let (frames, ended) = take_frames(&mut reader);
    assert_eq!(frames, Vec::<Vec<u8>>::new());
    assert!(ended.expect("ended").is_ok(), "a clean end between frames");
}
