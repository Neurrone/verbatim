//! A pipe's writing end, owned by one thread: every frame it is given, first
//! in, first out.

use std::collections::VecDeque;
use std::io;

use verbatim_log::{self as log, Category};

use crate::overlapped::{Completion, InFlight, PipeIo, PortFile, Started, Writes};

/// A pipe's writing end, owned by one thread and associated with that
/// thread's [`RootPort`](super::RootPort): every frame it is given is written, whole, in
/// order, one write in flight at a time. A write once started is always
/// finished. It is not `Send`, so it stays on the thread whose port its
/// completions reach:
///
/// ```compile_fail,E0277
/// fn sent<T: Send>() {}
/// sent::<verbatim_process::link::PipeWriter>();
/// ```
#[derive(Debug)]
pub struct PipeWriter {
    writing: Writing,
    /// Not `Send`: its write in flight completes on its owner's port, which
    /// only its owner's thread waits on.
    _owner: std::marker::PhantomData<*const ()>,
}

/// A [`PipeWriter`]'s lifecycle. Only the states that write own the slot,
/// the buffer and `OVERLAPPED` of the write in flight, so a writer that has
/// closed or failed holds no memory the kernel may still write; while a
/// write is in flight they hold only its [`InFlight`], so no other write
/// starts and its buffer is not touched.
#[derive(Debug)]
enum Writing {
    /// Nothing in flight.
    Idle { file: PortFile, slot: PipeIo },
    /// A write in flight, these frames after it.
    InFlight {
        file: PortFile,
        write: InFlight<PortFile, Writes>,
        queued: VecDeque<Vec<u8>>,
    },
    /// Closed by its owner with a write in flight: these frames are
    /// written, then the handle dropped.
    Closing {
        file: PortFile,
        write: InFlight<PortFile, Writes>,
        queued: VecDeque<Vec<u8>>,
    },
    /// Closed, everything written.
    Closed,
    /// A write failed; the handle is dropped and nothing more is written.
    Failed,
}

/// A [`PipeWriter`]'s state, as its owner may ask it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriterState {
    /// Nothing in flight.
    Idle,
    /// A write in flight.
    InFlight,
    /// Closing, its queue still being written.
    Closing,
    /// Closed, everything written.
    Closed,
    /// A write failed.
    Failed,
}

impl WriterState {
    /// Whether the writer will write nothing more: closed, or failed.
    #[must_use]
    pub const fn ended(self) -> bool {
        match self {
            Self::Closed | Self::Failed => true,
            Self::Idle | Self::InFlight | Self::Closing => false,
        }
    }
}

/// Why a frame was not written.
#[derive(Debug)]
pub enum Unsent {
    /// The writer was closing, closed or had failed: a defect of its
    /// owner's, which sends nothing after the end.
    Ended,
    /// The write failed; the writer has failed with it.
    Failed(io::Error),
}

impl PipeWriter {
    /// Writes `file`, associated with its owner's [`RootPort`](super::root_port::RootPort).
    #[must_use]
    pub fn new(file: PortFile) -> Self {
        Self {
            writing: Writing::Idle {
                file,
                slot: PipeIo::new(0),
            },
            _owner: std::marker::PhantomData,
        }
    }

    /// Its state.
    #[must_use]
    pub fn state(&self) -> WriterState {
        match self.writing {
            Writing::Idle { .. } => WriterState::Idle,
            Writing::InFlight { .. } => WriterState::InFlight,
            Writing::Closing { .. } => WriterState::Closing,
            Writing::Closed => WriterState::Closed,
            Writing::Failed => WriterState::Failed,
        }
    }

    /// How many frames wait behind the write in flight: what a subscriber
    /// that reads nothing has let pile up.
    #[must_use]
    pub fn queued(&self) -> usize {
        match &self.writing {
            Writing::InFlight { queued, .. } | Writing::Closing { queued, .. } => queued.len(),
            Writing::Idle { .. } | Writing::Closed | Writing::Failed => 0,
        }
    }

    /// The key its completions carry, while it has a handle.
    #[must_use]
    pub fn key(&self) -> Option<usize> {
        match &self.writing {
            Writing::Idle { file, .. }
            | Writing::InFlight { file, .. }
            | Writing::Closing { file, .. } => Some(file.key()),
            Writing::Closed | Writing::Failed => None,
        }
    }

    /// Whether `completion` is its write's.
    #[must_use]
    pub fn owns(&self, completion: &Completion) -> bool {
        match &self.writing {
            Writing::InFlight { write, .. } | Writing::Closing { write, .. } => {
                write.owns(completion)
            }
            Writing::Idle { .. } | Writing::Closed | Writing::Failed => false,
        }
    }

    /// Writes `frame` now when nothing is in flight, else after the frames
    /// before it.
    ///
    /// # Errors
    ///
    /// [`Unsent::Ended`] once closing, closed or failed, which is logged as
    /// a defect; [`Unsent::Failed`] when the write failed, the writer having
    /// failed with it.
    pub fn send(&mut self, frame: Vec<u8>) -> Result<(), Unsent> {
        match std::mem::replace(&mut self.writing, Writing::Failed) {
            Writing::Idle { file, slot } => {
                let mut queued = VecDeque::from([frame]);
                self.write_queued(file, slot, &mut queued, false)
                    .map_err(Unsent::Failed)
            }
            Writing::InFlight {
                file,
                write,
                mut queued,
            } => {
                queued.push_back(frame);
                self.writing = Writing::InFlight {
                    file,
                    write,
                    queued,
                };
                Ok(())
            }
            ended @ (Writing::Closing { .. } | Writing::Closed | Writing::Failed) => {
                self.writing = ended;
                log::defect!(Category::Processes, state = ?self.state(),
                    "a frame was sent to a pipe writer after its end"
                );
                Err(Unsent::Ended)
            }
        }
    }

    /// Takes `completion`, its write's ([`owns`](Self::owns)), and writes
    /// the frames queued after it; a closing writer with none left drops
    /// its handle.
    ///
    /// # Errors
    ///
    /// Returns the error of the write that failed, the writer having
    /// failed with it; or an error, logged as a defect and the writer left
    /// as it was, when the completion is not its write's.
    pub fn complete(&mut self, completion: &Completion) -> io::Result<()> {
        let (file, write, mut queued, closing) =
            match std::mem::replace(&mut self.writing, Writing::Failed) {
                Writing::InFlight {
                    file,
                    write,
                    queued,
                } => (file, write, queued, false),
                Writing::Closing {
                    file,
                    write,
                    queued,
                } => (file, write, queued, true),
                other @ (Writing::Idle { .. } | Writing::Closed | Writing::Failed) => {
                    self.writing = other;
                    let unowned = "a write's completion with no write in flight";
                    log::defect!(Category::Processes, state = ?self.state(), "{unowned}");
                    return Err(io::Error::other(unowned));
                }
            };
        let slot = match write.complete(&file, completion) {
            Ok((slot, Ok(_))) => slot,
            Ok((_, Err(error))) => {
                log::handled!(
                    Category::Processes,
                    %error, "a write failed; the pipe writer has failed"
                );
                return Err(error);
            }
            Err(write) => {
                self.writing = if closing {
                    Writing::Closing {
                        file,
                        write,
                        queued,
                    }
                } else {
                    Writing::InFlight {
                        file,
                        write,
                        queued,
                    }
                };
                let unowned = "a completion that is not the write's";
                log::defect!(Category::Processes, state = ?self.state(), "{unowned}");
                return Err(io::Error::other(unowned));
            }
        };
        self.write_queued(file, slot, &mut queued, closing)
    }

    /// Closes it: at once when nothing is in flight, else once the frames
    /// queued are written. Closing a writer that is closing, closed or has
    /// failed does nothing.
    pub fn close(&mut self) {
        self.writing = match std::mem::replace(&mut self.writing, Writing::Failed) {
            Writing::Idle { file, slot } => {
                drop((file, slot));
                Writing::Closed
            }
            Writing::InFlight {
                file,
                write,
                queued,
            } => Writing::Closing {
                file,
                write,
                queued,
            },
            other @ (Writing::Closing { .. } | Writing::Closed | Writing::Failed) => other,
        };
    }

    /// Writes `queued` in order until a write pends or none is left, and
    /// sets the state that follows: in flight or closing while one pends,
    /// else idle, or closed when `closing`.
    fn write_queued(
        &mut self,
        file: PortFile,
        mut slot: PipeIo,
        queued: &mut VecDeque<Vec<u8>>,
        closing: bool,
    ) -> io::Result<()> {
        while let Some(frame) = queued.pop_front() {
            slot = match slot.write(&file, &frame) {
                Started::Done(slot, moved) if moved == frame.len() => slot,
                Started::Done(_, moved) => {
                    log::warning!(
                        Category::Processes,
                        moved,
                        length = frame.len(),
                        "a write took part of a frame; the pipe writer has failed"
                    );
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "a write took part of a frame",
                    ));
                }
                Started::Pending(write) => {
                    let queued = std::mem::take(queued);
                    self.writing = if closing {
                        Writing::Closing {
                            file,
                            write,
                            queued,
                        }
                    } else {
                        Writing::InFlight {
                            file,
                            write,
                            queued,
                        }
                    };
                    return Ok(());
                }
                Started::Failed(_, error) => {
                    log::handled!(
                        Category::Processes,
                        %error, "a write failed; the pipe writer has failed"
                    );
                    return Err(error);
                }
            };
        }
        self.writing = if closing {
            drop((file, slot));
            Writing::Closed
        } else {
            Writing::Idle { file, slot }
        };
        Ok(())
    }
}
