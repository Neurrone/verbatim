//! A recording started and stopped while Core runs, as the live shell does its
//! part of it: the pipe Core asks its guardian on, Core's own copying and the
//! rests a stop saves. What each comes to is
//! `verbatim_core_shell_logic::recording`'s.

use std::convert::Infallible;
use std::io;
use std::path::Path;
use std::sync::Arc;

use verbatim_control::plane::{Answer, Responder};
use verbatim_control::protocol::ReplyPayload;
use verbatim_core_shell_logic::recording::{Answered, Recording};
use verbatim_live::core_shell::door::dump::{Copier, View};
use verbatim_live::core_shell::door::launch::Kept;
use verbatim_live::core_shell::door::link::{
    Completion, PipeWriter, PortReader, Reading, RootPort, Unsent, decode, framed,
};
use verbatim_live::core_shell::door::recording::CoreEnd;
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::recording::{FromGuardian, Started, Stopped, ToGuardian};
use verbatim_recording::load::DATABASE;
use verbatim_recording::recorder::Hands;
use verbatim_windows_calls::json::Body;
use verbatim_windows_calls::utf16::Utf16;

use super::to_core::{Item, OutsideInbox, ToCore};
use super::{CoreShell, Devices};
use crate::windows::Windows;

/// Whether Core records, with its own copier: none where Core is not traced, or
/// its copying has ended.
pub(super) type Records = Recording<Option<Copier<View>>, Responder>;

/// Core's end of the pipe it asks its guardian for a recording on, and the
/// request under way. Nothing is read of it before the first request, so a Core
/// that never records is never woken by it.
pub(super) struct Guardian {
    /// None for a shell tested alone, and once the guardian closed it.
    pipe: Option<(PipeWriter, PortReader)>,
    asked: Option<Asked>,
}

/// A request whose answer is awaited. Its drop posts its one answer, that the
/// guardian gave none, unless [`Self::answered`] gave another.
#[derive(Debug)]
struct Asked {
    inbox: OutsideInbox,
    answer: FromGuardian,
}

impl Asked {
    fn new(request: &ToGuardian, inbox: OutsideInbox, unanswered: &str) -> Self {
        let why = unanswered.to_owned();
        let answer = match request {
            ToGuardian::StartRecording { .. } => Started::Refused(why).into(),
            ToGuardian::StopRecording => Stopped::Unsealed(why).into(),
        };
        Self { inbox, answer }
    }

    /// The guardian gave `answer`.
    ///
    /// # Errors
    ///
    /// It answers another request.
    fn answered(mut self, answer: FromGuardian) -> io::Result<()> {
        if std::mem::discriminant(&self.answer) != std::mem::discriminant(&answer) {
            return Err(io::Error::other("an answer to another request"));
        }
        self.answer = answer;
        Ok(())
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        // Refused only as the process ends.
        let _ = self.inbox.send(Item::Guardian(self.answer.clone()));
    }
}

impl Guardian {
    /// The pipe `end`, joined to `port`.
    pub(super) fn on(end: Option<CoreEnd>, port: &mut RootPort<ToCore>) -> io::Result<Self> {
        let pipe = end
            .map(|CoreEnd { requests, answers }| {
                let writer = PipeWriter::new(port.associate(requests)?);
                io::Result::Ok((writer, PortReader::new(port.associate(answers)?)))
            })
            .transpose()?;
        Ok(Self { pipe, asked: None })
    }

    /// Asks `request`.
    fn ask(&mut self, request: &ToGuardian, port: &RootPort<ToCore>, inbox: OutsideInbox) {
        let asked = Asked::new(request, inbox, "Verbatim's guardian did not answer");
        let Some((writer, reader)) = &mut self.pipe else {
            return;
        };
        let sent = Body::of(request)
            .map_err(io::Error::other)
            .and_then(|body| framed(&body))
            .and_then(|frame| match writer.send(frame) {
                Ok(()) => port.port().post(reader.key()),
                Err(Unsent::Failed(error)) => Err(error),
                Err(Unsent::Ended) => Err(io::Error::other("an earlier write failed")),
            });
        match sent {
            Ok(()) => self.asked = Some(asked),
            Err(error) => log::warning!(
                Category::Recording,
                %error, "Core could not ask its guardian for a recording"
            ),
        }
    }

    /// Takes `completion`, where it is the pipe's: whether it was.
    pub(super) fn complete(&mut self, completion: &Completion, port: &RootPort<ToCore>) -> bool {
        let Some((writer, reader)) = &mut self.pipe else {
            return false;
        };
        let asked = &mut self.asked;
        if writer.owns(completion) {
            if let Err(error) = writer.complete(completion) {
                log::warning!(Category::Recording, %error, "a write to the guardian failed");
                *asked = None;
            }
        } else if reader.key() == completion.key {
            let read = reader.take(completion, port.port(), |parts| {
                let asked = asked
                    .take()
                    .ok_or_else(|| io::Error::other("an answer to no request"))?;
                let answer = decode(parts).map_err(|error| io::Error::other(error.0))?;
                asked.answered(answer)
            });
            if let Reading::Ended(ended) = read {
                log::warning!(Category::Recording, ?ended, "the guardian's pipe ended");
                *asked = None;
                self.pipe = None;
            }
        } else {
            return false;
        }
        true
    }
}

/// Held by each rest a stop saves: the last one's drop says that every one is
/// written or has failed.
struct Saving(OutsideInbox);

impl Drop for Saving {
    fn drop(&mut self) {
        // Refused only as the process ends.
        let _ = self.0.send(Item::RestsSaved);
    }
}

/// Answers a client's request about a recording.
pub(super) fn answer(reply: Responder, answered: Answered) {
    reply.answer(match answered {
        Answered::Started(folder, video) => Answer::Reply(ReplyPayload::RecordingStarted {
            folder: folder.lossy(),
            video,
        }),
        Answered::Stopped(folder, short) => {
            let path = path(&folder).join(DATABASE);
            Answer::Reply(ReplyPayload::RecordingStopped {
                path: path.display().to_string(),
                short,
            })
        }
        Answered::Refused(why) => Answer::Error(why),
    });
}

/// The path of a recording's folder.
fn path(folder: &Utf16) -> std::path::PathBuf {
    folder.path().unwrap_or_default()
}

impl<W: Windows<Miss = Infallible>, D: Devices> CoreShell<W, D> {
    pub(super) fn ask(&mut self, request: &ToGuardian) {
        let inbox = self.inbox.outside();
        let starts = matches!(request, ToGuardian::StartRecording { .. });
        if starts && self.dumps.own().is_none() {
            drop(Asked::new(
                request,
                inbox,
                "Core's own trace could not start",
            ));
            return;
        }
        self.guardian.ask(request, self.port.port(), inbox);
    }

    pub(super) fn begin(&self, folder: &Utf16, by: &impl Hands) -> Option<Copier<View>> {
        let post = || {
            // Refused only as the process ends.
            drop(self.inbox.send(Item::RecordingBegun, by));
        };
        (self.dumps.own()?).start_in_mid_run(self.recorder, &path(folder), post)
    }

    /// Core's own first, then each reader's, those closing among them.
    pub(super) fn save(&mut self, folder: &Utf16) {
        let saving = Arc::new(Saving(self.inbox.outside()));
        let folder: Arc<Path> = path(folder).into();
        let readers = self.table.each(None, |child: &Kept| child.ring.clone());
        let logs: Vec<_> = self
            .dumps
            .own()
            .cloned()
            .into_iter()
            .chain(readers)
            .collect();
        for traced in logs {
            let (saving, folder) = (Arc::clone(&saving), Arc::clone(&folder));
            self.dumps.save(traced, move |traced| {
                let saved = traced.save_stopped(&folder);
                drop(saving);
                saved
            });
        }
    }

    /// Looks whether Core's own recording has ended before Core, as when its
    /// file's disk is full or stands still, and says so once: a few loads.
    pub(super) fn look(&mut self) {
        if let Recording::On { copying, .. } = &mut self.recording
            && let Some(why) = copying.as_ref().and_then(Copier::ended)
        {
            log::warning!(Category::Recording, %why, "Core's recording ended before Core");
            *copying = None;
        }
    }
}
