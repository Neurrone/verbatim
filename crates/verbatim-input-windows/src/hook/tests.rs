//! The hook procedure's tests: what each key reports, and in what order.

use std::num::NonZeroU32;
use std::sync::Mutex;

use verbatim_input::{GestureMap, HookRules, HookTable, KeySpeechEffect, KeyUse, SpeechPost};
use verbatim_model::{FocusTextKind, HookForeground, WindowHandle};
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;

use super::*;
use crate::ports::Outlet;
use crate::records::{KeyRecords, KeyRing};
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

/// A hook state with no key down and `effects`, [`window_in_front`] in front.
pub(super) fn hook_state(effects: Effects) -> HookState {
    let typing = typed::Typing::default();
    let mut state = HookState::new(KeyDecider::fresh(), effects, typing, core_restart());
    state.front = window_in_front;
    state
}

/// The two ends of a ring of key records, and the log they are written to.
pub(super) fn recording() -> (KeyRing, KeyRecords, &'static Memory) {
    let core = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    let memory = Box::leak(Box::new(Memory::start(core).unwrap()));
    let (ring, records) = crate::records::ends(memory.recorder).unwrap();
    (ring, records, memory)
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
    let mut state = hook_state((
        Recorded::untyped(&reports),
        in_force(&[]),
        ForegroundView::new().1,
        waiting(),
    ));
    state.front = counted_front;
    assert_eq!(decide(&mut state, letter_x(true), 0), KeyDecision::Pass);
    assert_eq!(described(&reports.lock().unwrap()), Vec::<String>::new());
    assert_eq!(FRONT_READS.with(std::cell::Cell::get), 0, "not translated");

    let mut state = hook_state((
        Recorded::ports(&reports),
        in_force(&[]),
        ForegroundView::new().1,
        waiting(),
    ));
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
    let state = hook_state((
        Recorded::ports(&sink),
        in_force(&map),
        foreground,
        waiting(),
    ));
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
    records: Arc<Mutex<KeyRecords>>,
    memory: &'static Memory,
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
    let (ring, records, memory) = recording();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let ports = KeyPorts::of(Draining {
        records: Arc::new(Mutex::new(records)),
        memory,
        seen: Arc::clone(&seen),
    });
    let (publisher, foreground) = ForegroundView::new();
    publisher.set(Some(in_front()));
    let map = [("kb:escape", KeyUse::Observed)];
    let mut state = hook_state((ports, in_force(&map), foreground, waiting()));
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
    let (ring, mut records, memory) = recording();
    let (stamp, reader) = verbatim_process::guardian::page::StampWriter::private();
    let mut state = hook_state((
        Recorded::ports(&Arc::default()),
        in_force(&[("kb:escape", KeyUse::Swallowed)]),
        ForegroundView::new().1,
        reader,
    ));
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

/// The numpad's Enter is held in a field as Enter is. The hook reads the text a key
/// types for one deferred behind it, and Enter types a carriage return in a terminal.
#[test]
fn enter_is_held_in_a_field_and_typed_in_a_terminal() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let map = [
        ("kb:enter", KeyUse::HeldOnly),
        ("kb:numpadenter", KeyUse::HeldOnly),
    ];
    let (publisher, foreground) = ForegroundView::new();
    publisher.set(Some(in_front()));
    let mut state = hook_state((
        Recorded::ports(&reports),
        in_force(&map),
        foreground,
        waiting(),
    ));
    let enter = |extended| KeyEvent::new(0x0D, extended, true).scanned(0x1C);
    assert_eq!(decide(&mut state, enter(true), 0), KeyDecision::Swallow);
    assert_eq!(decide(&mut state, letter_x(true), 0), KeyDecision::Swallow);
    publisher.set(Some(HookForeground {
        focus_text: FocusTextKind::Terminal,
        ..in_front()
    }));
    let sent = passed_on_info(2);
    assert_eq!(decide(&mut state, letter_x(true), sent), KeyDecision::Pass);
    assert_eq!(decide(&mut state, enter(false), 0), KeyDecision::Pass);
    let mut said = described(&reports.lock().unwrap());
    said.retain(|report| report.starts_with("typed"));
    assert_eq!(said, ["typed x", "typed \r"]);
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

/// A key the end-to-end harness injects, with its stroke's number, is the
/// user's and is held, and its stroke's end is told once, behind it all. The
/// key sent on ([`PASSED_ON_TAG`]) passes, reported to nobody, and nothing
/// waits behind it.
#[test]
fn a_key_passed_on_passes_untouched_and_a_harness_key_is_held() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let (mut state, _publisher) = holding_state(&reports);
    for (pressed, last) in [(true, false), (false, true)] {
        let numbered = usize::try_from(verbatim_input::harness::encode(7, last)).unwrap();
        let event = right_arrow(pressed).injected();
        assert_eq!(decide(&mut state, event, numbered), KeyDecision::Swallow);
    }
    let held = ["held kb:rightarrow #1", "handled 7"];
    assert_eq!(described(&reports.lock().unwrap()), held);
    for (pressed, sent) in [(true, passed_on_info(1)), (false, PASSED_ON_TAG)] {
        let event = right_arrow(pressed);
        assert_eq!(decide(&mut state, event, sent), KeyDecision::Pass);
    }
    assert_eq!(described(&reports.lock().unwrap()), held);
    assert_eq!(decide(&mut state, letter_x(true), 0), KeyDecision::Pass);
}

/// Each lock key passes and is reported by its gesture, whose identifier is parsed on
/// the hook's thread.
#[test]
fn a_lock_key_passed_is_reported_by_its_gesture() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let (mut state, _publisher) = holding_state(&reports);
    for (vk, scan_code, extended) in [(0x14, 0x3A, false), (0x90, 0x45, true), (0x91, 0x46, false)]
    {
        let event = KeyEvent::new(vk, extended, true).scanned(scan_code);
        assert_eq!(decide(&mut state, event, 0), KeyDecision::Pass, "{vk:#x}");
    }
    assert_eq!(
        described(&reports.lock().unwrap()),
        [
            "gesture kb:capslock",
            "gesture kb:numlock",
            "gesture kb:scrolllock"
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
    let (publisher, in_force) = TableInForce::new(table(&[("kb:x", KeyUse::Swallowed)]));
    let mut state = hook_state((
        Recorded::untyped(&Arc::default()),
        in_force,
        ForegroundView::new().1,
        waiting(),
    ));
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
