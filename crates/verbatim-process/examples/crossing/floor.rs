//! The platform alone: fixed-size messages over `PipeIo`, with no framing, no
//! sender and no relay.

use std::convert::Infallible;
use std::io;
use std::sync::{Mutex, PoisonError};

use verbatim_process::overlapped::{
    Completion, Completions, InFlight, PipeIo, Port, PortFile, Reads, Started, Writes,
};

use crate::{Message, fail};

/// One end's writes in the floor shape: a slot whose writes are expected
/// to complete at once, a round never filling the pipe; one that pends is
/// finished by the thread serving the port.
pub(super) struct FloorWriter {
    pub(super) file: PortFile,
    pub(super) slot: Mutex<FloorSlot>,
}

/// A floor writer's slot: idle, or its write pending; `Moving` only while
/// the lock is held.
pub(super) enum FloorSlot {
    Idle(PipeIo),
    Writing(InFlight<PortFile, Writes>),
    Moving,
}

impl FloorWriter {
    pub(super) fn new(file: PortFile) -> Self {
        Self {
            file,
            slot: Mutex::new(FloorSlot::Idle(PipeIo::new(0))),
        }
    }

    pub(super) fn write(&self, message: &Message, bytes: usize) {
        let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        let FloorSlot::Idle(idle) = std::mem::replace(&mut *slot, FloorSlot::Moving) else {
            fail("a floor write while one pends");
        };
        let started = idle
            .write_with(&self.file, |buffer| {
                message.put(buffer, bytes);
                Ok::<(), Infallible>(())
            })
            .unwrap_or_else(|(_, never)| match never {});
        *slot = match started {
            Started::Done(idle, moved) => {
                assert_eq!(moved, bytes, "a whole message written");
                FloorSlot::Idle(idle)
            }
            Started::Pending(writing) => FloorSlot::Writing(writing),
            Started::Failed(_, error) => fail(&format!("a floor write: {error}")),
        };
    }

    pub(super) fn complete(&self, completion: &Completion) {
        let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        let FloorSlot::Writing(writing) = std::mem::replace(&mut *slot, FloorSlot::Moving) else {
            fail("a floor write's completion with none pending");
        };
        let Ok((idle, moved)) = writing.complete(&self.file, completion) else {
            fail("a completion not the floor write's");
        };
        let moved = moved.unwrap_or_else(|error| fail(&format!("a pended floor write: {error}")));
        assert!(moved > 0, "a pended write moved its bytes");
        *slot = FloorSlot::Idle(idle);
    }
}

/// One end's reads in the floor shape, gathering fixed-size messages.
pub(super) struct FloorReader {
    file: PortFile,
    /// The slot while no read is in flight.
    idle: Option<PipeIo>,
    /// The read in flight.
    reading: Option<InFlight<PortFile, Reads>>,
    gathered: Vec<u8>,
}

impl FloorReader {
    pub(super) fn new(file: PortFile, bytes: usize) -> Self {
        Self {
            file,
            idle: Some(PipeIo::new(bytes)),
            reading: None,
            gathered: Vec::new(),
        }
    }

    /// Reads until a read pends, handing out each whole message as it is
    /// read; returns false when the writer has closed its end. `completion`
    /// is the read's completion, or `None` to start reading.
    pub(super) fn take(
        &mut self,
        completion: Option<&Completion>,
        bytes: usize,
        mut message: impl FnMut(Message),
    ) -> bool {
        let (mut slot, mut done) = match completion {
            Some(completion) => {
                let reading = self
                    .reading
                    .take()
                    .unwrap_or_else(|| fail("a read's completion with none pending"));
                let Ok((slot, done)) = reading.complete(&self.file, completion) else {
                    fail("a completion not the floor read's");
                };
                (slot, Some(done))
            }
            None => (
                self.idle
                    .take()
                    .unwrap_or_else(|| fail("a start with a read pending")),
                None,
            ),
        };
        loop {
            if let Some(done) = done.take() {
                match done {
                    Ok(0) => return false,
                    Ok(_) => {
                        self.gathered
                            .extend_from_slice(slot.data().expect("a finished read"));
                        while self.gathered.len() >= bytes {
                            let whole: Vec<u8> = self.gathered.drain(..bytes).collect();
                            message(Message::parse(&whole, bytes));
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::BrokenPipe => return false,
                    Err(error) => fail(&format!("a floor read: {error}")),
                }
            }
            slot = match slot.read(&self.file) {
                Started::Pending(reading) => {
                    self.reading = Some(reading);
                    return true;
                }
                Started::Done(slot, moved) => {
                    done = Some(Ok(moved));
                    slot
                }
                Started::Failed(slot, error) => {
                    done = Some(Err(error));
                    slot
                }
            };
        }
    }
}

pub(super) const READ_KEY: usize = 1;
pub(super) const WRITE_KEY: usize = 2;

impl FloorReader {
    /// Waits for the read in flight to end once the child has gone, so its
    /// memory is not freed under it.
    pub(super) fn take_end(
        &mut self,
        port: &Port,
        completions: &mut Completions,
        bytes: usize,
    ) -> bool {
        port.wait(completions, None)
            .unwrap_or_else(|error| fail(&format!("waiting: {error}")));
        let mut open = true;
        for completion in completions.iter() {
            if completion.key == READ_KEY {
                open = self.take(Some(&completion), bytes, |_| {
                    panic!("a message after the last round")
                });
            }
        }
        open
    }
}
