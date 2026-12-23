//! The queue with files: a pipe's reads and the items posted to one port,
//! each wait ended by something already done.

use std::fs::File;
use std::io::{self, Write as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use super::{FIRST_FILE_KEY, ITEM_KEY, PortQueue, Received, port_queue};
use crate::overlapped::{Completion, End, Flow, Port, pipe};
use crate::transport::{EVENT_PIPE_BUFFER, PortReader, Reading, Took, put_frame};

/// How long a test waits for what is already on its way.
const BOUND: Duration = Duration::from_secs(10);

fn framed(body: &[u8]) -> Vec<u8> {
    let mut buffer = Vec::new();
    put_frame(&mut buffer, |buffer| {
        buffer.extend_from_slice(body);
        Ok(())
    })
    .expect("framed");
    buffer
}

/// A reader on a new pipe whose file is `queue`'s, nothing read yet, and the
/// pipe's writing end.
fn reader<T: Send>(queue: &mut PortQueue<T>) -> (PortReader, File) {
    let (ours, theirs) = pipe(Flow::Inbound, 4096, End::Synchronous).expect("a pipe");
    let file = queue.associate(ours).expect("associated");
    (PortReader::new(file), File::from(theirs))
}

/// The next thing `queue` holds, an item.
fn item<T: Send + std::fmt::Debug>(queue: &mut PortQueue<T>) -> T {
    match queue.recv_timeout(BOUND) {
        Received::Item(item) => item,
        other @ (Received::Io(_) | Received::TimedOut | Received::Closed) => {
            panic!("not an item: {other:?}")
        }
    }
}

/// The next thing `queue` holds, a completion.
fn io<T: Send + std::fmt::Debug>(queue: &mut PortQueue<T>) -> Completion {
    match queue.recv_timeout(BOUND) {
        Received::Io(completion) => completion,
        other @ (Received::Item(_) | Received::TimedOut | Received::Closed) => {
            panic!("not a completion: {other:?}")
        }
    }
}

/// Asserts that `queue` holds nothing.
fn empty<T: Send + std::fmt::Debug>(queue: &mut PortQueue<T>) {
    let next = queue.recv_timeout(Duration::ZERO);
    assert!(matches!(next, Received::TimedOut), "{next:?}");
}

/// The bodies `reader` hands on at `completion`, and what became of it.
fn taken(reader: &mut PortReader, completion: &Completion) -> (Vec<Vec<u8>>, Took) {
    let mut bodies = Vec::new();
    let took = reader.take_one(completion, |parts| {
        bodies.push(parts.body.to_vec());
        Ok(())
    });
    (bodies, took)
}

/// [`taken`], of a pipe that stays open.
fn read(reader: &mut PortReader, completion: &Completion) -> Vec<Vec<u8>> {
    let (bodies, took) = taken(reader, completion);
    assert!(matches!(took, Took::Open), "{took:?}");
    bodies
}

fn waits(reading: &Reading) {
    assert!(matches!(reading, Reading::Waiting), "{reading:?}");
}

fn kept(reading: &Reading) {
    assert!(matches!(reading, Reading::Yielded), "{reading:?}");
}

#[test]
fn two_posters_and_two_files_share_one_order() {
    let (poster, mut queue) = port_queue::<u32>().expect("a queue");
    let (mut first, mut to_first) = reader(&mut queue);
    let (mut second, mut to_second) = reader(&mut queue);
    assert_ne!(first.key(), second.key());
    waits(&first.read_on(&queue));
    waits(&second.read_on(&queue));
    poster.send(1).expect("posted");
    to_second.write_all(&framed(b"second")).expect("written");
    let other = poster.clone();
    thread::spawn(move || other.send(2).expect("posted"))
        .join()
        .expect("the thread ends");
    to_first.write_all(&framed(b"first")).expect("written");
    poster.send(3).expect("posted");

    assert_eq!(item(&mut queue), 1);
    let completion = io(&mut queue);
    assert_eq!(completion.key, second.key());
    assert_eq!(read(&mut second, &completion), [b"second"]);
    assert_eq!(item(&mut queue), 2);
    let completion = io(&mut queue);
    assert_eq!(completion.key, first.key());
    assert_eq!(read(&mut first, &completion), [b"first"]);
    assert_eq!(item(&mut queue), 3);
}

/// A pipe that holds many reads' worth of frames, all in one write, so that
/// every read after the first completes at once. A cut posted while one read's
/// frames wait is taken after them and before any other's.
#[test]
fn a_cut_is_taken_after_at_most_one_read_of_a_full_pipe() {
    const READS: usize = 6;
    let (poster, mut queue) = port_queue::<&str>().expect("a queue");
    let (mut reader, mut writer) = reader(&mut queue);
    waits(&reader.read_on(&queue));
    let frame = framed(&[b'x'; 1000]);
    let count = READS * usize::try_from(EVENT_PIPE_BUFFER).expect("it fits") / frame.len();
    let stream = frame.repeat(count);
    let writing = thread::spawn(move || writer.write_all(&stream).expect("written"));

    // The one write has come, so the pipe holds the rest of it.
    let completion = io(&mut queue);
    let mut frames = read(&mut reader, &completion).len();
    assert!(frames > 0 && frames < count, "one read's: {frames}");
    kept(&reader.read_on(&queue));
    // The next read's wake waits: the cut goes behind that read alone.
    poster.send("cut").expect("posted");
    let completion = io(&mut queue);
    frames += read(&mut reader, &completion).len();
    kept(&reader.read_on(&queue));
    assert!(frames < count, "the pipe holds more: {frames}");
    assert_eq!(item(&mut queue), "cut");

    // The rest comes whole.
    while frames < count {
        let completion = io(&mut queue);
        frames += read(&mut reader, &completion).len();
        let _ = reader.read_on(&queue);
    }
    assert_eq!(frames, count);
    writing.join().expect("the writer");
}

#[test]
fn a_read_that_completes_at_once_comes_behind_what_was_posted_before_it() {
    let (poster, mut queue) = port_queue::<u32>().expect("a queue");
    let (mut reader, mut writer) = reader(&mut queue);
    writer.write_all(&framed(b"early")).expect("written");
    poster.send(1).expect("posted");
    kept(&reader.read_on(&queue));
    // Asked again, it starts no other read and posts no other wake.
    kept(&reader.read_on(&queue));
    poster.send(2).expect("posted");
    assert_eq!(item(&mut queue), 1);
    let completion = io(&mut queue);
    assert!(completion.is_posted(), "the read skipped the port");
    assert_eq!(read(&mut reader, &completion), [b"early"]);
    assert_eq!(item(&mut queue), 2);
    empty(&mut queue);
    waits(&reader.read_on(&queue));
    waits(&reader.read_on(&queue));
    writer.write_all(&framed(b"later")).expect("written");
    let completion = io(&mut queue);
    assert_eq!(read(&mut reader, &completion), [b"later"]);
    empty(&mut queue);
}

/// The writer has gone before the end is read: it comes at a turn of its own,
/// after the last frame and behind what was posted before.
#[test]
fn a_pipes_end_found_at_once_comes_after_its_frames() {
    let (poster, mut queue) = port_queue::<u32>().expect("a queue");
    let (mut reader, mut writer) = reader(&mut queue);
    writer.write_all(&framed(b"last")).expect("written");
    drop(writer);
    kept(&reader.read_on(&queue));
    let completion = io(&mut queue);
    assert_eq!(read(&mut reader, &completion), [b"last"]);
    poster.send(1).expect("posted");
    kept(&reader.read_on(&queue));
    assert_eq!(item(&mut queue), 1);
    let completion = io(&mut queue);
    let (bodies, took) = taken(&mut reader, &completion);
    assert_eq!(bodies, Vec::<Vec<u8>>::new());
    assert!(matches!(took, Took::Ended(Ok(()))), "{took:?}");
    let Reading::Ended(Err(error)) = reader.read_on(&queue) else {
        panic!("it reads on after its end");
    };
    assert_eq!(error.to_string(), "the reading had already ended");
    empty(&mut queue);
}

#[test]
fn a_pipes_end_inside_a_frame_is_an_error_to_a_read_in_flight() {
    let (_poster, mut queue) = port_queue::<u32>().expect("a queue");
    let (mut reader, mut writer) = reader(&mut queue);
    waits(&reader.read_on(&queue));
    writer
        .write_all(&framed(b"cut short")[..5])
        .expect("written");
    let completion = io(&mut queue);
    assert_eq!(read(&mut reader, &completion), Vec::<Vec<u8>>::new());
    waits(&reader.read_on(&queue));
    drop(writer);
    let completion = io(&mut queue);
    let (_, took) = taken(&mut reader, &completion);
    let Took::Ended(Err(error)) = took else {
        panic!("no error: {took:?}");
    };
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
}

/// How a host's pipe is closed: its read is cancelled, and the reader dropped
/// once that read's completion has come through the queue.
#[test]
fn a_cancelled_read_settles_through_the_queue() {
    let (_poster, mut queue) = port_queue::<u32>().expect("a queue");
    let (mut reader, _writer) = reader(&mut queue);
    waits(&reader.read_on(&queue));
    assert!(reader.cancel(), "a read was in flight");
    let completion = io(&mut queue);
    assert!(reader.settle(&completion));
    assert!(!reader.cancel(), "nothing is in flight");
}

/// Counts its drops.
#[derive(Debug)]
struct Counted(Arc<AtomicUsize>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// The queue goes with one read in flight, one kept with its wake on the port,
/// and an item between them never taken: the item is dropped once, and each
/// pipe is closed with its reader, whichever goes first.
#[test]
fn a_queue_dropped_with_reads_in_flight_drops_its_items_and_leaves_the_pipes_to_their_readers() {
    for readers_first in [false, true] {
        let dropped = Arc::new(AtomicUsize::new(0));
        let (poster, mut queue) = port_queue::<Counted>().expect("a queue");
        let (mut in_flight, mut to_in_flight) = reader(&mut queue);
        let (mut ready, mut to_ready) = reader(&mut queue);
        waits(&in_flight.read_on(&queue));
        to_ready.write_all(&framed(b"kept")).expect("written");
        kept(&ready.read_on(&queue));
        poster.send(Counted(Arc::clone(&dropped))).expect("posted");
        let readers = [in_flight, ready];
        if readers_first {
            drop(readers);
            drop(queue);
        } else {
            drop(queue);
            to_ready
                .write_all(b"a reader's pipe is open")
                .expect("written");
            drop(readers);
        }
        for writer in [&mut to_in_flight, &mut to_ready] {
            let refused = writer.write_all(b"x").expect_err("its reader has gone");
            // ERROR_NO_DATA, a pipe being closed, or ERROR_BROKEN_PIPE.
            assert_eq!(refused.kind(), io::ErrorKind::BrokenPipe, "{refused:?}");
        }
        assert!(poster.send(Counted(Arc::clone(&dropped))).is_err());
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "the refused one alone");
        drop(poster);
        assert_eq!(dropped.load(Ordering::SeqCst), 2);
    }
}

/// Another port's file can have an item's key, whose packet the queue would
/// take for a box, so a wake is posted for the queue's own files alone.
#[test]
fn a_wake_for_another_ports_file_is_refused() {
    let (_poster, mut queue) = port_queue::<u32>().expect("a queue");
    let port = Port::new().expect("a port");
    for key in [ITEM_KEY, FIRST_FILE_KEY] {
        let (ours, _theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
        let file = port.associate(ours, key).expect("associated");
        assert!(queue.wake(&file).is_err(), "key {key}");
    }
    empty(&mut queue);
}

#[test]
fn a_wait_for_items_alone_passes_over_a_files_completion() {
    let (poster, mut queue) = port_queue::<u32>().expect("a queue");
    let (mut reader, mut writer) = reader(&mut queue);
    waits(&reader.read_on(&queue));
    writer.write_all(&framed(b"frame")).expect("written");
    poster.send(1).expect("posted");
    assert_eq!(queue.recv(), Some(1));
    assert_eq!(queue.try_recv(), None);
}
