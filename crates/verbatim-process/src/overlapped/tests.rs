//! The overlapped pipes' tests: opening, reading, writing and cancelling.

use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::sync::Mutex;

use windows::Wdk::Storage::FileSystem::{
    FILE_MODE_INFORMATION, FILE_SYNCHRONOUS_IO_ALERT, FILE_SYNCHRONOUS_IO_NONALERT,
    FileModeInformation, NtQueryInformationFile,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;

use super::new_pipe::opened_once;
use super::*;

/// A failure to open the pipe file system's root is not kept: the
/// next call opens it, and only a success is kept.
#[test]
fn a_failed_open_is_tried_again_and_only_a_success_is_kept() {
    let slot = Mutex::new(None);
    assert_eq!(opened_once(&slot, || Err::<isize, i32>(5)), Err(5));
    assert_eq!(opened_once(&slot, || Ok::<isize, i32>(7)), Ok(7));
    assert_eq!(
        opened_once(&slot, || -> Result<isize, i32> { panic!("opened again") }),
        Ok(7)
    );
}

/// Whether `handle` was opened for synchronous I/O.
fn is_synchronous(handle: &OwnedHandle) -> bool {
    let mut mode = FILE_MODE_INFORMATION::default();
    let mut status = IO_STATUS_BLOCK::default();
    // SAFETY: an open handle; `mode` is the class's structure, written
    // by the call.
    unsafe {
        NtQueryInformationFile(
            HANDLE(handle.as_raw_handle()),
            &raw mut status,
            (&raw mut mode).cast(),
            u32::try_from(size_of::<FILE_MODE_INFORMATION>()).expect("small"),
            FileModeInformation,
        )
    }
    .ok()
    .expect("the mode is readable");
    mode.Mode & (FILE_SYNCHRONOUS_IO_NONALERT.0 | FILE_SYNCHRONOUS_IO_ALERT.0) != 0
}

#[test]
fn the_other_end_is_overlapped_or_synchronous_as_asked() {
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    assert!(!is_synchronous(&ours), "Verbatim's end is overlapped");
    assert!(!is_synchronous(&theirs), "the other end is overlapped");
    let (_, theirs) = pipe(Flow::Outbound, 0, End::Synchronous).expect("a pipe");
    assert!(is_synchronous(&theirs), "the other end is synchronous");
}

#[test]
fn a_read_on_an_overlapped_other_end_waits_and_completes_through_the_port() {
    let port = Port::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let ours = port.associate(ours, 1).expect("associated");
    let theirs = port.associate(theirs, 2).expect("associated");
    let Started::Pending(reading) = PipeIo::new(64).read(&theirs) else {
        panic!("the read waits");
    };
    assert!(matches!(
        PipeIo::new(0).write(&ours, b"three\n"),
        Started::Done(_, 6)
    ));
    let mut completions = Completions::with_capacity(4);
    assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
    let completion = completions.iter().next().expect("one completion");
    assert_eq!(completion.key, 2);
    let (slot, read) = reading.complete(&theirs, &completion).expect("its own");
    assert_eq!(read.expect("read"), 6);
    assert_eq!(slot.data().expect("finished"), b"three\n");
}

#[test]
fn an_overlapped_write_reaches_a_synchronous_end() {
    let port = Port::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Synchronous).expect("a pipe");
    let ours = port.associate(ours, 7).expect("associated");
    assert!(matches!(
        PipeIo::new(0).write(&ours, b"one\n"),
        Started::Done(_, 4)
    ));
    let mut read = [0u8; 4];
    File::from(theirs).read_exact(&mut read).expect("read");
    assert_eq!(&read, b"one\n");
}

#[test]
fn a_read_that_waits_completes_through_the_port_when_a_synchronous_end_writes() {
    let port = Port::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
    let ours = port.associate(ours, 9).expect("associated");
    let Started::Pending(reading) = PipeIo::new(64).read(&ours) else {
        panic!("the read waits");
    };
    File::from(theirs).write_all(b"two\n").expect("written");
    let mut completions = Completions::with_capacity(4);
    assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
    let completion = completions.iter().next().expect("one completion");
    assert_eq!(completion.key, 9);
    assert!(reading.owns(&completion));
    let (slot, read) = reading.complete(&ours, &completion).expect("its own");
    assert_eq!(read.expect("read"), 4);
    assert_eq!(slot.data().expect("finished"), b"two\n");
}

/// A completion of an earlier operation on the same slot, which names
/// its `OVERLAPPED` too, does not end a later operation still in
/// flight: the slot stays in flight until the kernel is done with it.
#[test]
fn a_stale_completion_does_not_end_the_slots_next_operation() {
    let port = Port::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
    let ours = port.associate(ours, 9).expect("associated");
    let mut theirs = File::from(theirs);
    let Started::Pending(reading) = PipeIo::new(64).read(&ours) else {
        panic!("the read waits");
    };
    theirs.write_all(b"one\n").expect("written");
    let mut completions = Completions::with_capacity(4);
    assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
    let first = completions.iter().next().expect("one completion");
    // What a kept copy of the first completion would be.
    let stale = Completion {
        key: first.key,
        overlapped: first.overlapped,
    };
    let (slot, read) = reading.complete(&ours, &first).expect("its own");
    assert_eq!(read.expect("read"), 4);
    let Started::Pending(reading) = slot.read(&ours) else {
        panic!("the second read waits");
    };
    assert!(reading.owns(&stale), "the same slot, so the same address");
    let Err(reading) = reading.complete(&ours, &stale) else {
        panic!("a stale completion ended a read still in flight");
    };
    theirs.write_all(b"two\n").expect("written");
    assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
    let second = completions.iter().next().expect("one completion");
    let (slot, read) = reading.complete(&ours, &second).expect("its own");
    assert_eq!(read.expect("read"), 4);
    assert_eq!(slot.data().expect("finished"), b"two\n");
}

/// A write far larger than its pipe's buffer, which waits until the
/// other end reads it.
const LARGE: usize = 64 * 1024;

/// A completion that is not the operation's is refused, and the
/// operation stays in flight, then completes with its own.
#[test]
fn a_completion_not_of_the_operation_in_flight_is_refused() {
    let port = Port::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
    let ours = port.associate(ours, 4).expect("associated");
    port.post(4).expect("posted");
    let mut completions = Completions::with_capacity(4);
    assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
    let posted = completions.iter().next().expect("one completion");
    let Started::Pending(reading) = PipeIo::new(64).read(&ours) else {
        panic!("the read waits");
    };
    assert!(!reading.owns(&posted));
    let Err(reading) = reading.complete(&ours, &posted) else {
        panic!("the completion is not the read's");
    };
    File::from(theirs).write_all(b"five!").expect("written");
    assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
    let completion = completions.iter().next().expect("one completion");
    let (slot, read) = reading.complete(&ours, &completion).expect("its own");
    assert_eq!(read.expect("read"), 5);
    assert_eq!(slot.data().expect("finished"), b"five!");
}

/// A write on an event's file that waits ends by polling once the
/// other end has read it all, and a poll before then gives the write
/// back, still in flight.
#[test]
fn a_write_on_an_events_file_ends_when_polled_after_it_finishes() {
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Synchronous).expect("a pipe");
    let file = EventFile::new(ours).expect("an event file");
    let bytes = vec![7u8; LARGE];
    let Started::Pending(writing) = PipeIo::new(0).write(&file, &bytes) else {
        panic!("the write waits");
    };
    let Err(writing) = writing.poll(&file) else {
        panic!("the write has not finished");
    };
    let mut read = vec![0u8; LARGE];
    File::from(theirs).read_exact(&mut read).expect("read");
    assert_eq!(read, bytes);
    let (_, written) = writing.wait(&file).expect("the wait");
    assert_eq!(written.expect("written"), LARGE);
}

/// A cancelled read on a port ends through the port, aborted.
#[test]
fn a_cancelled_read_on_a_port_ends_aborted_through_the_port() {
    let port = Port::new().expect("a port");
    let (ours, _theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
    let ours = port.associate(ours, 6).expect("associated");
    let Started::Pending(reading) = PipeIo::new(64).read(&ours) else {
        panic!("the read waits");
    };
    reading.cancel(&ours);
    let mut completions = Completions::with_capacity(4);
    assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
    let completion = completions.iter().next().expect("one completion");
    let (_, read) = reading.complete(&ours, &completion).expect("its own");
    assert_eq!(
        read.expect_err("cancelled").raw_os_error(),
        Some(
            windows::Win32::Foundation::ERROR_OPERATION_ABORTED
                .0
                .cast_signed()
        )
    );
}
