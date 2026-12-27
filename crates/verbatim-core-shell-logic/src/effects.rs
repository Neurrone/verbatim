//! What each effect Core's reducer gives does: the one body, which the live
//! shell and the replay both run over their [`Outside`].

use verbatim_config::SoundVolume;
use verbatim_core_rewrite::{Effect, Exit, Input, Leaving, ToChild};
use verbatim_input::HookTable;
use verbatim_model::{Earcon, TraceId};
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{PeerGeneration, Time};
use verbatim_speech::Event;
use verbatim_speech::reducer::{Measured, Say};
use verbatim_windows_calls::api::{Hands, MenuAt, Sends, ShellApi as _};
use verbatim_windows_calls::json::Body;

use crate::Windows as _;
use crate::act::{self, Act};
use crate::child::Carried;
use crate::outside::{Defect, NotOpen, Outside, Told};
use crate::recording;

/// Applies one effect of the step made at `now`, `voice` the synthesizer's
/// volume after it, as
/// [`crate::serve::Shell::apply`] says.
///
/// # Errors
///
/// A call a replay's recording does not hold, past which nothing is known.
pub fn apply<O: Outside>(
    outside: &mut O,
    effect: Effect,
    now: Time,
    voice: Option<SoundVolume>,
    by: &impl Sends,
    inline: &mut Vec<Input>,
) -> Result<(), O::Exited> {
    outside.applying(trace_of(&effect), |outside| {
        applied(outside, effect, now, voice, by, inline)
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

/// Reports `earcon` on `trace` as the theme does, by its sound, its words or
/// neither: the one way Core's shell plays a sound outside an utterance. `voice`
/// is the synthesizer's volume.
fn report<O: Outside>(
    outside: &mut O,
    earcon: Earcon,
    trace: TraceId,
    voice: Option<SoundVolume>,
    by: &impl Hands,
) {
    let Event { sound, words } = outside.renderer().event(earcon, trace, voice, by);
    if let Some(sound) = sound {
        outside.play(sound);
    }
    if let Some(handed) = words {
        let measured = None;
        outside.say(Say { handed, measured }, by);
    }
}

/// What Core reports as it leaves, as `asked`, once its loop is over: that it
/// exits, unless another Core takes its place. Its sound follows no voice, as
/// NVDA's does not: NVDA has ended its synthesizer by then
/// (`nvda/source/core.py` 1128 and 1138 to 1145).
pub fn farewell<O: Outside>(outside: &mut O, asked: Exit, by: &impl Hands) {
    match asked.leaving() {
        Leaving::Quit => report(outside, Earcon::Exit, asked.trace(), None, by),
        Leaving::Replaced => verbatim_log::info!(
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
    voice: Option<SoundVolume>,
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
            outside.tell(Told::Opened(generation, run, opened));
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
        Effect::Say(id, key, speech, spelling, unsaid, last_key) => {
            let path = unsaid.said(now);
            let said = (key, path.cause().trace());
            recording::saying(outside, id.id(), &speech);
            let segments = speech.segments().to_vec();
            let handed = outside.renderer().say(id, segments, spelling, said, voice);
            // Core keeps nothing of one that is not handed on, which has no
            // mark and no subject, so no end of it is owed.
            if let Some(handed) = handed {
                let measured = Some(Measured { path, last_key });
                outside.say(Say { handed, measured }, by);
            }
        }
        Effect::StopAllSpeech => {
            outside.stop_speech(by);
        }
        Effect::DropStaleSpeech(ids) => {
            outside.drop_speech(ids, by);
        }
        Effect::Play(earcon, trace) => {
            report(outside, earcon, trace, voice, by);
        }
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
        // No command presses a chord yet.
        Effect::Press(_) => {
            outside.defect(Defect::PressedChord);
        }
        Effect::KeyTable(gestures) => {
            let table = HookTable {
                generation: outside.table_generation().next(),
                gestures,
            };
            let line = Act::HookTable(table.clone()).told(by);
            outside.publish_table(table, line);
        }
        Effect::Save(settings) => {
            let line = act::saving(&settings, by);
            outside.save(*settings, line);
        }
        Effect::Log(_, decision) => tell(outside, Told::Decided(decision)),
        Effect::Gesture(_, raised) => tell(outside, Told::Gesture(raised)),
        Effect::OutpostEnded(program, end) => tell(outside, Told::OutpostEnded(program, end)),
        Effect::Started(started) => tell(outside, Told::Started(started)),
        Effect::ApplySpeech { request, asked } => {
            outside.apply_speech(request, asked, by);
        }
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

/// The trace `effect` is made for, none for one that is of no one trace.
#[must_use]
pub const fn trace_of(effect: &Effect) -> Option<TraceId> {
    match effect {
        Effect::Log(trace, _) | Effect::Gesture(trace, _) => *trace,
        Effect::Say(_, _, _, _, unsaid, _) => Some(unsaid.trace()),
        Effect::Work(work) => Some(work.trace()),
        Effect::Started(started) => Some(started.trace()),
        Effect::Play(_, trace) => Some(*trace),
        Effect::Send(sending) => sending.message().trace(),
        Effect::Watch(_)
        | Effect::ClosePipe(_)
        | Effect::Launch(..)
        | Effect::Open(..)
        | Effect::EndChild(..)
        | Effect::Check(_)
        | Effect::Ready
        | Effect::OutpostEnded(..)
        | Effect::Answer(_)
        | Effect::ShowMenu
        | Effect::StopAllSpeech
        | Effect::DropStaleSpeech(_)
        | Effect::ApplySpeech { .. }
        | Effect::SendKeys(_)
        | Effect::ReleaseAtExit(_)
        | Effect::Reminded
        | Effect::KeyTable(_)
        | Effect::Save(_)
        | Effect::Press(_)
        | Effect::AbandonWork(_) => None,
    }
}

#[cfg(test)]
mod tests;
