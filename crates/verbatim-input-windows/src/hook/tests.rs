//! The hook procedure's tests: what each key reports, and in what order.

use std::sync::Mutex;

use verbatim_input::{GestureMap, HookRules, HookTable, KeySpeechEffect, KeyUse, SpeechPost};
use verbatim_model::{FocusTextKind, HookForeground, WindowHandle};

use super::*;
use crate::ports::Outlet;
use crate::{PASSED_ON_TAG, ViewPublisher, passed_on_info};

/// Ports that collect each report, in order, and carry out no effect
/// on speech, and whether they take typing.
struct Recorded(Arc<Mutex<Vec<KeyReport>>>, bool);

impl Recorded {
    /// Ports collecting into `reports`, taking typing as the old
    /// reducer's do.
    fn ports(reports: &Arc<Mutex<Vec<KeyReport>>>) -> KeyPorts {
        KeyPorts::of(Self(Arc::clone(reports), true))
    }

    /// Ports collecting into `reports` that take no typing, as Core's.
    fn untyped(reports: &Arc<Mutex<Vec<KeyReport>>>) -> KeyPorts {
        KeyPorts::of(Self(Arc::clone(reports), false))
    }
}

impl Outlet for Recorded {
    fn speech(&mut self, _: KeySpeechEffect, _: KeySeq) -> SpeechPost {
        SpeechPost::Made
    }

    fn decided(&mut self, _: &verbatim_input::DecidedKey) {}

    fn report(&mut self, report: KeyReport) {
        self.0.lock().unwrap().push(report);
    }

    fn records_half_full(&mut self) {}

    fn takes_typing(&self) -> bool {
        self.1
    }
}

std::thread_local! {
    /// How many times this test thread's hook read the window in front
    /// through [`counted_front`].
    static FRONT_READS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The window in front, which a key's translation reads when no view
/// gave it, each read counted.
fn counted_front() -> HWND {
    FRONT_READS.with(|reads| reads.set(reads.get() + 1));
    window_in_front()
}

/// A first table of `uses`, in force.
pub(super) fn in_force(uses: &[(&str, KeyUse)]) -> Arc<TableInForce> {
    TableInForce::new(HookTable::first(HookRules::of_test(GestureMap::of(uses)))).1
}

/// A letter passed to the application is not translated for ports
/// that take no typing, Core's, and they are told nothing of it; the
/// old reducer's ports are told the text it typed.
#[test]
fn a_key_is_translated_only_for_ports_that_take_typing() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let mut state = HookState::new(
        KeyDecider::fresh(),
        (
            Recorded::untyped(&reports),
            in_force(&[]),
            ForegroundView::new().1,
            waiting(),
        ),
        typed::Typing::default(),
        core_restart(),
    );
    state.front = counted_front;
    assert_eq!(decide(&mut state, letter_x(true), 0), KeyDecision::Pass);
    assert_eq!(described(&reports.lock().unwrap()), Vec::<String>::new());
    assert_eq!(FRONT_READS.with(std::cell::Cell::get), 0, "not translated");

    let mut state = HookState::new(
        KeyDecider::fresh(),
        (
            Recorded::ports(&reports),
            in_force(&[]),
            ForegroundView::new().1,
            waiting(),
        ),
        typed::Typing::default(),
        core_restart(),
    );
    state.front = counted_front;
    assert_eq!(decide(&mut state, letter_x(true), 0), KeyDecision::Pass);
    assert_eq!(FRONT_READS.with(std::cell::Cell::get), 1, "translated");
}

/// A hook state observing Escape, holding Right Arrow, whose reports
/// are collected in `reports`, with Core's view of the window in front
/// letting keys be held and the focus having text.
pub(super) fn holding_state(reports: &Arc<Mutex<Vec<KeyReport>>>) -> (HookState, ViewPublisher) {
    let map = [
        ("kb:rightarrow", KeyUse::Held),
        ("kb:escape", KeyUse::Observed),
    ];
    let sink = Arc::clone(reports);
    let (publisher, foreground) = ForegroundView::new();
    publisher.set(Some(in_front()));
    let mut state = HookState::new(
        KeyDecider::fresh(),
        (
            Recorded::ports(&sink),
            in_force(&map),
            foreground,
            waiting(),
        ),
        typed::Typing::default(),
        core_restart(),
    );
    state.front = window_in_front;
    (state, publisher)
}

/// The window the hook's tests have in front: not a real window, so
/// that nothing depends on the desktop the tests run on; Core's view of
/// it ([`in_front`]) names the test thread as its keyboard thread, so
/// its keys are translated with the test thread's own layout.
fn window_in_front() -> HWND {
    HWND(7 as *mut core::ffi::c_void)
}

/// Core's view of [`window_in_front`], whose keys may be held, with
/// the focus in text, typed with the calling thread's layout.
fn in_front() -> HookForeground {
    HookForeground {
        window: WindowHandle::of::<7>(),
        holds_keys: true,
        focus_text: FocusTextKind::Field,
        // SAFETY: no preconditions.
        keyboard_thread: Some(unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }),
        desktop_switches: 0,
    }
}

/// Ports that, at each post to Core, write the key records pushed so far, as
/// Core's shell does as it takes an item of the hook's, and note how many `key`
/// lines its log then holds.
struct Draining {
    records: Arc<Mutex<crate::records::KeyRecords>>,
    memory: &'static verbatim_recording::memory::Memory,
    seen: Arc<Mutex<Vec<usize>>>,
}

impl Draining {
    fn post(&self) {
        self.records.lock().unwrap().drain();
        let keys = self
            .memory
            .written()
            .unwrap()
            .iter()
            .filter(|(kind, _)| *kind == "key")
            .count();
        self.seen.lock().unwrap().push(keys);
    }
}

impl Outlet for Draining {
    /// No item of Core's port.
    fn speech(&mut self, _: KeySpeechEffect, _: KeySeq) -> SpeechPost {
        SpeechPost::Made
    }

    fn decided(&mut self, _: &verbatim_input::DecidedKey) {
        self.post();
    }

    fn report(&mut self, _: KeyReport) {
        self.post();
    }

    fn records_half_full(&mut self) {}

    fn takes_typing(&self) -> bool {
        false
    }
}

/// A key's record is pushed before anything the key posts to Core, so its
/// `key` line comes before Core's `take` of any of its posts.
#[test]
fn a_keys_record_is_pushed_before_its_posts_to_core() {
    let memory = Box::leak(Box::new(
        verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
            pid: std::num::NonZeroU32::MIN,
            generation: std::num::NonZeroU32::MIN,
        })
        .unwrap(),
    ));
    let (ring, records) = crate::records::ends(memory.recorder).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let ports = KeyPorts::of(Draining {
        records: Arc::new(Mutex::new(records)),
        memory,
        seen: Arc::clone(&seen),
    });
    let (publisher, foreground) = ForegroundView::new();
    publisher.set(Some(in_front()));
    let map = [("kb:escape", KeyUse::Observed)];
    let mut state = HookState::new(
        KeyDecider::fresh(),
        (ports, in_force(&map), foreground, waiting()),
        typed::Typing::default(),
        core_restart(),
    );
    state.front = window_in_front;
    state.records = Some(ring);
    let escape = KeyEvent::new(0x1B, false, true).scanned(0x01);
    let raw = crate::records::Raw {
        message: 0x100,
        vk: 0x1B,
        scan: 0x01,
        flags: 0,
        time: 0,
        extra: 0,
    };
    decide_reading(&mut state, escape, 0, Some(raw), &mut HandedToCore::No);
    let seen = seen.lock().unwrap().clone();
    assert!(!seen.is_empty(), "the key posted");
    assert!(
        seen.iter().all(|&keys| keys == 1),
        "the key's line was written before each post: {seen:?}"
    );
}

/// A stamp no Core's thread writes, which reads waiting.
fn waiting() -> StampReader {
    verbatim_process::guardian::page::StampWriter::private().1
}

/// The counter two seconds after now: twice the Core activity limit.
fn two_seconds_on() -> u64 {
    let now = u64::try_from(verbatim_process::clock::counter()).unwrap();
    now + 2 * verbatim_process::clock::frequency().get()
}

/// A bound gesture is raised while Core's thread waits or is in a turn
/// within the Core activity limit, and passes around it once the turn is
/// past the limit; each key's `key` line holds the busy stamp the hook
/// read and the counter it compared it with, none while Core waits.
#[test]
fn a_key_passes_around_a_core_past_its_limit_and_its_line_holds_why() {
    let memory = Box::leak(Box::new(
        verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
            pid: std::num::NonZeroU32::MIN,
            generation: std::num::NonZeroU32::MIN,
        })
        .unwrap(),
    ));
    let (ring, mut records) = crate::records::ends(memory.recorder).unwrap();
    let (stamp, reader) = verbatim_process::guardian::page::StampWriter::private();
    let mut state = HookState::new(
        KeyDecider::fresh(),
        (
            Recorded::ports(&Arc::default()),
            in_force(&[("kb:escape", KeyUse::Swallowed)]),
            ForegroundView::new().1,
            reader,
        ),
        typed::Typing::default(),
        core_restart(),
    );
    state.records = Some(ring);
    let escape = |state: &mut HookState, pressed| {
        let raw = crate::records::Raw {
            message: 0x100,
            vk: 0x1B,
            scan: 0x01,
            flags: if pressed { 0 } else { 0x80 },
            time: 0,
            extra: 0,
        };
        let event = KeyEvent::new(0x1B, false, pressed).scanned(0x01);
        decide_reading(state, event, 0, Some(raw), &mut HandedToCore::No)
    };
    assert_eq!(escape(&mut state, true), KeyDecision::Swallow);
    assert_eq!(escape(&mut state, false), KeyDecision::Swallow);
    stamp.busy();
    let since = reader.read();
    assert_eq!(
        escape(&mut state, true),
        KeyDecision::Swallow,
        "within the limit"
    );
    assert_eq!(escape(&mut state, false), KeyDecision::Swallow);
    state.counter = two_seconds_on;
    assert_eq!(
        escape(&mut state, true),
        KeyDecision::Pass,
        "past the limit"
    );
    assert_eq!(escape(&mut state, false), KeyDecision::Pass);
    records.drain();
    let cores: Vec<CoreReading> = memory
        .written()
        .unwrap()
        .iter()
        .filter(|(kind, _)| *kind == "key")
        .map(|(_, line)| {
            let line: serde_json::Value = serde_json::from_str(line).unwrap();
            serde_json::from_value(line["read"]["core"].clone()).unwrap()
        })
        .collect();
    let verbatim_model::CoreThread::Busy { since } = since else {
        panic!("busy: {since:?}");
    };
    assert_eq!(cores[..2], [CoreReading::Waiting, CoreReading::Waiting]);
    for (core, past) in cores[2..].iter().zip([false, false, true, true]) {
        let CoreReading::Busy {
            since: read,
            counter,
        } = *core
        else {
            panic!("busy: {core:?}");
        };
        assert_eq!(read, since);
        let frequency = verbatim_process::clock::frequency().get();
        assert_eq!(counter > since.get() + frequency, past, "{core:?}");
    }
}

/// The letter X, a key neither held nor observed, pressed or released.
pub(super) fn letter_x(pressed: bool) -> KeyEvent {
    KeyEvent::new(0x58, false, pressed).scanned(0x2D)
}

/// What each report says, for comparing a sequence of them.
fn described(reports: &[KeyReport]) -> Vec<String> {
    reports
        .iter()
        .map(|report| match report {
            KeyReport::Held {
                gesture, stroke, ..
            } => format!("held {} #{}", gesture.gesture, stroke.sequence),
            KeyReport::Deferred { stroke, pressed } => format!(
                "deferred {:#04x} {} #{}",
                stroke.vk,
                if *pressed { "down" } else { "up" },
                stroke.sequence
            ),
            KeyReport::Observed { gesture, .. } => format!("observed {}", gesture.gesture),
            KeyReport::Passed { .. } => "passed".to_owned(),
            KeyReport::Typed { text, .. } => format!("typed {text}"),
            KeyReport::Control { .. } => "control".to_owned(),
            KeyReport::Gesture { gesture, .. } => format!("gesture {}", gesture.gesture),
            KeyReport::Handled(number) => format!("handled {number}"),
            KeyReport::Alt { down } => format!("alt {}", if *down { "down" } else { "up" }),
        })
        .collect()
}

/// Each change of whether either Alt key is down is reported once,
/// before what the key did: the repeat of a key down and the second
/// Alt's press while one is down change nothing; Tab between them
/// reports only its typing.
#[test]
fn alt_is_reported_as_it_goes_down_and_up_and_only_then() {
    const VK_LMENU: u16 = 0xA4;
    const VK_RMENU: u16 = 0xA5;
    let reports = Arc::new(Mutex::new(Vec::new()));
    let (mut state, _publisher) = holding_state(&reports);
    let key = KeyEvent::new;
    for (vk, extended, pressed) in [
        (VK_LMENU, false, true),
        (VK_LMENU, false, true),
        (0x09, false, true),
        (0x09, false, false),
        (VK_RMENU, true, true),
        (VK_LMENU, false, false),
        (VK_RMENU, true, false),
    ] {
        decide(&mut state, key(vk, extended, pressed), 0);
    }
    assert_eq!(
        described(&reports.lock().unwrap()),
        ["alt down", "typed 	", "alt up"]
    );
}

/// An editing chord is passed to the application and reported with its
/// gesture, never held
/// (`docs/parity/text.md`, "Keys outside the caret table").
#[test]
fn an_editing_chord_is_reported_with_its_gesture() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let (mut state, _publisher) = holding_state(&reports);
    let escape = KeyEvent::new(0x1B, false, true).scanned(0x01);
    assert_eq!(decide(&mut state, escape, 0), KeyDecision::Pass);
    // Escape's U+001B ends no word.
    assert_eq!(described(&reports.lock().unwrap()), ["observed kb:escape"]);
}

/// Enter, held only: in a text field it is held and reported as its
/// gesture; in a terminal, or with no text, it passes, reported as the
/// carriage return it types and as no gesture.
#[test]
fn enter_is_held_in_a_field_and_typed_in_a_terminal() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let map = [
        ("kb:enter", KeyUse::HeldOnly),
        ("kb:numpadenter", KeyUse::HeldOnly),
    ];
    let sink = Arc::clone(&reports);
    let (publisher, foreground) = ForegroundView::new();
    publisher.set(Some(in_front()));
    let mut state = HookState::new(
        KeyDecider::fresh(),
        (
            Recorded::ports(&sink),
            in_force(&map),
            foreground,
            waiting(),
        ),
        typed::Typing::default(),
        core_restart(),
    );
    state.front = window_in_front;
    let key = |vk, extended, pressed| KeyEvent::new(vk, extended, pressed).scanned(0x1C);
    let press = |state: &mut HookState, vk, extended| {
        [true, false].map(|pressed| decide(state, key(vk, extended, pressed), 0))
    };
    let (swallow, pass) = (KeyDecision::Swallow, KeyDecision::Pass);
    // Enter and the numpad's Enter, each held in the field.
    assert_eq!(press(&mut state, 0x0D, false), [swallow, swallow]);
    let up = key(0x0D, false, false);
    assert_eq!(decide(&mut state, up, passed_on_info(1)), pass);
    assert_eq!(press(&mut state, 0x0D, true), [swallow, swallow]);
    assert_eq!(decide(&mut state, up, passed_on_info(2)), pass);
    // Shift+Enter, no caret key, passes as the carriage return it types.
    assert_eq!(decide(&mut state, key(0xA0, false, true), 0), pass);
    assert_eq!(press(&mut state, 0x0D, false), [pass, pass]);
    assert_eq!(decide(&mut state, key(0xA0, false, false), 0), pass);
    // In a terminal, or with no text, Enter passes as typed text.
    for focus_text in [FocusTextKind::Terminal, FocusTextKind::None] {
        publisher.set(Some(HookForeground {
            focus_text,
            ..in_front()
        }));
        assert_eq!(press(&mut state, 0x0D, false), [pass, pass]);
    }
    assert_eq!(
        described(&reports.lock().unwrap()),
        [
            "held kb:enter #1",
            "held kb:numpadenter #2",
            "typed \r",
            "typed \r",
            "typed \r"
        ]
    );
    // Control+Enter in the field passes, never held; what it types is
    // read from the keyboard's own modifiers, which the test does not
    // press (`typed`'s tests state its line feed ends the word).
    publisher.set(Some(in_front()));
    let before = reports.lock().unwrap().len();
    assert_eq!(decide(&mut state, key(0xA2, false, true), 0), pass);
    assert_eq!(press(&mut state, 0x0D, false), [pass, pass]);
    assert_eq!(decide(&mut state, key(0xA2, false, false), 0), pass);
    assert!(
        !reports.lock().unwrap()[before..]
            .iter()
            .any(|report| matches!(report, KeyReport::Held { .. })),
        "Control+Enter is not held"
    );
}

/// While Core's view of the window in front says keys may not be held
/// for it, as for a window of higher integrity than Verbatim's, a caret
/// key passes unheld and is reported observed, and no key is deferred
/// behind a key held before the window came to the front, whose
/// release is still held back with it.
#[test]
fn no_key_is_held_where_core_says_none_may_be() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let (mut state, publisher) = holding_state(&reports);
    assert_eq!(
        decide(&mut state, right_arrow(true), 0),
        KeyDecision::Swallow
    );
    publisher.set(Some(HookForeground {
        holds_keys: false,
        ..in_front()
    }));
    assert_eq!(
        decide(&mut state, right_arrow(false), 0),
        KeyDecision::Swallow
    );
    assert_eq!(decide(&mut state, letter_x(true), 0), KeyDecision::Pass);
    assert_eq!(decide(&mut state, right_arrow(true), 0), KeyDecision::Pass);
    assert_eq!(
        described(&reports.lock().unwrap()),
        ["held kb:rightarrow #1", "typed x", "observed kb:rightarrow"]
    );
    // Back at a window where keys may be held, they are held again.
    publisher.set(Some(in_front()));
    assert_eq!(
        decide(&mut state, right_arrow(true), 0),
        KeyDecision::Swallow
    );
}

/// Core's view is applied only to the window it was decided for: while
/// another window is in front, before Core has caught up with it, or
/// before Core has any view, no key is held; nor while the focus has
/// no text.
#[test]
fn no_key_is_held_until_core_has_a_view_of_the_window_in_front() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let (mut state, publisher) = holding_state(&reports);
    publisher.set(Some(HookForeground {
        window: WindowHandle::of::<8>(),
        ..in_front()
    }));
    assert_eq!(decide(&mut state, right_arrow(true), 0), KeyDecision::Pass);
    publisher.set(None);
    assert_eq!(decide(&mut state, right_arrow(true), 0), KeyDecision::Pass);
    publisher.set(Some(HookForeground {
        focus_text: FocusTextKind::None,
        ..in_front()
    }));
    assert_eq!(decide(&mut state, right_arrow(true), 0), KeyDecision::Pass);
    assert_eq!(
        described(&reports.lock().unwrap()),
        [
            "observed kb:rightarrow",
            "observed kb:rightarrow",
            "observed kb:rightarrow"
        ]
    );
    publisher.set(Some(in_front()));
    assert_eq!(
        decide(&mut state, right_arrow(true), 0),
        KeyDecision::Swallow
    );
}

/// The hook thread's restart message, as the thread registers it.
pub(super) fn core_restart() -> crate::CoreRestart {
    crate::CoreRestart::register().expect("the message registers")
}

/// Right Arrow, an extended key, pressed or released.
pub(super) fn right_arrow(pressed: bool) -> KeyEvent {
    KeyEvent::new(0x27, true, pressed).scanned(0x4D)
}

/// A key carrying [`PASSED_ON_TAG`], a held key Verbatim passes on,
/// passes straight through, reported to nobody, though holding is on;
/// a key the end-to-end harness injects, with its stroke number, is the
/// user's and is held, and its stroke's end reported behind it.
#[test]
fn a_key_passed_on_passes_untouched_and_a_harness_key_is_held() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let (mut state, _publisher) = holding_state(&reports);
    assert_eq!(
        decide(&mut state, right_arrow(true), PASSED_ON_TAG),
        KeyDecision::Pass
    );
    assert_eq!(
        decide(&mut state, right_arrow(false), PASSED_ON_TAG),
        KeyDecision::Pass
    );
    assert!(reports.lock().unwrap().is_empty());
    let numbered = usize::try_from(verbatim_input::harness::encode(7, true)).unwrap();
    let injected = |pressed| right_arrow(pressed).injected();
    assert_eq!(decide(&mut state, injected(true), 0), KeyDecision::Swallow);
    assert_eq!(
        decide(&mut state, injected(false), numbered),
        KeyDecision::Swallow
    );
    assert_eq!(
        described(&reports.lock().unwrap()),
        ["held kb:rightarrow #1", "handled 7"]
    );
}

/// Verbatim+Alt+Home in the order the end-to-end agent sends it in one
/// batch (Insert, Alt and Home down, then up in reverse), with Core's
/// view letting keys be held and the focus without text: the gesture
/// is reported, then its mask, the unknown key pressed and released,
/// and Alt's release, which reaches the hook before anything is sent
/// back, is deferred behind the mask. Once the three come back passed
/// on, a second round is the same, its gesture counted as a double
/// press.
#[test]
fn a_gesture_with_alt_down_is_masked_and_alts_release_waits_behind_the_mask() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&reports);
    let (publisher, foreground) = ForegroundView::new();
    publisher.set(Some(HookForeground {
        focus_text: FocusTextKind::None,
        ..in_front()
    }));
    let map = [("kb:verbatim+alt+home", KeyUse::Swallowed)];
    let mut state = HookState::new(
        KeyDecider::fresh(),
        (
            Recorded::ports(&sink),
            in_force(&map),
            foreground,
            waiting(),
        ),
        typed::Typing::default(),
        core_restart(),
    );
    state.front = window_in_front;
    let key = |vk, scan_code, extended, pressed| {
        KeyEvent::new(vk, extended, pressed)
            .scanned(scan_code)
            .injected()
    };
    let insert = |pressed| key(0x2D, 0x52, true, pressed);
    let alt = |pressed| key(0xA4, 0x38, false, pressed);
    let home = |pressed| key(0x24, 0x47, true, pressed);
    let (swallow, pass) = (KeyDecision::Swallow, KeyDecision::Pass);
    for first in [1, 4] {
        let mut decided = Vec::new();
        for (event, extra_info) in [
            (insert(true), 0),
            (alt(true), 0),
            (home(true), 0),
            (home(false), 0),
            (alt(false), 0),
            (insert(false), 0),
            (key(0xFF, 0, false, true), passed_on_info(first)),
            (key(0xFF, 0, false, false), passed_on_info(first + 1)),
            (alt(false), passed_on_info(first + 2)),
        ] {
            decided.push(decide(&mut state, event, extra_info));
        }
        assert_eq!(
            decided,
            [
                swallow, pass, swallow, swallow, swallow, swallow, pass, pass, pass
            ]
        );
    }
    let reports = reports.lock().unwrap();
    assert_eq!(
        described(&reports),
        [
            "alt down",
            "gesture kb:alt+home+verbatim",
            "deferred 0xff down #1",
            "deferred 0xff up #2",
            "alt up",
            "deferred 0xa4 up #3",
            "alt down",
            "gesture kb:alt+home+verbatim",
            "deferred 0xff down #4",
            "deferred 0xff up #5",
            "alt up",
            "deferred 0xa4 up #6",
        ]
    );
}

/// Each verdict is carried out: a held key is swallowed and reported
/// held with its stroke; a deferred one swallowed and reported, after
/// what it typed; a key swallowed for good, the Verbatim modifier's
/// press and release, reports nothing of its own;
/// a key passed goes down the hook chain, with what it did reported;
/// and a lock key passed reports its gesture.
#[test]
fn each_verdict_is_carried_out() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let (mut state, _publisher) = holding_state(&reports);
    let key = |vk, scan_code, extended| KeyEvent::new(vk, extended, true).scanned(scan_code);
    let mut decided = Vec::new();
    for (event, extra_info) in [
        (right_arrow(true), 0),
        (letter_x(true), 0),
        (key(0x2D, 0x52, true), 0),
        (KeyEvent::new(0x2D, true, false).scanned(0x52), 0),
        (key(0x58, 0x2D, false), passed_on_info(2)),
        (key(0x1B, 0x01, false), 0),
        (key(0x72, 0x3D, false), 0),
        (key(0x91, 0x46, false), 0),
    ] {
        decided.push(decide(&mut state, event, extra_info));
    }
    let (swallow, pass) = (KeyDecision::Swallow, KeyDecision::Pass);
    assert_eq!(
        decided,
        [swallow, swallow, swallow, swallow, pass, pass, pass, pass]
    );
    let reports = reports.lock().unwrap();
    let KeyReport::Held { stroke, .. } = reports[0] else {
        panic!("expected Right Arrow held first: {reports:?}");
    };
    assert_eq!(
        stroke,
        Stroke {
            vk: 0x27,
            scan_code: 0x4D,
            extended: true,
            sequence: 1
        }
    );
    assert_eq!(
        described(&reports),
        [
            "held kb:rightarrow #1",
            "typed x",
            "deferred 0x58 down #2",
            "observed kb:escape",
            "passed",
            "gesture kb:scrolllock",
        ]
    );
}

/// A table published while the hook runs decides its next key: the key of a
/// command gained is swallowed and that of one lost passes. Of several, it is
/// the newest.
#[test]
fn a_table_published_decides_the_hooks_next_key() {
    let table =
        |uses: &[(&str, KeyUse)]| HookTable::first(HookRules::of_test(GestureMap::of(uses)));
    let (mut publisher, in_force) = TableInForce::new(table(&[("kb:x", KeyUse::Swallowed)]));
    let mut state = HookState::new(
        KeyDecider::fresh(),
        (
            Recorded::untyped(&Arc::default()),
            in_force,
            ForegroundView::new().1,
            waiting(),
        ),
        typed::Typing::default(),
        core_restart(),
    );
    let mut press = || {
        let decided = decide(&mut state, letter_x(true), 0);
        decide(&mut state, letter_x(false), 0);
        decided
    };
    assert_eq!(press(), KeyDecision::Swallow);
    publisher.set(table(&[]));
    assert_eq!(press(), KeyDecision::Pass);
    publisher.set(table(&[("kb:y", KeyUse::Swallowed)]));
    publisher.set(HookTable {
        generation: publisher.generation().next(),
        ..table(&[("kb:x", KeyUse::Swallowed)])
    });
    assert_eq!(press(), KeyDecision::Swallow);
    assert_eq!(
        publisher.generation(),
        verbatim_input::TableGeneration::FIRST.next()
    );
}

/// A table replaced while a reader holds it is not the reader's to free: it is freed by
/// the next table put in force after the reader lets go, and at once where none holds it.
#[test]
fn a_replaced_table_is_freed_by_its_publisher_alone() {
    let table = || HookTable::first(HookRules::of_test(GestureMap::of(&[])));
    let (mut publisher, in_force) = TableInForce::new(table());
    let held = in_force.get();
    let first = Arc::downgrade(&held);
    publisher.set(table());
    let second = Arc::downgrade(&in_force.get());
    publisher.set(table());
    assert!(second.upgrade().is_none(), "no reader held it");
    drop(held);
    assert!(first.upgrade().is_some(), "its reader freed it");
    publisher.set(table());
    assert!(first.upgrade().is_none(), "the publisher keeps it");
}
