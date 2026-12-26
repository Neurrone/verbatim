//! Which of Core's effects and shell work act on Windows outside the batch,
//! each a row of the real-API matrix (`verbatim_model::act`). The matches
//! are exhaustive, so a new effect or work decides its row here (Claude,
//! 2026-12-07).

use verbatim_model::act::Act;

use super::reducer::Effect;
use super::work::ShellWork;

/// The act `effect` makes on Windows, none for an effect that stays in
/// Verbatim's own processes.
#[must_use]
pub(crate) fn of_effect(effect: &Effect) -> Option<Act> {
    match effect {
        Effect::SendKeys(_) => Some(Act::SendHeldStroke),
        Effect::ReleaseAtExit(_) => Some(Act::ReleaseAtExit),
        Effect::Press(_) => Some(Act::PressChord),
        Effect::Work(work) => of_work(work.work()),
        // A message to a reader runs in the batch; whether a window is hung
        // is read, which changes nothing; a child Core starts and ends is one
        // of Verbatim's own processes; a program's exit is waited on, which
        // changes nothing; a popped menu is Verbatim's own window.
        Effect::Send(..)
        | Effect::Watch(_)
        | Effect::ClosePipe(_)
        | Effect::Launch(..)
        | Effect::Open(..)
        | Effect::EndChild(..)
        | Effect::Say(..)
        | Effect::Profiles(_)
        | Effect::ApplySpeech { .. }
        | Effect::StopAllSpeech
        | Effect::DropStaleSpeech(_)
        | Effect::Check(_)
        | Effect::AbandonWork(_)
        | Effect::Ready
        | Effect::OutpostEnded(..)
        | Effect::Started(_)
        | Effect::Answer(_)
        | Effect::ShowMenu
        | Effect::KeyTable(_)
        | Effect::Save(_)
        | Effect::Reminded
        | Effect::Play(..)
        | Effect::Gesture(..)
        | Effect::Log(..) => None,
    }
}

/// The act `work` makes on Windows, none for a read.
#[must_use]
pub(crate) const fn of_work(work: &ShellWork) -> Option<Act> {
    match work {
        ShellWork::WriteClipboard(_) => Some(Act::WriteClipboard),
        ShellWork::Open(_) => Some(Act::Open),
        ShellWork::MovePointer(_) => Some(Act::MovePointer),
        ShellWork::ReadClipboard
        | ShellWork::ForegroundWindow
        | ShellWork::KeyState(_)
        | ShellWork::Hung(_)
        | ShellWork::Acceptance(_)
        | ShellWork::FocusWindow(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use verbatim_model::act::Act;
    use verbatim_protocol::peer::fixtures::TRACE;
    use verbatim_protocol::peer::{RequestNumber, Time};

    use super::super::commands::Chord;
    use super::super::reducer::Effect;
    use super::super::work::{PointerMove, ScreenPoint, ShellWork, Work};
    use super::of_effect;

    /// Every act of the matrix is one an effect makes, so no row stands for
    /// an act Core never makes.
    #[test]
    fn each_act_is_made_by_an_effect() {
        let number = RequestNumber(NonZeroU64::MIN);
        let work = |work| Effect::Work(Work::new((number, TRACE), work, Time(0)));
        let effects = [
            Effect::SendKeys(Vec::new()),
            Effect::ReleaseAtExit(Vec::new()),
            Effect::Press(Chord::new(Vec::new(), 0x41, 0x1E, false)),
            work(ShellWork::WriteClipboard(String::new())),
            work(ShellWork::Open(String::new())),
            work(ShellWork::MovePointer(PointerMove::new(
                ScreenPoint::new(0, 0),
                None,
            ))),
            work(ShellWork::ReadClipboard),
            Effect::StopAllSpeech,
        ];
        let made: Vec<Act> = effects.iter().filter_map(of_effect).collect();
        assert_eq!(made, Act::ALL);
    }
}
