//! What Core has done outside its thread, what it only tells, and what another
//! thread posts it back: each declared here, whole, and carried so by Core's
//! shell, the replay and the tests, which name none that they only pass on.
//!
//! A new act is a [`ShellAct`], with the ticket it carries and the trace it is made
//! for, if any, done by the live shell alone (`Outside::act`); its answer is a
//! [`Posted`], taken in [`Shared::posted`]. Which thread takes either is the shell's to
//! say, and Core names none. An act that names its [`RequestNumber`] needs no ticket. One
//! whose doing the shell's shared body must know of, as a close of a pipe that may
//! not be open, or a call answered in the same turn, is an [`Effect`] of its own. One that
//! the shell alone does, as it takes an item, is none of these: its logic declares it,
//! where the reducer cannot name it.
//!
//! [`Effect`]: super::Effect

use std::fmt::Debug;

use serde::{Deserialize, Serialize};
use verbatim_input::RaisedGesture;
#[cfg(test)]
use verbatim_model::act::Act;
use verbatim_model::{Earcon, OutputChoice, TraceId};
use verbatim_protocol::peer::end::{ChildEnd, EndWhy};
use verbatim_protocol::peer::{NonEmpty, PeerGeneration, ProcessRun, RequestNumber};
use verbatim_settings::dialog::{FromDialog, SaveOutcome, WaitingKeep};
use verbatim_settings::gui::ToGui;
use verbatim_settings::{AwakeSeconds, Settings};

use super::decisions::Decision;
use super::started::Started;
use super::{Effect, Readiness, Shared};
use crate::machinery::jobs::failure::WorkFailed;
use crate::machinery::jobs::work::{HeldDone, HeldWork, WorkAnswered, WorkDone};
use crate::machinery::processes::links::{ChildKind, LaunchTicket};
use crate::machinery::settings_apps_and_rules::rules::reload::ModulesTicket;
use crate::machinery::settings_apps_and_rules::settings::dialog;

/// What Core has done outside its own thread, that no other line of its log holds:
/// written, as this serializes, in a `send` line of the turn that does it, just
/// before it is done, so that the replay holds the one its own Core makes against
/// it. No thread takes one, so no `take` names its line.
#[derive(Debug, Serialize)]
pub enum ShellAct {
    /// Start a child of this kind, answering with the ticket.
    Launch {
        /// Its launch, which its line names by its generation.
        #[serde(rename = "generation")]
        ticket: LaunchTicket,
        /// What it is.
        kind: ChildKind,
    },
    /// Read the folder of the built-in modules again, off Core's thread, and
    /// answer with the ticket, once, by an
    /// [`Input::ModulesRead`](super::Input::ModulesRead).
    ReadModules(#[serde(skip)] ModulesTicket),
    /// End the process of a child, held or not. One that Core's shell ends because
    /// its exit cannot be waited for is no act of these: its `Unwaited` item says so.
    EndChild {
        /// The child's generation.
        generation: PeerGeneration,
        /// Why it is ended.
        why: EndWhy,
    },
    /// Watch this run for its exit, told as
    /// [`Input::ProgramExited`](super::Input::ProgramExited), at once for one already
    /// gone; a run watched already is not watched twice, and one that cannot be opened
    /// is not watched.
    Watch(ProcessRun),
    /// Do this held work of a job's, which another program can hold, off Core's thread,
    /// and answer its number, once, by a [`Posted::Worked`].
    Work(HeldWork),
    /// Tell the GUI's thread this, which nothing answers. What the user then does in its
    /// windows is a [`Posted::Dialog`], or an item of the shell's own.
    Gui(ToGui),
    /// Save the settings file.
    #[serde(untagged)]
    Save(Save),
    /// Have the audio thread do this, whose line is its own.
    #[serde(untagged)]
    Audio(ToAudio),
}

/// A save of the settings file, all of it, as it is to be, whose line is the
/// settings alone where nothing waits. `S` is what a reader of the line reads them as.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Save<S = Box<Settings>> {
    /// One that a change of the settings dialog's, or a command, waits for: answered
    /// once this, or a newer save in its place, is written or has failed
    /// ([`Posted::Saved`]).
    ForKeep {
        /// What waits.
        keep: WaitingKeep,
        /// What is saved.
        settings: S,
    },
    /// Any other.
    Alone(S),
}

impl<S> Save<S> {
    /// A save of `settings`, for which `keep` waits, if anything does.
    pub fn new(settings: S, keep: Option<WaitingKeep>) -> Self {
        match keep {
            Some(keep) => Self::ForKeep { keep, settings },
            None => Self::Alone(settings),
        }
    }

    /// What is saved, and what waits for it.
    pub fn into_parts(self) -> (S, Option<WaitingKeep>) {
        match self {
            Self::ForKeep { keep, settings } => (settings, Some(keep)),
            Self::Alone(settings) => (settings, None),
        }
    }
}

/// What Core has the audio thread do, outside of what is said and played.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum ToAudio {
    /// Play on this output from here on, and answer the request, once, by a
    /// [`Posted::DeviceOpened`].
    OpenDevice {
        /// The request.
        request: RequestNumber,
        /// The device, and whether its effects are left out.
        #[serde(flatten)]
        output: OutputChoice,
    },
    /// Keep the device awake this long, which it cannot refuse: in effect and saved
    /// already.
    KeepAwake(AwakeSeconds),
}

impl ShellAct {
    /// The ticket it carries, which its answer gives back once: kept by a shell that
    /// reads the answer from a line, which holds the ticket's name alone.
    #[must_use]
    pub fn ticket(self) -> Option<ActTicket> {
        match self {
            Self::Launch { ticket, .. } => Some(ActTicket::Launch(ticket)),
            Self::ReadModules(ticket) => Some(ActTicket::Modules(ticket)),
            Self::EndChild { .. }
            | Self::Watch(_)
            | Self::Work(_)
            | Self::Gui(_)
            | Self::Save(_)
            | Self::Audio(_) => None,
        }
    }

    /// The trace it is made for, none for one that is of no one trace.
    pub(super) const fn trace(&self) -> Option<TraceId> {
        match self {
            Self::Work(work) => Some(work.trace()),
            // None of these holds the trace of the work that asked it.
            Self::Launch { .. }
            | Self::ReadModules(_)
            | Self::EndChild { .. }
            | Self::Watch(_)
            | Self::Gui(_)
            | Self::Save(_)
            | Self::Audio(_) => None,
        }
    }

    /// The act it makes on Windows, as [`Effect::act`] says.
    #[cfg(test)]
    pub(super) const fn act(&self) -> Option<Act> {
        match self {
            Self::Work(work) => work.act(),
            // A child is one of Verbatim's own processes; a program's exit is waited
            // on, which changes nothing; the modules and the settings are Verbatim's
            // own files, and the menu and the settings dialog its own windows.
            Self::Launch { .. }
            | Self::ReadModules(_)
            | Self::EndChild { .. }
            | Self::Watch(_)
            | Self::Gui(_)
            | Self::Save(_)
            | Self::Audio(_) => None,
        }
    }
}

/// The ticket that a [`ShellAct`] carries, of whichever kind.
#[derive(Debug)]
pub enum ActTicket {
    /// Of a [`ShellAct::Launch`].
    Launch(LaunchTicket),
    /// Of a [`ShellAct::ReadModules`].
    Modules(ModulesTicket),
}

/// A ticket of an act's, which its answer gives back.
pub trait Ticketed: Debug + Serialize + Sized {
    /// What the answer's line holds of it.
    type Name: Debug + PartialEq + Serialize;

    /// The act that the one of `name` is of, as a miss says it.
    fn act(name: &Self::Name) -> String;

    /// The one of `name`, where `kept` is it.
    ///
    /// # Errors
    ///
    /// `kept`, given back, where it is another.
    fn out_of(kept: ActTicket, name: &Self::Name) -> Result<Self, ActTicket>;
}

impl Ticketed for LaunchTicket {
    type Name = PeerGeneration;

    fn act(name: &PeerGeneration) -> String {
        format!("a launch of generation {}", name.0.0)
    }

    fn out_of(kept: ActTicket, name: &PeerGeneration) -> Result<Self, ActTicket> {
        match kept {
            ActTicket::Launch(ticket) if ticket.generation() == *name => Ok(ticket),
            other @ (ActTicket::Launch(_) | ActTicket::Modules(_)) => Err(other),
        }
    }
}

/// Its line holds nothing of it, since one read is asked at a time.
impl Ticketed for ModulesTicket {
    type Name = ();

    fn act((): &()) -> String {
        "a read of the modules".to_owned()
    }

    fn out_of(kept: ActTicket, (): &()) -> Result<Self, ActTicket> {
        match kept {
            ActTicket::Modules(ticket) => Ok(ticket),
            other @ ActTicket::Launch(_) => Err(other),
        }
    }
}

/// What Core only tells, for its log or the control plane's event subscribers:
/// nothing of Core's reads it back.
#[derive(Debug)]
pub enum Tell {
    /// A decision, with the trace of the work it is about, none for one about a
    /// peer.
    Decided(Option<TraceId>, Decision),
    /// This gesture, which the user made, with the trace of what it began, none when
    /// it began nothing, as when it only passes.
    Gesture(Option<TraceId>, RaisedGesture),
    /// The outpost of this program exited, for this reason, and Core has handled its
    /// end: for the control plane's event subscribers.
    OutpostEnded(ProcessRun, ChildEnd),
    /// An entry's job starts running: for the control plane's event subscribers,
    /// ahead of every other effect of the job's.
    Started(Started),
}

impl Tell {
    /// The trace it is told in, none for one that is of no one trace.
    #[must_use]
    pub const fn trace(&self) -> Option<TraceId> {
        match self {
            Self::Decided(trace, _) | Self::Gesture(trace, _) => *trace,
            Self::Started(started) => Some(started.trace()),
            Self::OutpostEnded(..) => None,
        }
    }

    /// The decision it tells of, which a replay keeps, and lists where it is a defect
    /// that Core found in itself. Anything else told is held against nothing.
    #[must_use]
    pub fn decision(self) -> Option<Decision> {
        match self {
            Self::Decided(_, decision) => Some(decision),
            Self::Gesture(..) | Self::OutpostEnded(..) | Self::Started(_) => None,
        }
    }
}

/// What another thread of Core's process posts Core, which its shell passes on as it
/// is: an act's answer, or what the thread met by itself. Its line holds it under one
/// name of its own, so that none can be read back as another kind of item.
#[derive(Debug, Serialize, Deserialize)]
pub enum Posted {
    /// The keyboard hook is installed, a fact of Core's readiness, posted once as it
    /// starts.
    Hooked,
    /// What the settings dialog says, posted from the GUI's thread.
    Dialog(FromDialog),
    /// The saver's word on a write that changes of the settings dialog, or the command
    /// that saves the settings, waited for: all of them, by their [`ShellAct::Save`]s.
    Saved {
        /// What waited, each told of it now.
        keeps: NonEmpty<WaitingKeep>,
        /// Whether the file holds the settings, and if not, why.
        written: SaveOutcome,
    },
    /// The one answer to a [`ToAudio::OpenDevice`], posted from the mixer's delivery
    /// thread; from Core's own where the mixer could not be asked.
    DeviceOpened {
        /// The request.
        request: RequestNumber,
        /// Whether the device is the one in use. Where it is not, the one before is,
        /// and it was not opened or never tried.
        opened: bool,
    },
    /// The one answer to a [`ShellAct::Work`], posted from the thread that did it; from
    /// Core's own where none could start.
    Worked {
        /// The work's number.
        request: RequestNumber,
        /// What it gave, none where it failed, for the reason in the log.
        done: Option<HeldDone>,
    },
    /// An error line was logged on some thread of Core's process: the error sound is
    /// played, as NVDA's log handler plays one for each.
    ErrorLogged {
        /// The trace the line was written in, if any.
        line: Option<TraceId>,
    },
}

impl Shared {
    /// Takes what another thread posted.
    pub(super) fn posted(&mut self, posted: Posted) {
        match posted {
            Posted::Hooked => {
                if let Readiness::Waiting { hooked, .. } = &mut self.core.reducer.readiness {
                    *hooked = true;
                }
            }
            Posted::Dialog(said) => self.queue(dialog::Job::Said(said).into()),
            Posted::Saved { keeps, written } => self.saved(keeps, written),
            Posted::DeviceOpened { request, opened } => {
                self.queue(dialog::Job::DeviceAnswered { request, opened }.into());
            }
            Posted::Worked { request, done } => {
                let done = done.map(WorkDone::Held).ok_or(WorkFailed::Failed);
                self.worked(WorkAnswered::new(request, done));
            }
            // One sound, and nothing that can log an error, so that an
            // error line never raises another.
            Posted::ErrorLogged { line } => {
                let trace = line.unwrap_or_else(|| self.own_cause().trace());
                let error = self.sounded(Earcon::Error, trace);
                self.effects.push(Effect::Play(error));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::fixtures::request;
    use verbatim_settings::dialog::{ChangeNumber, Problem, SettingAt};

    use super::*;
    use crate::machinery::jobs::work::ClipboardText;

    /// An example of each kind of [`Posted`], by its name; a kind left out does not
    /// compile.
    macro_rules! examples {
        ($($kind:pat => $example:expr),+ $(,)?) => {{
            const fn _each(posted: &Posted) {
                match posted {
                    $($kind)|+ => {}
                }
            }
            [$({
                let example = $example;
                assert!(matches!(example, $kind), "{example:?}");
                example
            }),+]
        }};
    }

    /// What is posted reads back from its line as it was.
    #[test]
    fn what_is_posted_reads_back_as_it_was() {
        let number = std::num::NonZeroU64::MIN;
        let but_device = WaitingKeep::ButDevice {
            number: ChangeNumber(std::num::NonZeroU64::MAX),
            device: Box::new(Problem::NotRunning(SettingAt::output_device())),
        };
        let examples = examples! {
            Posted::Hooked => Posted::Hooked,
            Posted::Dialog(_) => Posted::Dialog(FromDialog::Cancel),
            Posted::Saved { .. } => Posted::Saved {
                keeps: NonEmpty::of(WaitingKeep::Whole(ChangeNumber(number)), [but_device]),
                written: SaveOutcome::Written,
            },
            Posted::DeviceOpened { .. } => Posted::DeviceOpened { request: request(2), opened: true },
            Posted::Worked { .. } => Posted::Worked {
                request: request(2),
                done: Some(HeldDone::ReadClipboard(ClipboardText::Long(1_024))),
            },
            Posted::ErrorLogged { .. } => Posted::ErrorLogged {
                line: Some("listener-1.1:7".parse().expect("a trace id")),
            },
        };
        for posted in examples {
            let line = serde_json::to_string(&posted).expect("its line");
            let read: Posted = serde_json::from_str(&line).expect("it reads back");
            assert_eq!(format!("{read:?}"), format!("{posted:?}"), "{line}");
        }
    }
}
