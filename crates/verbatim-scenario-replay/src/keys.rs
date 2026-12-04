//! What the keyboard hook does with each recorded key.

use verbatim_core_rewrite::{Core, Input, Press, probe};
use verbatim_input::{
    DecisionConfig, DecisionMachine, HoldPermit, KeyEvent, KeyInput, KeySource, KeySpeechEffect,
    KeyboardLayout, RaisedGesture, Tables, Verdict,
};
use verbatim_model::peer::Time;
use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
use verbatim_model::{GestureId, KeySeq};
use verbatim_world::Deed;
use verbatim_world::format::Key;

use super::Replay;

/// What the keyboard hook asks of Core. The caret feature fills both in, since
/// Core does not publish them yet.
#[derive(Clone, Copy, Debug)]
pub struct Keyboard {
    /// Whether the focus lets keys be held. Until the caret feature reads it
    /// from Core, every key passes at once.
    pub permit: fn(&Core) -> HoldPermit,
    /// The job a gesture queues, none until Core has its command table. That
    /// table's own type then replaces `probe::Job`.
    pub job: fn(&RaisedGesture) -> Option<probe::Job>,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            permit: |_| HoldPermit::None,
            job: |_| None,
        }
    }
}

/// The hook's decisions, as the product makes them.
pub(crate) fn machine() -> DecisionMachine {
    let show_menu = GestureId::parse("kb:verbatim+v").expect("a gesture");
    let tables = Tables::for_layout(KeyboardLayout::Desktop, show_menu);
    DecisionMachine::new(DecisionConfig::default(), tables.gesture_map())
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
        let decision = self.machine.on_key(KeyInput {
            event,
            now: self.now.0,
            num_lock: false,
            source: KeySource::User,
            permit: (self.keyboard.permit)(&self.driver.core()),
            may_mask: false,
        });
        if event.pressed {
            self.last_key = KeySeq::after(self.last_key);
        }
        match decision.speech {
            Some(KeySpeechEffect::Cancel) => self.cancels.push((self.now, self.last_key)),
            Some(pause @ KeySpeechEffect::TogglePause) => self.stop(pause),
            None => {}
        }
        let stroke = |sequence| Stroke {
            vk: event.vk,
            scan_code: event.scan_code,
            extended: event.extended,
            sequence,
        };
        let verdict = decision.verdict();
        let gesture = decision.emitted().or(decision.observed());
        if event.pressed && (verdict != Verdict::Swallow || gesture.is_some()) {
            let held = match verdict {
                // Its modifiers are down already.
                Verdict::Hold(place) => Some(HeldStroke {
                    stroke: stroke(place),
                    modifiers: Vec::new(),
                }),
                _ => None,
            };
            let press = Press::new(self.last_key, held, Time(self.now.0));
            self.core(Input::Pressed(press, gesture.and_then(self.keyboard.job)));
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
