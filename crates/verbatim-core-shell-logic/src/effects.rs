//! What each effect Core's reducer gives does: the one body, which the live
//! shell and the replay both run over their [`Outside`].

use verbatim_core::{Effect, Exit, Input, Sounded, ToChild};
use verbatim_input::{HookTable, ToHook};
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{PeerGeneration, Time};
use verbatim_speech::Event;
use verbatim_speech::reducer::{FromCore, Measured, Say};
use verbatim_windows_calls::api::{Hands, MenuAt, Sends, ShellApi as _};
use verbatim_windows_calls::json::Body;

use crate::Windows as _;
use crate::act::{self, Act, ToAudio};
use crate::child::Carried;
use crate::outside::{Defect, NotOpen, Outside, Told};
use crate::recording;

/// Applies one effect of the step made at `now`, as
/// [`crate::serve::Shell::apply`] says.
///
/// # Errors
///
/// A call a replay's recording does not hold, past which nothing is known.
pub fn apply<O: Outside>(
    outside: &mut O,
    effect: Effect,
    now: Time,
    by: &impl Sends,
    inline: &mut Vec<Input>,
) -> Result<(), O::Exited> {
    outside.applying(effect.trace(), |outside| {
        applied(outside, effect, now, by, inline)
    })
}

/// Writes `message` to the child of `generation`.
pub(crate) fn write<O: Outside>(
    outside: &mut O,
    generation: PeerGeneration,
    message: ToChild,
    by: &impl Sends,
) {
    match Body::of(&Carried(&message)) {
        Ok(body) => {
            if let Err(NotOpen) = outside.write(generation, message, &body, by) {
                outside.defect(Defect::Unwritten(generation));
            }
        }
        Err(error) => {
            outside.defect(Defect::Unencodable(generation, error.to_string()));
        }
    }
}

/// Reports what `sounded` tells of as the theme does, by its sound, its words or
/// neither: the one way Core's shell plays a sound outside an utterance.
fn report<O: Outside>(outside: &mut O, sounded: Sounded, by: &impl Hands) {
    let (earcon, trace) = (sounded.earcon(), sounded.trace());
    let rendering = sounded.rendering();
    let Event { sound, words } = outside.renderer().event(earcon, trace, rendering, by);
    if let Some(sound) = sound {
        outside.play(sound);
    }
    if let Some(handed) = words {
        let measured = None;
        say(outside, Say { handed, measured }, by);
    }
}

/// Hands `said` to speech.
fn say<O: Outside>(outside: &mut O, said: Say, by: &impl Hands) {
    outside.speech(FromCore::Say(Box::new(said)), by);
}

/// Tells the keyboard hook `told`, whose line is written first.
pub(crate) fn hook<O: Outside>(outside: &mut O, told: ToHook, by: &impl Hands) {
    let line = Act::Hook(told.clone()).told(by);
    outside.hook(told, line);
}

/// Tells the audio thread `told`, whose line is written first.
fn audio<O: Outside>(outside: &mut O, told: ToAudio, by: &impl Hands) {
    let line = Act::Audio(told.clone()).told(by);
    outside.audio(told, line);
}

/// What Core reports as it leaves, as `asked`, once its loop is over: that it
/// exits, unless another Core takes its place or the user has the sound off.
pub fn farewell<O: Outside>(outside: &mut O, asked: Exit, by: &impl Hands) {
    match asked {
        Exit::Quit(sounded) => report(outside, sounded, by),
        Exit::QuitUnsounded(_) => {}
        Exit::Replaced(_) => verbatim_log::info!(
            verbatim_log::Category::Processes,
            "Core is replaced, and plays no exit sound"
        ),
    }
}

/// [`apply`], in the trace of `effect`.
fn applied<O: Outside>(
    outside: &mut O,
    effect: Effect,
    now: Time,
    by: &impl Sends,
    inline: &mut Vec<Input>,
) -> Result<(), O::Exited> {
    match effect {
        Effect::Send(sending) => {
            let (generation, message, window) = sending.into_parts();
            if let (Some(number), Some(window)) = (message.asks(), window)
                && outside.windows().0.hung(window)?
            {
                inline.push(Input::RefusedHung(number));
                return Ok(());
            }
            write(outside, generation, message, by);
        }
        Effect::Watch(runs) => {
            for run in runs.iter() {
                let line = Act::Watch(*run).told(by);
                outside.watch(*run, line, by);
            }
        }
        Effect::ClosePipe(open) => close(outside, open.close(), by),
        Effect::Launch(ticket, kind) => {
            let generation = ticket.generation();
            let line = Act::Launch { generation, kind }.told(by);
            outside.launch(ticket, kind, line);
        }
        Effect::Open(generation, run) => {
            let (windows, ignored) = outside.windows();
            let opened = ignored.open_run(windows, run)?;
            outside.tell(Told::Opened(generation, run, opened.clone()));
            inline.push(opened.input(generation, run));
        }
        Effect::EndChild(generation, why) => end_child(outside, generation, why, by),
        Effect::Check(windows) => inline.push(crate::check(outside.windows().0, windows)?),
        Effect::Work(work) => {
            let mut unbuilt = None;
            let (windows, ignored) = outside.windows();
            let ignored = |pid| ignored.contains(pid);
            let worked = crate::work(windows, &ignored, work, |kind| unbuilt = Some(kind))?;
            if let Some(kind) = unbuilt {
                outside.defect(Defect::UnbuiltWork(kind));
            }
            inline.push(Input::Worked(worked));
        }
        // Every `Work` is answered at once.
        Effect::AbandonWork(_) => {}
        // Stamped by the step's own time, so that no clock is read for it.
        Effect::Say(saying) => {
            let (id, speech) = (saying.id(), saying.speech());
            let path = saying.unsaid().said(now);
            let said = (saying.key(), path.cause().trace());
            recording::saying(outside, id.id(), speech);
            let segments = speech.segments().to_vec();
            let rendering = saying.rendering();
            let handed = outside.renderer().say(id, segments, rendering, said);
            // Core keeps nothing of one that is not handed on, which has no
            // mark and no subject, so no end of it is owed.
            if let Some(handed) = handed {
                let measured = Some(Measured {
                    path,
                    last_key: saying.last_key(),
                });
                say(outside, Say { handed, measured }, by);
            }
        }
        Effect::Speech(ask) => {
            outside.speech(FromCore::Asked(ask), by);
        }
        Effect::Play(sounded) => report(outside, sounded, by),
        Effect::Answer(answer) => answer.give(),
        Effect::Ready => {
            outside.tell(Told::Ready);
            if let Some(name) = outside.ready_event() {
                let set = outside.acts().ready(&name)?;
                outside.tell(Told::ReadySet(name, set));
            }
        }
        Effect::ShowMenu => {
            let posted = outside.show_menu(MenuAt::CentreOfDesktop)?;
            outside.tell(Told::MenuShown(posted));
        }
        Effect::SendKeys(keys) => {
            let sent = outside.acts().send_keys(&keys)?;
            outside.tell(Told::KeysSent(sent));
        }
        Effect::ReleaseAtExit(strokes) => {
            let released = outside.acts().release_at_exit(&strokes)?;
            outside.tell(Told::KeysReleased {
                named: strokes.len(),
                released,
            });
        }
        Effect::Reminded => inline.extend(recording::reminded(outside, by)),
        // No request asks for a reload yet, so Core never has it read.
        Effect::ReadModules(_) => {
            outside.defect(Defect::UnbuiltWork("ReadModules"));
        }
        // No command presses a chord yet.
        Effect::Press(_) => {
            outside.defect(Defect::PressedChord);
        }
        Effect::KeyTable(rules) => {
            let table = HookTable {
                generation: outside.table_generation().next(),
                rules: *rules,
            };
            hook(outside, ToHook::HookTable(table), by);
        }
        Effect::Save { settings, keep } => {
            let line = act::saving(&settings, keep.as_ref(), by);
            outside.save(*settings, keep, line);
        }
        Effect::OpenDevice { request, device } => {
            audio(outside, ToAudio::OpenDevice { request, device }, by);
        }
        Effect::KeepAwake(seconds) => audio(outside, ToAudio::KeepAwake(seconds), by),
        Effect::Dialog(told) => {
            let posted = outside.tell_dialog(told)?;
            outside.tell(Told::DialogTold(posted));
        }
        Effect::Log(_, decision) => tell(outside, Told::Decided(decision)),
        Effect::Gesture(_, raised) => tell(outside, Told::Gesture(raised)),
        Effect::OutpostEnded(program, end) => tell(outside, Told::OutpostEnded(program, end)),
        Effect::Started(started) => tell(outside, Told::Started(started)),
    }
    Ok(())
}

/// Says `told`.
fn tell(outside: &mut impl Outside, told: Told) {
    outside.tell(told);
}

/// Closes the pipe of the child of `generation`; a close of none open is a
/// defect.
pub(crate) fn close(outside: &mut impl Outside, generation: PeerGeneration, by: &impl Hands) {
    let line = Act::ClosePipe(generation).told(by);
    if let Err(NotOpen) = outside.close(generation, line, by) {
        outside.defect(Defect::NoOpenPipe(generation));
    }
}

/// Ends the process of the child of `generation`, for `why`.
pub(crate) fn end_child(
    outside: &mut impl Outside,
    generation: PeerGeneration,
    why: EndWhy,
    by: &impl Hands,
) {
    let line = Act::EndChild { generation, why }.told(by);
    outside.end_child(generation, why, line);
}

#[cfg(test)]
mod tests;
