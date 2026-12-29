//! What each item Core's thread takes comes to: the one body, which the
//! live shell and the replay both run over their [`Outside`].

use std::time::Duration;

use verbatim_config::gui::{MenuAt, ToGui};
use verbatim_control_protocol::CoreFault;
use verbatim_core::{ControlInput, HarnessNumber, Input, Leaving, ShellAct};
use verbatim_input::{FromHook, ToHook};
use verbatim_model::Message;
use verbatim_protocol::peer::PeerGeneration;
use verbatim_protocol::peer::end::{ChildEnd, EndWhy};
use verbatim_protocol::speech::{FromSpeech, SpeechAnswer};
use verbatim_windows_calls::api::{Hands, Sends, TestFault};

use crate::Windows as _;
use crate::inbox::{Control, Item, Parts, Stop, Waking};
use crate::outside::{Defect, Outside, Told};
use crate::recording;
use crate::serve::{Steps, Taken};
use crate::{act, effects};

/// How long Core waits at its exit, from the exit's start: for the exit's
/// sound or words and its readers' exits, until the one deadline the exit
/// computes, and for the GUI's end, which the GUI bounds by this limit from its own
/// asking, made at the exit's start, since the bound is a recorded call's
/// argument. The old app's bound for the exit sound, inside the guardian's
/// 15-second exiting limit.
pub const EXIT_LIMIT: Duration = Duration::from_secs(2);

/// The inputs `woken` comes to for `reducer`, or the thread of Core's it
/// says is lost, or that no synthesizer runs; what taking it hands on to other threads, by `by`.
///
/// # Errors
///
/// What it needs is not in a replay's recording, or Core ended there.
pub fn take<O: Outside, D: Steps>(
    outside: &mut O,
    woken: Waking<O::Parts>,
    reducer: &D,
    by: &impl Sends,
) -> Result<Taken, O::Exited> {
    let inputs = match woken {
        Waking::Message(generation, message) => vec![message.input(generation)],
        Waking::Undecoded(frame) => vec![Input::Undecoded(frame.generation)],
        Waking::Hooked(FromHook::Key(key)) => reducer.key(&key),
        Waking::Hooked(FromHook::Handled(number)) => {
            vec![Input::HarnessKey(HarnessNumber::new(number))]
        }
        Waking::Hooked(FromHook::WakeRefused { os_error }) => {
            outside.tell(Told::WakeRefused { os_error });
            Vec::new()
        }
        Waking::Item(item) => return item_taken(outside, item, reducer, by),
    };
    Ok(Taken::Inputs(inputs))
}

/// What an item of Core's inbox comes to.
fn item_taken<O: Outside, D: Steps>(
    outside: &mut O,
    item: Item<O::Parts>,
    reducer: &D,
    by: &impl Sends,
) -> Result<Taken, O::Exited> {
    let inputs = match item {
        Item::Launched(ticket, launched) => {
            let open = outside.ticket(ticket)?.launched(outside.stray());
            let generation = open.generation();
            let (pid, recording) = outside.adopt(generation, launched, by);
            recording::reader_started(outside, generation, recording.as_ref(), by);
            vec![Input::Launched(open, pid)]
        }
        Item::Posted(posted) => vec![Input::Posted(posted)],
        Item::LaunchFailed(ticket) => vec![Input::LaunchFailed(outside.ticket(ticket)?)],
        Item::ModulesRead { ticket, modules } => {
            let ticket = outside.ticket(ticket)?;
            vec![Input::ModulesRead(ticket, modules.into_built_in())]
        }
        Item::Exited(exit) => exited(outside, exit)?,
        // Always an input: the run exited, whether or not its watch is held.
        Item::ProgramExited(run) => {
            outside.unwatch(act::unwatching(run, by));
            vec![Input::ProgramExited(run)]
        }
        // Core's shell ended it as its pipe closed.
        Item::Unwaited(generation) => vec![Input::Exited(generation, ChildEnd::EndedByCore)],
        Item::Ended(generation) | Item::Unjoined(generation) => vec![Input::PipeEnded(generation)],
        // Ended as Core ends a child it does not want. Core, which holds
        // the child no more, takes its exit as one of a generation it does
        // not hold.
        Item::Strayed(generation) => {
            effects::close(outside, generation, by);
            let why = EndWhy::Unwanted;
            effects::act(outside, ShellAct::EndChild { generation, why }, by);
            Vec::new()
        }
        Item::Speech(FromSpeech::Answer(answer)) => answered(outside, answer, by),
        Item::Speech(FromSpeech::NoSpeech(tried)) => return Ok(Taken::NoSpeech(tried)),
        Item::Control(control) => controlled(outside, control, reducer, by)?,
        // A replaced Core leaves with no exit sound
        // (`docs/parity/system.md`, "Replacing a running instance"). Neither
        // waits for a recording: the guardian ends a Core that outstays its limit.
        Item::Stop(stop) => {
            outside.tell(Told::StopAsked(stop));
            quit(
                outside,
                match stop {
                    Stop::Quit => Leaving::Quit,
                    Stop::Replaced => Leaving::Replaced,
                },
                by,
            )
        }
        Item::Quit => {
            outside.tell(Told::ExitChosen);
            exit(outside, by)
        }
        Item::BlockedByBox => vec![Input::Say(Message::DialogRequiresResponse)],
        Item::Recording(told) => recording::take(outside, told, by),
        Item::ReleaseHeldKeys(lost) => return Ok(Taken::Release(outside.lost(lost)?)),
    };
    Ok(Taken::Inputs(inputs))
}

/// The user's exit, by the menu or a client: a recording that was asked for is saved
/// first.
fn exit(outside: &mut impl Outside, by: &impl Hands) -> Vec<Input> {
    recording::exit(outside).unwrap_or_else(|| quit(outside, Leaving::Quit, by))
}

/// Each quit: the hook stops before it is stepped, so that no key joins the
/// unsent keys after it.
pub(crate) fn quit(outside: &mut impl Outside, leaving: Leaving, by: &impl Hands) -> Vec<Input> {
    effects::hook(outside, ToHook::StopKeys, by);
    vec![Input::Quit(leaving)]
}

/// The inputs of a closing child's exit: its code read while its handle is
/// held, and parsed once, then what it left let go.
///
/// # Errors
///
/// A replay's recording does not hold the read.
pub fn exited<O: Outside>(
    outside: &mut O,
    exit: <O::Parts as Parts>::Exit,
) -> Result<Vec<Input>, O::Miss> {
    let generation: PeerGeneration = exit.into();
    let Some(pid) = outside.exiting(generation) else {
        outside.defect(Defect::NoClosingChild(generation));
        return Ok(Vec::new());
    };
    let read = outside.windows().0.exit_code(pid)?;
    outside.ended(generation, pid, read);
    Ok(vec![Input::Exited(generation, read.end())])
}

/// Takes `item` at Core's exit, after its reducer's last step: a closing
/// child's exit is read and logged, so that a recording holds every reader's
/// code, and nothing is stepped.
///
/// # Errors
///
/// A replay's recording does not hold the read.
pub fn at_exit<O: Outside>(outside: &mut O, item: Item<O::Parts>) -> Result<(), O::Miss> {
    if let Item::Exited(exit) = item {
        let _unstepped = exited(outside, exit)?;
    }
    Ok(())
}

/// The inputs of a request of the control plane's: a read is answered at
/// once from the reducer's records, and a menu opened at once.
fn controlled<O: Outside, D: Steps>(
    outside: &mut O,
    control: Control<<O::Parts as Parts>::Reply>,
    reducer: &D,
    by: &impl Hands,
) -> Result<Vec<Input>, O::Exited> {
    Ok(match control {
        Control::Read(read) => {
            outside.read(read, reducer);
            Vec::new()
        }
        Control::AwaitIdle {
            after,
            within,
            reply,
        } => vec![Input::Control(ControlInput::AwaitIdle {
            after: after.map(HarnessNumber::new),
            within,
            reply: outside.reply(reply),
        })],
        Control::DumpTree { locations, reply } => {
            vec![Input::Control(ControlInput::DumpTree {
                locations,
                reply: outside.reply(reply),
            })]
        }
        Control::ReloadRules { of, reply } => {
            vec![Input::Control(ControlInput::ReloadRules {
                of,
                reply: outside.reply(reply),
            })]
        }
        Control::Quit => exit(outside, by),
        // As a click on the tray icon: at the pointer, without Core's queue
        // (`verbatim_control_protocol::Request::OpenMenu`).
        Control::OpenMenu(reply) => {
            let posted = outside.tell_gui(&ToGui::Menu(MenuAt::Pointer))?;
            outside.menu_told(reply, posted);
            Vec::new()
        }
        Control::DumpRecorder(reply) => {
            outside.dump(reply);
            Vec::new()
        }
        Control::StartRecording {
            folder,
            video,
            reply,
        } => {
            recording::start(outside, folder, video, reply);
            Vec::new()
        }
        Control::StopRecording(reply) => {
            recording::stop(outside, reply);
            Vec::new()
        }
        // Raised in this turn, Core's stamp busy: a hang is judged from
        // that stamp.
        Control::InjectFault(fault) => {
            outside.fault(&match fault {
                CoreFault::PanicCore => TestFault::PanicCore,
                CoreFault::PanicThread => TestFault::PanicThread,
                CoreFault::Crash => TestFault::Crash,
                CoreFault::FastFail => TestFault::FastFail,
                CoreFault::Hang => TestFault::Hang,
            })?;
            Vec::new()
        }
    })
}

#[cfg(test)]
pub(crate) mod tests;

/// Takes what speech told, and quits behind the last words of a quit.
fn answered<O: Outside>(outside: &mut O, answer: SpeechAnswer, by: &impl Sends) -> Vec<Input> {
    let last = recording::spoken(outside, &answer);
    let mut inputs = vec![Input::Speech(answer)];
    if last {
        inputs.extend(quit(outside, Leaving::Quit, by));
    }
    inputs
}
