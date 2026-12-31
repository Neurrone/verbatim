//! A recording started and stopped while Core runs, as the live shell does its
//! part of it: the pipe Core asks its guardian on, Core's own copying and the
//! rests a stop saves. What each comes to is
//! `verbatim_core_shell_logic::recording`'s.

use std::convert::Infallible;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use verbatim_audio::PassRecorder;
use verbatim_control::plane::{Answer, Responder};
use verbatim_control::protocol::ReplyPayload;
use verbatim_core_shell_logic::recording::{Answered, Recording, RecordingAct, ToRecording};
use verbatim_live::core_shell::door::dump::{Copier, View};
use verbatim_live::core_shell::door::launch::Kept;
use verbatim_live::core_shell::door::link::{
    Completion, PipeWriter, PortReader, Reading, RootPort, Unsent, Wakes as _, decode, framed,
};
use verbatim_live::core_shell::door::recording::CoreEnd;
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::recording::{FromGuardian, ShortLog, Started, Stopped, ToGuardian};
use verbatim_recording::load::DATABASE;
use verbatim_recording::recorder::{Hands, Recorder};
use verbatim_windows_calls::json::Body;
use verbatim_windows_calls::utf16::Utf16;

use super::to_core::{Item, OutsideInbox, ToCore};
use super::{CoreShell, Devices};
use crate::speech::sound_file;
use crate::windows::Windows;

/// Whether Core records, with its own copying: none where Core is not traced, or
/// its copying has ended.
pub(super) type Records = Recording<Option<OwnCopying>, Responder>;

/// Core's copying of its own log. It holds a view of Core's whole ring, which the
/// dump thread lets go of ([`CoreShell::save`]), never Core's.
#[derive(Debug)]
pub struct OwnCopying(Own);

/// How long the dump thread waits at a stop for the last audio passes, and for
/// Core's copier to look: what a stuck disk adds to the stop's answer.
const COPIED_WITHIN: Duration = Duration::from_secs(1);

/// Has the audio passes so far written to Core's log, waiting no longer than
/// `within`.
pub(super) fn write_passes(passes: &PassRecorder, within: Duration) {
    if !passes.written(within) {
        log::warning!(
            Category::Recording,
            bound = ?within, "the last audio passes were not written to Core's log by their bound"
        );
    }
}

/// How far [`OwnCopying`] is.
#[derive(Debug)]
enum Own {
    /// It goes on.
    Copies {
        copier: Copier<View>,
        /// [`Recorder::broken`] as it began.
        broken: u64,
    },
    /// It ended before Core, which has asked itself for the recording's stop.
    Ended { copier: Copier<View> },
}

impl OwnCopying {
    /// Begun with Core's log, by `copier`.
    pub(super) const fn from_start(copier: Copier<View>) -> Self {
        Self(Own::Copies { copier, broken: 0 })
    }

    /// Waits, on the thread that saves, until the copier has looked, so that
    /// Core's file is there for its rest to follow, however soon a stop comes
    /// after its start. A copying that has ended makes none.
    fn finish(&self) {
        let (Own::Copies { copier, .. } | Own::Ended { copier }) = &self.0;
        if copier.ended().is_none() && !copier.finish(COPIED_WITHIN) {
            log::warning!(
                Category::Recording,
                "Core's copier gave no last look for the stop"
            );
        }
    }

    /// Why Core's recording has ended before Core, where it has and this was not
    /// said: a few loads.
    fn ended(&self, recorder: &Recorder) -> Option<String> {
        let Self(Own::Copies { copier, broken }) = self else {
            return None;
        };
        if recorder.broken() != *broken {
            return Some("lines of Core's log were lost, or its recorder failed".to_owned());
        }
        copier.ended().map(|why| why.to_string())
    }
}

/// Core's end of the pipe it asks its guardian for a recording on, and the
/// request under way. Nothing is read of it before the first request, so a Core
/// that never records is never woken by it.
pub(super) struct Guardian(
    /// None for a shell tested alone, and once the guardian closed it.
    Option<Pipe>,
);

/// Core's end of that pipe.
struct Pipe {
    writer: PipeWriter,
    reader: PortReader,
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
    fn new(request: &ToGuardian, inbox: OutsideInbox, why: String) -> Self {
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
        self.inbox
            .send(Item::Recording(ToRecording::Guardian(self.answer.clone())));
    }
}

impl Guardian {
    /// The pipe `end`, joined to `port`.
    pub(super) fn on(end: Option<CoreEnd>, port: &mut RootPort<ToCore>) -> io::Result<Self> {
        let pipe = end
            .map(|CoreEnd { requests, answers }| {
                io::Result::Ok(Pipe {
                    writer: PipeWriter::new(port.associate(requests)?),
                    reader: PortReader::new(port.associate(answers)?),
                    asked: None,
                })
            })
            .transpose()?;
        Ok(Self(pipe))
    }

    /// Asks `request`, whose answer `asked` is.
    fn ask(&mut self, request: &ToGuardian, port: &RootPort<ToCore>, answer: Asked) {
        let Some(Pipe {
            writer,
            reader,
            asked,
        }) = &mut self.0
        else {
            return;
        };
        let sent = Body::of(request)
            .map_err(io::Error::other)
            .and_then(|body| framed(&body))
            .and_then(|frame| match writer.send(frame) {
                Ok(()) => port.queue().wake(reader.file()),
                Err(Unsent::Failed(error)) => Err(error),
                Err(Unsent::Ended) => Err(io::Error::other("an earlier write failed")),
            });
        match sent {
            Ok(()) => *asked = Some(answer),
            Err(error) => log::warning!(
                Category::Recording,
                %error, "Core could not ask its guardian for a recording"
            ),
        }
    }

    /// Takes `completion`, where it is the pipe's: whether it was.
    pub(super) fn complete(&mut self, completion: &Completion, port: &RootPort<ToCore>) -> bool {
        let Some(Pipe {
            writer,
            reader,
            asked,
        }) = &mut self.0
        else {
            return false;
        };
        if writer.owns(completion) {
            if let Err(error) = writer.complete(completion) {
                log::warning!(Category::Recording, %error, "a write to the guardian failed");
                *asked = None;
            }
        } else if reader.key() == completion.key {
            let read = reader.take(completion, port.queue(), |parts| {
                let asked = asked
                    .take()
                    .ok_or_else(|| io::Error::other("an answer to no request"))?;
                let answer = decode(parts).map_err(|error| io::Error::other(error.0))?;
                asked.answered(answer)
            });
            if let Reading::Ended(ended) = read {
                log::warning!(Category::Recording, ?ended, "the guardian's pipe ended");
                self.0 = None;
            }
        } else {
            return false;
        }
        true
    }
}

/// Held by each rest a stop saves, and by the close of Core's sound file: the last
/// one's drop says that every one is written or has failed.
struct Saving {
    inbox: OutsideInbox,
    /// Core's sound file, whether or not one is written.
    file: PathBuf,
    /// What its close told; none where there is no writer, or it ended without
    /// closing it.
    sound: OnceLock<Result<(), String>>,
}

impl Drop for Saving {
    fn drop(&mut self) {
        let told = self.sound.take();
        let told = told
            .unwrap_or_else(|| Err("the thread that writes it did not start, or ended".to_owned()));
        let name = self.file.file_name().unwrap_or_default();
        let log = name.to_string_lossy().into_owned();
        let lacks = told.err().map(|why| ShortLog { log, why });
        self.inbox
            .send(Item::Recording(ToRecording::RestsSaved(lacks)));
    }
}

/// Answers a client's request about a recording, or logs what became of one that no
/// client stopped.
fn answer(reply: Option<Responder>, answered: Answered) {
    let Some(reply) = reply else {
        return match answered {
            Answered::Refused(why) => log::warning!(
                Category::Recording,
                %why, "a recording that no client stopped was not sealed"
            ),
            ended @ (Answered::Started(..) | Answered::Stopped(..)) => log::info!(
                Category::Recording,
                ?ended,
                "a recording that no client stopped is sealed"
            ),
        };
    };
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
fn path(folder: &Utf16) -> PathBuf {
    folder.path().unwrap_or_default()
}

impl<W: Windows<Miss = Infallible>, D: Devices> CoreShell<W, D> {
    /// Does `act`, which the recording asks for.
    pub(super) fn carry_out(&mut self, act: RecordingAct<Option<OwnCopying>, Responder>) {
        match act {
            RecordingAct::AskGuardian(request) => self.ask(&request),
            RecordingAct::RecordSound(folder) => {
                self.devices.record_sound(self.sound_in(&folder));
            }
            RecordingAct::SaveRests { folder, copying } => self.save(&folder, copying),
            RecordingAct::Told {
                reply,
                answer: told,
            } => answer(reply, told),
        }
    }

    fn ask(&mut self, request: &ToGuardian) {
        let inbox = self.inbox.outside();
        let starts = matches!(request, ToGuardian::StartRecording { .. });
        if starts && self.dumps.own().is_none() {
            let why = "Core's own trace could not start".to_owned();
            drop(Asked::new(request, inbox, why));
            return;
        }
        let unanswered = match &self.facts.recording {
            // Its guardian still records then, and would refuse another start.
            Recording::Stopping { folder, .. } => format!(
                "Verbatim's guardian did not answer; quit or restart Verbatim to have the \
                 recording in {} sealed",
                folder.lossy()
            ),
            Recording::Off
            | Recording::Starting { .. }
            | Recording::On { .. }
            | Recording::Quitting(_) => "Verbatim's guardian did not answer".to_owned(),
        };
        let answer = Asked::new(request, inbox, unanswered);
        self.guardian.ask(request, self.port.port(), answer);
    }

    pub(super) fn begin(&self, folder: &Utf16, by: &impl Hands) -> Option<OwnCopying> {
        let mut broken = 0;
        let post = || {
            let begun = Item::Recording(ToRecording::RecordingBegun);
            self.inbox.send(begun, by);
            // A line lost before is counted by a `gap` ahead of the item's, which
            // the file then lacks.
            broken = self.recorder.broken();
        };
        let copier = (self.dumps.own()?).start_in_mid_run(self.recorder, &path(folder), post)?;
        Some(OwnCopying(Own::Copies { copier, broken }))
    }

    /// Core's sound file in `folder`.
    fn sound_in(&self, folder: &Utf16) -> PathBuf {
        sound_file(&path(folder), self.launcher.generation())
    }

    /// The sound file is closed, and Core's own rest saved first, once the keys and
    /// the audio passes so far are in its log and its copier has looked, whose `copying`
    /// ends there, then each reader's, those closing among them.
    pub(super) fn save(&mut self, folder: &Utf16, copying: Option<OwnCopying>) {
        self.devices.drain_keys();
        let mut passes = self.devices.passes();
        let saving = Arc::new(Saving {
            inbox: self.inbox.outside(),
            file: self.sound_in(folder),
            sound: OnceLock::new(),
        });
        let sound = Arc::clone(&saving);
        self.devices.close_sound(Box::new(move |told| {
            // Told once.
            let _ = sound.sound.set(told);
        }));
        let folder: Arc<Path> = path(folder).into();
        let readers = self.table.each(None, |child: &Kept| child.ring.clone());
        let logs: Vec<_> = self
            .dumps
            .own()
            .cloned()
            .into_iter()
            .chain(readers)
            .collect();
        // Core's, where it has one, is with its own log's, the first.
        let mut copying = copying;
        for traced in logs {
            let (saving, folder) = (Arc::clone(&saving), Arc::clone(&folder));
            let (copying, passes) = (copying.take(), passes.take());
            self.dumps.save(traced, move |traced| {
                if let Some(passes) = &passes {
                    write_passes(passes, COPIED_WITHIN);
                }
                if let Some(own) = &copying {
                    own.finish();
                }
                let saved = traced.save_stopped(&folder);
                drop((copying, saving));
                saved
            });
        }
    }

    /// Looks whether Core's own recording has ended before Core, as when its
    /// file's disk is full or stands still, or a line was lost, and asks once
    /// for the whole recording's stop: a few loads, and nothing here waits.
    pub(super) fn look(&mut self) {
        if let Recording::On { copying, .. } = &mut self.facts.recording
            && let Some(why) = copying.as_ref().and_then(|own| own.ended(self.recorder))
        {
            *copying = copying.take().map(|OwnCopying(own)| match own {
                Own::Copies { copier, .. } | Own::Ended { copier } => {
                    OwnCopying(Own::Ended { copier })
                }
            });
            log::warning!(Category::Recording, %why, "Core's recording ended before Core");
            let ended = Item::Recording(ToRecording::CopyingEnded);
            self.inbox.outside().send(ended);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Asked, Started, Stopped, ToGuardian};
    use crate::shell::{ShellStart, tests::detached};

    /// The guardian answers what it was asked: an answer to the other request is
    /// refused, which ends its pipe.
    #[test]
    fn an_answer_to_the_other_request_is_refused() {
        let shell = detached(ShellStart::of_test());
        let stop = Asked::new(
            &ToGuardian::StopRecording,
            shell.inbox.outside(),
            "why".to_owned(),
        );
        let started = Started::Refused("no".to_owned());
        assert!(stop.answered(started.into()).is_err());
        let stop = Asked::new(
            &ToGuardian::StopRecording,
            shell.inbox.outside(),
            "why".to_owned(),
        );
        let stopped = Stopped::Unsealed("no".to_owned());
        assert!(stop.answered(stopped.into()).is_ok());
    }
}
