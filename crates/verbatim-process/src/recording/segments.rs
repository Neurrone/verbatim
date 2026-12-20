//! The Windows [`Sink`]: a log's memory-mapped segments, and the segment
//! thread that makes and retires them. The sink lives inside the recorder's lock and never waits: it
//! copies a line into the current segment, asks the segment thread for the
//! next once the current is half used, takes the answer with `try_recv`
//! when a line does not fit, and hands every segment it is done with back
//! to the thread, so that no system call is made under the lock but the
//! channel's send.

use std::mem::ManuallyDrop;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError};

use verbatim_log::{self as log, Category};
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::{
    Appended, NumberedLine, Offered, Placed, STOPPED_ROOM, Sink, Window,
};
use verbatim_win32::segment::{self, Mapped, NewSegment, SEGMENT_BYTES};

/// The longest line a segment can take: its size less the room kept for
/// the log's last lines.
const LONGEST_LINE: usize = SEGMENT_BYTES - STOPPED_ROOM;

/// The written bytes at which the next segment is asked for.
const HALF: usize = SEGMENT_BYTES / 2;

/// A made segment, or why it could not be made.
type Made = Result<Mapped, String>;

/// The segment thread's one input.
#[derive(Debug)]
enum SegmentWork {
    /// Create the file new at full size, map it whole, touch each page and
    /// answer.
    Make {
        /// The file's path.
        path: PathBuf,
        /// The request's only answer.
        answer: SyncSender<Made>,
    },
    /// Unmap and close what the sink gives back.
    Retire(Retired),
}

/// What the sink gives back to the segment thread.
#[derive(Debug)]
enum Retired {
    /// A filled segment, or the current one at a stop.
    Mapped(Mapped),
    /// The current segment of a log whose recorder could not start:
    /// unmapped and deleted.
    Abandoned(Mapped),
    /// At a stop, a request's receiver: the thread takes its answer and
    /// unmaps it.
    Asked(Receiver<Made>),
}

/// What the sink's drop does with its current segment.
#[derive(Clone, Copy, Debug)]
enum Ending {
    /// Unmaps it, keeping what it holds: the log's end.
    Keep,
    /// Unmaps and deletes it: its recorder could not start
    /// ([`Sink::abandon`]).
    Delete,
}

/// The next segment's state.
#[derive(Debug)]
enum Next {
    /// Not asked: the current segment is less than half used.
    Idle,
    /// Asked: the answer waits in its channel until taken.
    Asked(Receiver<Made>),
}

/// What names each segment of a log: its folder and the log's id.
#[derive(Clone, Debug)]
pub struct SegmentNames {
    /// The recording's folder.
    pub folder: PathBuf,
    /// The log's id.
    pub id: LogId,
}

impl SegmentNames {
    /// The path of segment `number`: `<id>-<number>.jsonl`.
    #[must_use]
    pub fn path(&self, number: NonZeroU32) -> PathBuf {
        self.folder.join(format!("{}-{number}.jsonl", self.id))
    }
}

/// A log's segments, the Windows [`Sink`].
#[derive(Debug)]
pub struct Segments {
    /// The current segment, taken only by `Drop`.
    current: ManuallyDrop<Mapped>,
    /// What `Drop` does with the current segment.
    ending: Ending,
    /// The current segment's number in its log.
    number: NonZeroU32,
    /// The next segment's state.
    next: Next,
    /// The segment thread's channel; the sink holds its only sender.
    server: Sender<SegmentWork>,
    /// What names each segment.
    names: SegmentNames,
}

/// Why a log's segments could not start: the first segment could not be
/// mapped, or the thread could not be spawned. The first segment's file is
/// deleted.
#[derive(Debug)]
pub struct NotStarted(pub String);

impl std::fmt::Display for NotStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Segments {
    /// Maps and touches `first`, the log's first segment, which the
    /// starting thread created, on the calling thread; then spawns the
    /// segment thread and gives the sink holding its sender.
    ///
    /// # Errors
    ///
    /// `first` could not be mapped, or the thread could not be spawned;
    /// either way `first`'s file is unmapped and deleted.
    pub fn start(first: NewSegment, names: SegmentNames) -> Result<Self, NotStarted> {
        let mapped = first.map().map_err(|error| {
            NotStarted(format!(
                "the log's first segment could not be mapped: {error}"
            ))
        })?;
        let (server, work) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("verbatim-segments".to_owned())
            .spawn(move || serve(&work));
        if let Err(error) = spawned {
            let deleted = match mapped.delete() {
                Ok(()) => String::new(),
                Err(deleted) => format!("; its first segment could not be deleted: {deleted}"),
            };
            return Err(NotStarted(format!(
                "the segment thread could not be spawned: {error}{deleted}"
            )));
        }
        Ok(Self::over(mapped, names, server))
    }

    /// The sink over `first`, segment 1, sending to `server`.
    fn over(first: Mapped, names: SegmentNames, server: Sender<SegmentWork>) -> Self {
        Self {
            current: ManuallyDrop::new(first),
            ending: Ending::Keep,
            number: NonZeroU32::MIN,
            next: Next::Idle,
            server,
            names,
        }
    }

    /// Asks the segment thread for the next segment.
    fn ask(&mut self) -> Result<(), String> {
        let number = self
            .number
            .checked_add(1)
            .ok_or_else(|| "the log's segments ran out of numbers".to_owned())?;
        let (answer, receiver) = mpsc::sync_channel(1);
        let path = self.names.path(number);
        // A send fails only once the thread has ended, which only its panic
        // does: the request then comes back and is dropped here, and the
        // receiver reads `Disconnected` at its take.
        let _ = self.server.send(SegmentWork::Make { path, answer });
        self.next = Next::Asked(receiver);
        Ok(())
    }

    /// Takes the next segment if it is ready, retiring the current one.
    fn take(&mut self) -> Taken {
        let Next::Asked(receiver) = &self.next else {
            return match self.ask() {
                Ok(()) => Taken::NotReady,
                Err(why) => Taken::Failed(why),
            };
        };
        match receiver.try_recv() {
            Ok(Ok(mapped)) => {
                self.next = Next::Idle;
                let filled = std::mem::replace(&mut *self.current, mapped);
                self.number = self.number.saturating_add(1);
                self.retire(Retired::Mapped(filled));
                Taken::Ready
            }
            Ok(Err(why)) => {
                self.next = Next::Idle;
                Taken::Failed(why)
            }
            Err(TryRecvError::Empty) => Taken::NotReady,
            Err(TryRecvError::Disconnected) => {
                self.next = Next::Idle;
                Taken::Failed("the segment thread ended".to_owned())
            }
        }
    }

    /// Hands `retired` to the segment thread; once the thread has ended it
    /// comes back and is dropped here.
    fn retire(&self, retired: Retired) {
        let _ = self.server.send(SegmentWork::Retire(retired));
    }
}

/// What a take found.
enum Taken {
    /// The next segment is current.
    Ready,
    /// The segment thread has not answered yet, or was just asked.
    NotReady,
    /// The next segment could not be made.
    Failed(String),
}

impl Sink for Segments {
    fn append(&mut self, line: Offered<'_>) -> Appended {
        let line = line.text();
        if line.len() > LONGEST_LINE {
            return Appended::Lost;
        }
        if line.len() > self.current.room().saturating_sub(STOPPED_ROOM) {
            match self.take() {
                Taken::Ready => {}
                Taken::NotReady => return Appended::Lost,
                Taken::Failed(why) => return Appended::Failed(why),
            }
        }
        if !self.current.write(line) {
            return Appended::Failed(format!(
                "a line of {} bytes did not fit a new segment",
                line.len()
            ));
        }
        let asked = match self.next {
            Next::Idle => false,
            Next::Asked(_) => true,
        };
        if self.current.written() >= HALF
            && !asked
            && let Err(why) = self.ask()
        {
            return Appended::Failed(why);
        }
        Appended::Written {
            at: Placed::NotInRing,
            took: u64::try_from(line.len()).unwrap_or(u64::MAX),
        }
    }

    fn append_last(&mut self, lines: &[NumberedLine<'_>]) -> Appended {
        let text: Vec<u8> = lines
            .iter()
            .flat_map(|line| line.text.iter().copied())
            .collect();
        if self.current.write(&text) {
            Appended::Written {
                at: Placed::NotInRing,
                took: u64::try_from(text.len()).unwrap_or(u64::MAX),
            }
        } else {
            Appended::Failed("the log's last lines did not fit the room kept for them".to_owned())
        }
    }

    fn abandon(&mut self) {
        self.ending = Ending::Delete;
    }

    /// A segment's bytes: a recording keeps every segment, so its window
    /// is the whole run, and a checkpoint every half segment keeps a
    /// recording's checkpoints as far apart as a trace's, whose ring is a
    /// segment's size (Claude, 2026-12-21).
    fn window(&self) -> Window {
        u64::try_from(SEGMENT_BYTES)
            .ok()
            .and_then(std::num::NonZeroU64::new)
            .map_or(Window::Whole, Window::Bytes)
    }
}

impl Drop for Segments {
    fn drop(&mut self) {
        #[expect(unsafe_code, reason = "the current segment is taken once, at the drop")]
        // SAFETY: `current` is taken here only, and `self` is not used after.
        let current = unsafe { ManuallyDrop::take(&mut self.current) };
        self.retire(match self.ending {
            Ending::Keep => Retired::Mapped(current),
            Ending::Delete => Retired::Abandoned(current),
        });
        if let Next::Asked(receiver) = std::mem::replace(&mut self.next, Next::Idle) {
            self.retire(Retired::Asked(receiver));
        }
    }
}

/// The segment thread's loop: serves each item in the order sent, until
/// every sender is gone.
fn serve(work: &Receiver<SegmentWork>) {
    while let Ok(item) = work.recv() {
        match item {
            SegmentWork::Make { path, answer } => {
                let made = segment::make(&path).map_err(|error| {
                    let why = format!("segment {} could not be made: {error}", path.display());
                    log::warning!(Category::Recording, why, "the recording stops");
                    why
                });
                // The receiver is the sink's or comes back in a `Retire`
                // served after this, so the send finds it; were it gone, the
                // segment would come back and be unmapped here.
                let _ = answer.send(made);
            }
            SegmentWork::Retire(Retired::Mapped(mapped)) => drop(mapped),
            SegmentWork::Retire(Retired::Abandoned(mapped)) => {
                if let Err(error) = mapped.delete() {
                    log::warning!(
                        Category::Recording,
                        %error, "an abandoned log's segment could not be deleted"
                    );
                }
            }
            SegmentWork::Retire(Retired::Asked(receiver)) => drop(receiver.try_recv()),
        }
    }
}

#[cfg(test)]
#[path = "segments_tests.rs"]
mod tests;
