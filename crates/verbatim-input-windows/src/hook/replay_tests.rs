//! The hook against the replay's stand-in of it: each key the procedure
//! decides, read back from its `key` line and decided again, does the same,
//! and gives Core the same, whatever the decision read.

use std::sync::Mutex;

use verbatim_input::{
    GestureMap, HookTable, HookedKey, KeySpeechEffect, KeyUse, SpeechPost, ToldSpeech,
};
use verbatim_model::{FocusTextKind, WindowHandle};
use verbatim_recording::memory::Memory;
use verbatim_scenario_replay::keys::Keys;
use verbatim_scenario_replay::tables::Uses;
use windows::Win32::UI::WindowsAndMessaging::{KBDLLHOOKSTRUCT_FLAGS, LLKHF_UP};

use super::tests::core_restart;
use super::*;
use crate::ports::Outlet;

/// Ports that keep what Core is given of each key, and say this of each post to
/// speech.
struct Told(Arc<Mutex<Vec<HookedKey>>>, SpeechPost);

impl Outlet for Told {
    fn speech(&mut self, _: KeySpeechEffect, _: KeySeq) -> SpeechPost {
        self.1
    }

    fn decided(&mut self, decided: &verbatim_input::DecidedKey) {
        self.0.lock().unwrap().extend(decided.for_core());
    }

    fn report(&mut self, _: KeyReport) {}

    fn records_half_full(&mut self) {}

    fn takes_typing(&self) -> bool {
        false
    }
}

const F: u16 = 0x46;
const ENTER: u16 = 0x0D;
const ESCAPE: u16 = 0x1B;

/// The gestures of both hooks: Alt+F and Escape bound, Enter held in a field.
fn table() -> HookTable {
    HookTable::first(GestureMap::of(&[
        ("kb:alt+f", KeyUse::Swallowed),
        ("kb:escape", KeyUse::Swallowed),
        ("kb:enter", KeyUse::HeldOnly),
    ]))
}

fn keys() -> KeyDecider {
    KeyDecider::new(verbatim_input::DecisionConfig::default())
}

/// Core's view of the window in front, a field where keys may be held.
fn field(desktop_switches: u32) -> HookForeground {
    HookForeground {
        window: WindowHandle::of::<7>(),
        holds_keys: true,
        focus_text: FocusTextKind::Field,
        keyboard_thread: None,
        desktop_switches,
    }
}

/// The hook on this thread, recording, and the replay's.
struct Both {
    publisher: crate::ViewPublisher,
    records: crate::records::KeyRecords,
    memory: &'static Memory,
    /// How many of the log's lines were read back.
    read: usize,
    told: Arc<Mutex<Vec<HookedKey>>>,
    replayed: Keys,
}

impl Both {
    fn start(set: impl FnOnce(&mut HookState)) -> Self {
        Self::posting(SpeechPost::Made, set)
    }

    /// As [`start`](Self::start), each post to speech having come to `post`.
    fn posting(post: SpeechPost, set: impl FnOnce(&mut HookState)) -> Self {
        let memory = Box::leak(Box::new(
            Memory::start(verbatim_recording::ids::LogId::Core {
                pid: std::num::NonZeroU32::MIN,
                generation: std::num::NonZeroU32::MIN,
            })
            .unwrap(),
        ));
        let (ring, records) = crate::records::ends(memory.recorder).unwrap();
        let told = Arc::new(Mutex::new(Vec::new()));
        let (publisher, view) = ForegroundView::new();
        let ports = KeyPorts::of(Told(Arc::clone(&told), post));
        let stamp = verbatim_process::guardian::page::StampWriter::private().1;
        let mut state = HookState::new(
            keys(),
            (ports, TableInForce::new(table()).1, view, stamp),
            typed::Typing::default(),
            core_restart(),
        );
        state.front = || HWND(7 as *mut core::ffi::c_void);
        state.records = Some(ring);
        set(&mut state);
        HOOK_STATE.with(|hooked| *hooked.borrow_mut() = Some(state));
        Self {
            publisher,
            records,
            memory,
            read: 0,
            told,
            replayed: Keys::over(
                keys(),
                (table(), Uses::new()),
                (verbatim_process::clock::frequency(), cfg!(debug_assertions)),
            ),
        }
    }

    /// The user's transition of `vk`.
    fn key(&mut self, vk: u16, pressed: bool) -> (KeyDecision, Result<(), String>) {
        if pressed {
            self.given(WM_KEYDOWN, vk, KBDLLHOOKSTRUCT_FLAGS(0), 0)
        } else {
            self.given(WM_KEYUP, vk, LLKHF_UP, 0)
        }
    }

    /// One transition, given to the procedure as Windows gives it, then
    /// decided again from its line: what the procedure did, with what the
    /// replay says of it.
    fn given(
        &mut self,
        message: u32,
        vk: u16,
        flags: KBDLLHOOKSTRUCT_FLAGS,
        extra: usize,
    ) -> (KeyDecision, Result<(), String>) {
        let kbd = KBDLLHOOKSTRUCT {
            vkCode: u32::from(vk),
            scanCode: 1,
            flags,
            time: 0,
            dwExtraInfo: extra,
        };
        let decided = transition(WPARAM(message as usize), &kbd);
        self.records.drain();
        let lines = self.memory.written().unwrap();
        let [(_, line)] = &lines[self.read..] else {
            panic!("one line a key: {lines:?}");
        };
        self.read = lines.len();
        let same = self.replayed.decide(&serde_json::from_str(line).unwrap());
        let same = same.and_then(|()| {
            let told = self.told.lock().unwrap().pop();
            let again = self.replayed.take();
            if again == told {
                Ok(())
            } else {
                Err(format!("Core was told {told:?}, replayed {again:?}"))
            }
        });
        (decided, same)
    }
}

/// An Alt physically down at a desktop switch, which only the keyboard's
/// own state tells, makes Alt+F a gesture in the replay as live.
#[test]
fn an_alt_down_at_a_desktop_switch_is_replayed() {
    let mut both = Both::start(|state| {
        state.alts = || AltsDown {
            left: true,
            right: false,
        };
    });
    both.publisher.set(Some(field(1)));
    assert_eq!(both.key(F, true), (KeyDecision::Swallow, Ok(())));
}

/// Enter in a field where an input method composes is not held, in the
/// replay as live.
#[test]
fn an_input_methods_composition_is_replayed() {
    let mut both = Both::start(|state| state.composes = |_, _, _| true);
    both.publisher.set(Some(field(0)));
    assert_eq!(both.key(ENTER, true), (KeyDecision::Pass, Ok(())));
}

/// What Core is given of a key holds the time the machine decided it by, in
/// the replay as live.
#[test]
fn a_keys_time_is_replayed() {
    let mut both = Both::start(|_| {});
    assert_eq!(both.key(ESCAPE, true), (KeyDecision::Swallow, Ok(())));
    assert_eq!(both.key(ESCAPE, false), (KeyDecision::Swallow, Ok(())));
}

/// A transition of a message Windows does not document is not decided, in
/// the replay as live, whatever its extra information says.
#[test]
fn a_transition_never_decided_is_replayed() {
    let mut both = Both::start(|_| {});
    for extra in [0, crate::passed_on_info(1)] {
        let (none, flags) = (0, KBDLLHOOKSTRUCT_FLAGS(0));
        assert_eq!(
            both.given(none, F, flags, extra),
            (KeyDecision::Pass, Ok(()))
        );
    }
}

/// A key's line says what the key had the hook tell speech and what became of
/// that post, whichever it was; and each replays.
#[test]
fn a_keys_line_says_what_became_of_its_post_to_speech() {
    const LEFT_SHIFT: u16 = 0xA0;
    let posts = [
        SpeechPost::Made,
        SpeechPost::Refused { os_error: Some(8) },
        SpeechPost::KeptBack,
        SpeechPost::Gone,
    ];
    for post in posts {
        let mut both = Both::posting(post, |_| {});
        let mut told = |vk, pressed| {
            assert_eq!(both.key(vk, pressed).1, Ok(()), "{post:?}");
            let lines = both.memory.written().unwrap();
            let line: serde_json::Value = serde_json::from_str(&lines[both.read - 1].1).unwrap();
            serde_json::from_value::<Option<ToldSpeech>>(line["speech"].clone()).unwrap()
        };
        let of = |effect| Some(ToldSpeech { effect, post });
        assert_eq!(told(ESCAPE, true), of(KeySpeechEffect::Cancel));
        assert_eq!(told(ESCAPE, false), None);
        assert_eq!(told(LEFT_SHIFT, true), of(KeySpeechEffect::TogglePause));
    }
}
