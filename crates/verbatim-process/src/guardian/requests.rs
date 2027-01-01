//! The private pipe between the guardian and one Core, which Core asks to start
//! and to stop a recording on ([`verbatim_protocol::peer::recording`]). It is
//! two pipes with no name, one each way, in the frames of
//! [`verbatim_pipes::transport`], made anew for each Core and handed over with the rest of
//! its link ([`super::page`]), so that only that Core holds the far end.
//!
//! The guardian never waits on it: it reads what is there as its one wait
//! says, and an answer is one write that the pipe's buffer takes. Each request
//! holds its answer ([`Asked`]), which is sent once, by its drop where nothing
//! else gives it.

use std::io;
use std::os::windows::io::OwnedHandle;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use verbatim_log::{self as log, Category};
use verbatim_pipes::overlapped::{End, Flow, pipe};
use verbatim_pipes::transport::{EVENT_PIPE_BUFFER, EventReader, EventWriter, Taken, put_frame};
use verbatim_protocol::peer::recording::{
    FromGuardian, RecordingLevel, Started, Stopped, ToGuardian,
};
use verbatim_win32::event::wait_any;
use verbatim_win32::threads::MayBlock;

use super::window::Waitable;

/// How much a read asks for: a request and its folder's path.
const READ_SIZE: usize = 4096;

/// Core's end, held for its process's life: where it writes its requests and
/// where it reads the answers, both opened for overlapped I/O.
#[derive(Debug)]
pub struct CoreEnd {
    /// Written with [`ToGuardian`]'s frames.
    pub requests: OwnedHandle,
    /// Read for [`FromGuardian`]'s.
    pub answers: OwnedHandle,
}

/// The guardian's end, both its pipes until it is closed: as Core closes its own
/// end, or writes what is no request, or once Core has ended, by its drop.
pub struct CoreRequests(Option<Open>);

/// The guardian's two pipes.
struct Open {
    reader: EventReader,
    /// Held here alone, so that no request outlives the pipe's close: each
    /// reaches it only while it is open.
    answers: Arc<Mutex<EventWriter>>,
}

/// A request of Core's.
#[derive(Debug)]
pub enum Request {
    /// To start a recording.
    Start {
        /// Its level.
        level: RecordingLevel,
        /// Its folder, as Core gave it.
        folder: String,
        /// Its answer.
        asked: Asked<Started>,
    },
    /// To stop it.
    Stop(Asked<Stopped>),
}

/// A request's answer, which its drop sends: the one given last, at first that
/// the guardian let the request go. Once the pipe has closed, that close is
/// Core's answer.
pub struct Asked<A: Clone + Into<FromGuardian>> {
    to: Weak<Mutex<EventWriter>>,
    answer: A,
}

impl<A: Clone + Into<FromGuardian>> Asked<A> {
    /// Sends `answer`.
    pub fn answer(mut self, answer: A) {
        self.answer = answer;
    }

    /// Sends `answer` and waits until the pipe has taken it, on a thread that may
    /// end next: Windows cancels what a thread leaves in flight, which lost an
    /// answer larger than the pipe's buffer.
    pub fn answer_and_wait(self, answer: A, _: &MayBlock) {
        let to = Weak::clone(&self.to);
        self.answer(answer);
        let Some(writer) = to.upgrade() else { return };
        loop {
            let event = {
                // Not held during the wait, since the guardian answers too.
                let mut writer = writer.lock().unwrap_or_else(PoisonError::into_inner);
                if writer.poll().is_some() {
                    return;
                }
                Arc::clone(writer.event())
            };
            if let Err(error) = wait_any(&[&event], None) {
                log::defect!(Category::Recording, %error, "an answer to Core cannot be waited for");
                return;
            }
        }
    }
}

impl<A: Clone + Into<FromGuardian>> Drop for Asked<A> {
    fn drop(&mut self) {
        let answer: FromGuardian = self.answer.clone().into();
        let Some(writer) = self.to.upgrade() else {
            log::info!(
                Category::Recording,
                ?answer,
                "Core's request ended with its pipe closed"
            );
            return;
        };
        let mut writer = writer.lock().unwrap_or_else(PoisonError::into_inner);
        let _ended = writer.poll();
        let written = writer.start(|buffer| {
            put_frame(buffer, |body| {
                serde_json::to_writer(body, &answer).map_err(io::Error::from)
            })
        });
        match written {
            Ok(_) => log::info!(Category::Recording, ?answer, "Core's request is answered"),
            // Core reads none of its answers.
            Err(error) => log::warning!(
                Category::Recording,
                ?answer, %error, "an answer to Core was not sent"
            ),
        }
    }
}

impl<A: Clone + Into<FromGuardian>> std::fmt::Debug for Asked<A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Asked").finish_non_exhaustive()
    }
}

impl CoreRequests {
    /// A new pipe: the guardian's end, reading, and Core's.
    ///
    /// # Errors
    ///
    /// The error of a pipe or an event that cannot be made.
    pub fn new() -> io::Result<(Self, CoreEnd)> {
        let (reads, requests) = pipe(Flow::Inbound, 0, End::Overlapped)?;
        let (writes, answers) = pipe(Flow::Outbound, EVENT_PIPE_BUFFER, End::Overlapped)?;
        let mut this = Self(Some(Open {
            reader: EventReader::new(reads, READ_SIZE)?,
            answers: Arc::new(Mutex::new(EventWriter::new(writes)?)),
        }));
        // Nothing is there yet: it starts the read whose end wakes the guardian.
        drop(this.take());
        Ok((this, CoreEnd { requests, answers }))
    }

    /// What the guardian waits on for Core's next request; none once the pipe is
    /// closed, when no more can come.
    #[must_use]
    pub fn waitable(&self) -> Option<Waitable<'_>> {
        let open = self.0.as_ref()?;
        Some(Waitable::of(&**open.reader.event()))
    }

    /// Every request there is, in order, waiting for none. It closes the pipe
    /// where Core closed its end, or at bytes that are no request.
    pub fn take(&mut self) -> Vec<Request> {
        let mut requests = Vec::new();
        while let Some(Open { reader, answers }) = &mut self.0 {
            let taken = reader.take(|parts| {
                let asked: ToGuardian = serde_json::from_slice(parts.without_raw()?)?;
                requests.push(request(asked, Arc::downgrade(answers)));
                Ok(())
            });
            match taken {
                Taken::Frames => {}
                Taken::Waiting => break,
                Taken::Ended(ended) => {
                    if let Err(error) = ended {
                        log::defect!(
                            Category::Recording,
                            %error, "Core's requests cannot be read; its pipe is closed"
                        );
                    }
                    self.0 = None;
                }
            }
        }
        requests
    }
}

/// `asked`, with its answer, sent `to` Core.
fn request(asked: ToGuardian, to: Weak<Mutex<EventWriter>>) -> Request {
    let let_go = "the guardian let the request go".to_owned();
    match asked {
        ToGuardian::StartRecording { level, folder } => Request::Start {
            level,
            folder,
            asked: Asked {
                to,
                answer: Started::Refused(let_go),
            },
        },
        ToGuardian::StopRecording => Request::Stop(Asked {
            to,
            answer: Stopped::Unsealed(let_go),
        }),
    }
}

impl std::fmt::Debug for CoreRequests {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CoreRequests")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Read as _, Write as _};
    use std::time::{Duration, Instant};

    use super::*;
    use verbatim_pipes::transport::{BlockingReader, BlockingWriter, read_frame};

    /// Core's end of a new pipe, as Core uses it, and the guardian's.
    fn joined() -> (CoreRequests, BlockingWriter, BufReader<BlockingReader>) {
        let (guardian, core) = CoreRequests::new().unwrap();
        let requests = BlockingWriter::new(core.requests).unwrap();
        (
            guardian,
            requests,
            BufReader::new(BlockingReader::new(core.answers).unwrap()),
        )
    }

    /// `request`'s frame.
    fn frame(request: &impl serde::Serialize) -> Vec<u8> {
        let mut frame = Vec::new();
        put_frame(&mut frame, |body| {
            serde_json::to_writer(body, request).map_err(io::Error::from)
        })
        .unwrap();
        frame
    }

    /// The next answer Core reads.
    fn answer(answers: &mut BufReader<BlockingReader>) -> FromGuardian {
        assert!(!none_waits(answers), "no answer was written");
        let frame = read_frame(answers).unwrap().expect("an answer");
        serde_json::from_slice(frame.parts().body).unwrap()
    }

    /// Whether no other answer was written.
    fn none_waits(answers: &BufReader<BlockingReader>) -> bool {
        answers.buffer().is_empty() && answers.get_ref().available().unwrap() == 0
    }

    /// Each request is answered once, by its drop where nobody answers it.
    #[test]
    fn a_request_is_answered_once_whoever_drops_it() {
        let (mut guardian, mut requests, mut answers) = joined();
        requests
            .write_all(&frame(&ToGuardian::StopRecording))
            .unwrap();
        requests
            .write_all(&frame(&ToGuardian::StopRecording))
            .unwrap();
        let mut asked = Vec::new();
        while asked.len() < 2 {
            asked.extend(guardian.take());
        }
        let mut asked = asked.into_iter();
        let (Some(Request::Stop(first)), Some(Request::Stop(second))) =
            (asked.next(), asked.next())
        else {
            panic!("two stops");
        };
        first.answer(Stopped::Sealed(Vec::new()));
        assert_eq!(answer(&mut answers), Stopped::Sealed(Vec::new()).into());
        assert!(none_waits(&answers));
        drop(second);
        let let_go = answer(&mut answers);
        assert!(matches!(
            let_go,
            FromGuardian::RecordingStopped(Stopped::Unsealed(_))
        ));
        assert!(none_waits(&answers));
    }

    /// An answer larger than the pipe's buffer arrives whole though the thread that
    /// gives it ends.
    #[test]
    fn a_large_answer_outlives_the_thread_that_gives_it() {
        let (mut guardian, mut requests, mut answers) = joined();
        requests
            .write_all(&frame(&ToGuardian::StopRecording))
            .unwrap();
        let mut asked = Vec::new();
        while asked.is_empty() {
            asked = guardian.take();
        }
        let Some(Request::Stop(asked)) = asked.pop() else {
            panic!("a stop");
        };
        let long = Stopped::Unsealed("why".repeat(100_000));
        let sent = Stopped::clone(&long);
        let _sealing = MayBlock::spawn("test-sealing", move |thread| {
            asked.answer_and_wait(sent, thread);
        })
        .unwrap();
        let (give, given) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // It has written what the buffer takes.
            while none_waits(&answers) {
                std::thread::yield_now();
            }
            give.send(answer(&mut answers))
        });
        let read = given.recv_timeout(Duration::from_secs(10));
        assert_eq!(read.expect("the answer whole"), long.into());
        drop(guardian);
    }

    /// Bytes that are no request close both pipes, though a request waits for its
    /// answer, and their close is that answer.
    #[test]
    fn bytes_that_are_no_request_close_both_pipes() {
        let (mut guardian, mut requests, mut answers) = joined();
        requests
            .write_all(&frame(&ToGuardian::StopRecording))
            .unwrap();
        requests.write_all(&frame(&"no request")).unwrap();
        let mut asked = Vec::new();
        let until = Instant::now() + Duration::from_secs(10);
        while guardian.waitable().is_some() {
            assert!(Instant::now() < until, "the pipe stays open");
            asked.extend(guardian.take());
        }
        assert_eq!(asked.len(), 1);
        assert_eq!(answers.read(&mut [0]).unwrap(), 0, "the answers' end");
        drop(asked);
        requests.write_all(&[0]).expect_err("nobody reads it");
    }
}
