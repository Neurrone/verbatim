//! The applications and the keyboard, as Windows has them.

use std::collections::VecDeque;
use std::ops::Range;

use verbatim_core_rewrite::{Input, KeySpeech, Press};
use verbatim_model::peer::Time;
use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
use verbatim_model::{KeySeq, Pid};

/// How long a window handles no message before Windows says it is hung.
const HUNG_AFTER: u64 = 5_000_000;

/// How long a held key waits to be sent at most.
const HELD_FOR: u64 = 150_000;

/// A running application.
#[derive(Debug)]
pub(crate) struct App {
    pub(crate) pid: Pid,
    /// Its windows, each on a thread of its own, whose handles no other
    /// application has.
    pub(crate) windows: [u64; 2],
    /// When one of its windows handles no message.
    pub(crate) stalls: (u64, Range<u64>),
    /// Whether it is read through UI Automation, which answers one request of
    /// it at a time, whatever its window.
    pub(crate) uia: bool,
}

impl App {
    /// When `window` handles messages again; `None` if it does at `now`.
    pub(crate) fn busy_until(&self, window: u64, now: Time) -> Option<Time> {
        let (stalled, when) = &self.stalls;
        (*stalled == window && when.contains(&now.0)).then_some(Time(when.end))
    }

    /// Since when Windows says at `now` that `window` is hung.
    pub(crate) fn hung_since(&self, window: u64, now: Time) -> Option<Time> {
        let (stalled, when) = &self.stalls;
        let hung = when.start.saturating_add(HUNG_AFTER)..when.end;
        (*stalled == window && hung.contains(&now.0)).then_some(Time(hung.start))
    }
}

/// A key the hook keeps from the program until Core sends it.
#[derive(Debug)]
struct Kept {
    key: SentTransition,
    /// The held key Core may keep, and until when.
    held: Option<(KeySeq, Time)>,
}

/// The keyboard hook.
#[derive(Debug, Default)]
pub(crate) struct Keyboard {
    last: KeySeq,
    strokes: u32,
    kept: VecDeque<Kept>,
}

impl Keyboard {
    fn stroke(&mut self, vk: u16) -> Stroke {
        self.strokes = self.strokes.saturating_add(1);
        Stroke {
            vk,
            scan_code: 0,
            extended: false,
            sequence: self.strokes,
        }
    }

    /// Holds the press of a key with a command.
    pub(crate) fn press(&mut self, now: Time) -> (KeySeq, Press) {
        self.last = KeySeq::after(self.last);
        let stroke = HeldStroke {
            stroke: self.stroke(40),
            modifiers: Vec::new(),
        };
        self.kept.push_back(Kept {
            key: SentTransition::Held(stroke.clone()),
            held: Some((self.last, Time(now.0.saturating_add(HELD_FOR)))),
        });
        // The simulator gains no rule (Dickson, 2026-12-05): its presses
        // leave speech alone, so that no cut job joins its runs.
        let press = Press::new(self.last, Some(stroke), now, KeySpeech::Untouched, false);
        (self.last, press)
    }

    /// Takes a letter's press or release, which the hook lets through unless
    /// a key is still kept.
    pub(crate) fn types(&mut self, pressed: bool) -> Option<Input> {
        if self.kept.is_empty() {
            return None;
        }
        let stroke = self.stroke(65);
        self.kept.push_back(Kept {
            key: SentTransition::Deferred { stroke, pressed },
            held: None,
        });
        Some(Input::Deferred { stroke, pressed })
    }

    /// The running job passed `key`, with every key ahead of it.
    pub(crate) fn passed(&mut self, key: KeySeq) {
        for kept in &mut self.kept {
            kept.held = kept.held.filter(|(held, _)| *held > key);
        }
    }

    /// The job of `key` ended.
    pub(crate) fn let_go(&mut self, key: KeySeq) {
        for kept in &mut self.kept {
            kept.held = kept.held.filter(|(held, _)| *held != key);
        }
    }

    /// Drops what is kept; whether a key is held.
    pub(crate) fn reset(&mut self) -> bool {
        let mut kept = std::mem::take(&mut self.kept).into_iter();
        kept.any(|kept| kept.held.is_some())
    }

    /// Core sends `keys`; what is wrong with that.
    pub(crate) fn sent(&mut self, keys: &[SentTransition]) -> Option<String> {
        for key in keys {
            let next = self.kept.pop_front().map(|kept| kept.key);
            if next.as_ref() != Some(key) {
                return Some(format!("{key:?} was sent in place of {next:?}"));
            }
        }
        None
    }

    /// The key that should have been sent by `now`.
    pub(crate) fn late(&self, now: Time) -> Option<String> {
        let next = self.kept.front()?;
        let waits = next.held.is_some_and(|(_, until)| now <= until);
        (!waits).then(|| format!("{next:?} is not sent"))
    }
}
