//! What the keyboard hook does with each recorded key.

use verbatim_core_rewrite::commands::{self, Refused, Resolved};
use verbatim_core_rewrite::features;
use verbatim_core_rewrite::{Core, Input, KeySpeech, Press};
use verbatim_input::{
    DecisionConfig, DecisionMachine, HoldPermit, KeyEvent, KeyInput, KeySource, KeySpeechEffect,
    KeyboardLayout, Tables, Verdict,
};
use verbatim_model::peer::Time;
use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
use verbatim_model::{FocusTextKind, GestureId, GestureParseError, KeySeq};
use verbatim_world::Deed;
use verbatim_world::format::Key;

use super::Replay;

/// What the keyboard hook asks of Core: its features' own answers, unless a
/// test gives others.
#[derive(Clone, Copy, Debug)]
pub struct Keyboard {
    /// What text the focus has.
    pub focus_text: fn(&Core) -> FocusTextKind,
    /// What a press of a gesture comes to.
    pub command: fn(&Core, &GestureId) -> Resolved,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            focus_text: features::focus_text,
            command: commands::resolve,
        }
    }
}

/// What the hook may do with the key `vk`, as `permit` in
/// `crates/verbatim-input-windows/src/hook.rs` decides it, but for the
/// conditions that the crate's guide lists under "Limits".
fn permit(text: FocusTextKind, vk: u16) -> HoldPermit {
    const ENTER: u16 = 0x0D;
    match text {
        FocusTextKind::Field => HoldPermit::HoldAndDefer,
        FocusTextKind::Terminal if vk != ENTER => HoldPermit::HoldAndDefer,
        FocusTextKind::Terminal | FocusTextKind::None => HoldPermit::Defer,
    }
}

/// What a press of the key `vk` comes to, named `gesture` by the hook if it
/// names one, as `command` resolves it.
fn resolve(
    core: &Core,
    command: fn(&Core, &GestureId) -> Resolved,
    gesture: Option<&GestureId>,
    vk: u16,
) -> Resolved {
    match gesture {
        Some(gesture) => command(core, gesture),
        None => Resolved::Refused(commands::unmapped(vk)),
    }
}

/// The hook's decisions, as the product makes them.
pub(crate) fn machine() -> Result<DecisionMachine, GestureParseError> {
    let show_menu = GestureId::parse("kb:verbatim+v")?;
    let tables = Tables::for_layout(KeyboardLayout::Desktop, show_menu);
    Ok(DecisionMachine::new(
        DecisionConfig::default(),
        tables.gesture_map(),
    ))
}

impl Replay {
    /// Does with a key what the hook would.
    pub(crate) fn key(&mut self, key: &Key) {
        let event = KeyEvent {
            vk: key.vk,
            scan_code: key.scan.into(),
            extended: key.flags & 1 != 0,
            injected: key.injected,
            pressed: key.flags & 0x80 == 0,
        };
        let text = (self.keyboard.focus_text)(&self.driver.core());
        let decision = self.machine.on_key(KeyInput {
            event,
            now: self.now.0,
            num_lock: false,
            source: KeySource::User,
            permit: permit(text, event.vk),
            may_mask: false,
        });
        if event.pressed {
            self.last_key = KeySeq::after(self.last_key);
        }
        let speech = match decision.speech {
            Some(KeySpeechEffect::Cancel) => {
                self.cancel(self.last_key);
                KeySpeech::Cancels
            }
            // The replay does not pause speech, so a recording that does
            // stops here.
            Some(pause @ KeySpeechEffect::TogglePause) => self.stop(pause),
            None => KeySpeech::Untouched,
        };
        let stroke = |sequence| Stroke {
            vk: event.vk,
            scan_code: event.scan_code,
            extended: event.extended,
            sequence,
        };
        let verdict = decision.verdict();
        let gesture = decision.emitted().or(decision.observed());
        // Every press that does something to speech reaches Core, so that
        // say-all stops at its cut: a swallowed one with no gesture, the
        // Verbatim modifier's own, runs nothing.
        let swallowed = verdict == Verdict::Swallow && gesture.is_none();
        if event.pressed && (!swallowed || decision.speech.is_some()) {
            let held = match verdict {
                // Its modifiers are down already.
                Verdict::Hold(place) => Some(HeldStroke {
                    stroke: stroke(place),
                    modifiers: Vec::new(),
                }),
                _ => None,
            };
            let press = Press::new(
                self.last_key,
                held,
                Time(self.now.0),
                speech,
                decision.modifier,
            );
            let command = self.keyboard.command;
            let gesture = gesture.map(|raised| &raised.gesture);
            let resolved = if swallowed {
                Resolved::Refused(Refused::Passes)
            } else {
                resolve(&self.driver.core(), command, gesture, event.vk)
            };
            self.core(Input::Pressed(press, resolved));
        }
        match verdict {
            Verdict::Pass => self.pass(stroke(0), event.pressed),
            Verdict::Defer(place) => self.core(Input::Deferred {
                stroke: stroke(place),
                pressed: event.pressed,
            }),
            Verdict::Swallow | Verdict::Hold(_) => {}
        }
    }

    /// Sends the program keys that the hook held or deferred.
    pub(crate) fn send_keys(&mut self, keys: Vec<SentTransition>) {
        for key in keys {
            let (stroke, transitions) = match key {
                SentTransition::Held(held) => (held.stroke, vec![true, false]),
                SentTransition::Deferred { stroke, pressed } => (stroke, vec![pressed]),
            };
            self.machine.passed_on(stroke.sequence);
            for pressed in transitions {
                self.pass(stroke, pressed);
            }
        }
    }

    fn pass(&mut self, stroke: Stroke, pressed: bool) {
        let deed = Deed::Pass {
            vk: stroke.vk,
            extended: stroke.extended,
            released: !pressed,
        };
        // The server logs a miss.
        let done = self.server.borrow_mut().did(self.now, deed.clone());
        self.note(format_args!("passed {deed:?}: {done:?}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_modifier_the_hook_names_nothing_for_passes_and_another_key_is_unbound() {
        const SHIFT: u16 = 0x10;
        const RIGHT_CONTROL: u16 = 0xA3;
        const F: u16 = 0x46;
        let replay = Replay::new(include_str!(
            "../../verbatim-core-rewrite/src/features/editable_text/scenarios/notepad_caret/world-1.jsonl"
        ))
            .expect("the recording loads");
        let core = replay.driver.core();
        let command = Keyboard::default().command;
        let refused = |vk| match resolve(&core, command, None, vk) {
            Resolved::Refused(refused) => refused,
            Resolved::Runs(job) => panic!("{vk} runs {job:?}"),
        };
        assert_eq!(refused(SHIFT), Refused::Passes);
        assert_eq!(refused(RIGHT_CONTROL), Refused::Passes);
        assert_eq!(refused(F), Refused::Unbound);
    }

    /// The Verbatim modifier tapped alone is swallowed with no gesture, and
    /// still cuts speech, so its press reaches Core, which runs nothing for
    /// it, and stops say-all in its turn.
    #[test]
    fn the_verbatim_modifier_alone_reaches_core_as_a_press_that_cuts_and_runs_nothing() {
        const INSERT: u16 = 0x2D;
        let mut replay = Replay::new(include_str!(
            "../../verbatim-core-rewrite/src/features/editable_text/scenarios/notepad_caret/world-1.jsonl"
        ))
        .expect("the recording loads");
        let insert = |flags| Key {
            t: verbatim_world::format::WorldTime(0),
            vk: INSERT,
            scan: 0x52,
            flags,
            injected: false,
            chars: String::new(),
            toggled: None,
            passed: None,
        };
        let before = replay.trace.len();
        replay.key(&insert(1));
        replay.key(&insert(0x81));
        let pressed: Vec<_> = replay.trace[before..]
            .iter()
            .filter_map(|line| line.split_once(" Core takes Pressed"))
            .map(|(_, press)| press.to_owned())
            .collect();
        let at = replay.now.0;
        let key = replay.last_key;
        let press = format!(
            "(Press {{ key: {key:?}, held: None, at: Time({at}), speech: Cancels, modifier: true }}, Refused(Passes))"
        );
        assert_eq!(pressed, [press]);
    }

    #[test]
    fn a_text_lets_caret_keys_be_held_and_a_terminal_all_but_enter() {
        const ENTER: u16 = 13;
        const RIGHT: u16 = 39;
        let permits = |text| [RIGHT, ENTER].map(|vk| permit(text, vk));
        let (defer, hold) = (HoldPermit::Defer, HoldPermit::HoldAndDefer);
        assert_eq!(permits(FocusTextKind::None), [defer, defer]);
        assert_eq!(permits(FocusTextKind::Field), [hold, hold]);
        assert_eq!(permits(FocusTextKind::Terminal), [hold, defer]);
    }
}
