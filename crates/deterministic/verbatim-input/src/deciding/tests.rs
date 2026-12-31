//! The decision of a key over scripted reads: which it asks, in what order,
//! and what each lets the machine do.

use std::cell::RefCell;

use verbatim_model::stroke::OWN_INPUT_TAG;
use verbatim_model::{FocusTextKind, KeyboardLayout, ModifierKeys};

use super::*;
use crate::extra::{FAULT_TAG, passed_on_info};
use crate::state::Act;
use crate::state::DecisionConfig;
use crate::{GestureMap, HookRules, KeyUse};

const CAPS: u16 = 0x14;
const ENTER: u16 = 0x0D;
const RIGHT: u16 = 0x27;
const F: u16 = 0x46;
const V: u16 = 0x56;

/// Scripted reads, each asked noted; the one `missed` names cannot be had.
struct Script {
    view: Option<HookForeground>,
    alts: AltsDown,
    front: isize,
    composes: bool,
    core: CoreReading,
    missed: Option<&'static str>,
    table: HookTable,
    asked: RefCell<Vec<&'static str>>,
}

impl Script {
    /// The reads with `view`, its window in front, no Alt down, nothing
    /// composing and Core waiting.
    fn of(view: Option<HookForeground>) -> Self {
        Self {
            view,
            alts: AltsDown {
                left: false,
                right: false,
            },
            front: 7,
            composes: false,
            core: CoreReading::Waiting,
            missed: None,
            table: table(),
            asked: RefCell::default(),
        }
    }

    fn read<T>(&self, name: &'static str, value: T) -> Result<T, &'static str> {
        self.asked.borrow_mut().push(name);
        if self.missed == Some(name) {
            Err(name)
        } else {
            Ok(value)
        }
    }
}

impl KeyReads for Script {
    type Missed = &'static str;
    type Table<'a> = &'a HookTable;

    fn table(&self) -> Result<&HookTable, &'static str> {
        self.read("table", &self.table)
    }

    fn now(&self) -> Result<u64, &'static str> {
        self.read("now", 1_000)
    }

    fn view(&self) -> Result<Option<HookForeground>, &'static str> {
        self.read("view", self.view)
    }

    fn alts_down(&self) -> Result<AltsDown, &'static str> {
        self.read("alts", self.alts)
    }

    fn front(&self) -> Result<isize, &'static str> {
        self.read("front", self.front)
    }

    fn composes(&self, _: WindowHandle, _: HookForeground) -> Result<bool, &'static str> {
        self.read("composes", self.composes)
    }

    fn num_lock(&self) -> Result<bool, &'static str> {
        self.read("num lock", false)
    }

    fn core(&self) -> Result<CoreReading, &'static str> {
        self.read("core", self.core)
    }

    fn frequency(&self) -> NonZeroU64 {
        NonZeroU64::new(10).unwrap()
    }
}

/// The first table, of `gestures` in the laptop layout, where Caps Lock is a
/// Verbatim key.
fn laptop(gestures: GestureMap) -> HookTable {
    let config = DecisionConfig {
        keys: ModifierKeys::of_layout(KeyboardLayout::Laptop),
        ..DecisionConfig::of_test()
    };
    HookTable::first(HookRules { config, gestures })
}

/// A table binding Verbatim+V and Alt+F, holding Right Arrow, and Enter in a
/// field.
fn table() -> HookTable {
    laptop(GestureMap::of(&[
        ("kb:v+verbatim", KeyUse::Swallowed),
        ("kb:alt+f", KeyUse::Swallowed),
        ("kb:rightarrow", KeyUse::Held),
        ("kb:enter", KeyUse::HeldOnly),
    ]))
}

/// Core's view of window 7, whose keys may be held, its focus in `text`.
fn view(focus_text: FocusTextKind, desktop_switches: u32) -> HookForeground {
    HookForeground {
        window: WindowHandle::of::<7>(),
        holds_keys: true,
        focus_text,
        keyboard_thread: None,
        desktop_switches,
    }
}

/// The user's transition `vk` decided over `reads`.
fn decide(keys: &mut KeyDecider, vk: u16, pressed: bool, reads: &Script) -> DecidedKey {
    let event = KeyEvent::new(vk, vk == RIGHT, pressed);
    match keys.decide((event, 0), reads) {
        Ok(Decided::Key(decided)) => decided,
        other => panic!("decided by the machine: {other:?}"),
    }
}

/// Each read is asked once at most, in one order, and only where the
/// decision needs it: the Alt keys at a desktop switch, the window in front
/// where the view lets a key be held or one waits, and the composition for
/// Enter in a field.
#[test]
fn each_read_is_asked_in_order_and_only_where_needed() {
    let mut keys = KeyDecider::fresh();
    let plain = ["table", "now", "view", "num lock", "core"];
    let fronted = ["table", "now", "view", "front", "num lock", "core"];
    let field = FocusTextKind::Field;
    for (view, vk, asked) in [
        (None, F, &plain[..]),
        (Some(view(FocusTextKind::None, 0)), F, &plain),
        (Some(view(field, 0)), F, &fronted),
        (Some(view(FocusTextKind::Terminal, 0)), ENTER, &fronted),
        (
            Some(view(field, 1)),
            ENTER,
            &[
                "table", "now", "view", "alts", "front", "composes", "num lock", "core",
            ],
        ),
        // Enter waits, so the window is read though the focus has no text.
        (Some(view(FocusTextKind::None, 1)), F, &fronted),
    ] {
        let reads = Script::of(view);
        let decided = decide(&mut keys, vk, true, &reads);
        assert_eq!(*reads.asked.borrow(), asked, "{view:?} {vk:#x}");
        let held = |name| asked.contains(&name);
        let read = decided.read;
        assert_eq!(
            (
                read.alts_down.is_some(),
                read.composes.is_some(),
                read.window.is_some()
            ),
            (held("alts"), held("composes"), held("front")),
            "{view:?} {vk:#x}"
        );
    }
}

/// A key Verbatim passes on reads nothing and has no number; its place is
/// forgotten, so the next key is not deferred behind it.
#[test]
fn a_key_passed_on_reads_nothing() {
    let mut keys = KeyDecider::fresh();
    let reads = Script::of(Some(view(FocusTextKind::Field, 0)));
    let held = decide(&mut keys, RIGHT, true, &reads);
    assert!(matches!(held.decision.act, Act::Held { place: 1, .. }));
    reads.asked.borrow_mut().clear();
    let event = KeyEvent::new(RIGHT, true, true);
    let sent = keys.decide((event, passed_on_info(1)), &reads);
    assert_eq!(sent, Ok(Decided::PassedOn));
    assert!(reads.asked.borrow().is_empty());
    let after = decide(&mut keys, F, true, &reads);
    assert_eq!(after.told(), KeyDecision::Pass);
    assert_eq!(after.key, KeySeq::new(2));
}

/// A read that could not be had ends the decision there, whichever it is.
#[test]
fn a_missed_read_ends_the_decision() {
    for missed in [
        "now", "view", "alts", "front", "composes", "num lock", "core",
    ] {
        let reads = Script {
            missed: Some(missed),
            ..Script::of(Some(view(FocusTextKind::Field, 1)))
        };
        let event = KeyEvent::new(ENTER, false, true);
        assert_eq!(KeyDecider::fresh().decide((event, 0), &reads), Err(missed));
        assert_eq!(reads.asked.borrow().last(), Some(&missed));
    }
}

/// Enter in a field is held unless an input method or text service
/// composes in the window in front, where it may only be deferred; a caret
/// key is held there all the same; in a terminal Enter is never held; and
/// nothing is where another window, or none, is in front. A focus with no text
/// holds none. Each key that may only be deferred waits behind one held before.
#[test]
fn enter_is_not_held_while_an_input_method_composes() {
    let holds = |text, vk, composes, front| {
        let reads = Script {
            front,
            composes,
            ..Script::of(Some(view(text, 0)))
        };
        let decided = decide(&mut KeyDecider::fresh(), vk, true, &reads);
        matches!(decided.decision.act, Act::Held { .. })
    };
    let (field, terminal) = (FocusTextKind::Field, FocusTextKind::Terminal);
    assert!(holds(field, ENTER, false, 7));
    assert!(!holds(field, ENTER, true, 7));
    assert!(holds(field, RIGHT, true, 7));
    assert!(!holds(terminal, ENTER, false, 7));
    assert!(holds(terminal, RIGHT, false, 7));
    assert!(!holds(field, RIGHT, false, 8));
    assert!(!holds(field, RIGHT, false, 0));

    for (text, vk, composes) in [
        (terminal, ENTER, false),
        (field, ENTER, true),
        (FocusTextKind::None, ENTER, false),
        (FocusTextKind::None, RIGHT, false),
    ] {
        let mut keys = KeyDecider::fresh();
        decide(&mut keys, RIGHT, true, &Script::of(Some(view(field, 0))));
        let reads = Script {
            composes,
            ..Script::of(Some(view(text, 0)))
        };
        let behind = decide(&mut keys, vk, true, &reads).decision.act;
        assert!(
            matches!(behind, Act::Reaches { place: Some(2), .. }),
            "{text:?} {vk:#x}: {behind:?}"
        );
    }
}

/// Where Core's view says that no key may be held, as for a window of higher
/// integrity than Verbatim's, no key is held, nor deferred behind one held before,
/// whose release is still held back with it; and the window in front is not asked for.
#[test]
fn no_key_is_held_where_core_says_none_may_be() {
    let mut keys = KeyDecider::fresh();
    let mut reads = Script::of(Some(view(FocusTextKind::Field, 0)));
    let press = |keys: &mut KeyDecider, reads: &Script, vk| decide(keys, vk, true, reads);
    let held = press(&mut keys, &reads, RIGHT);
    assert!(matches!(held.decision.act, Act::Held { place: 1, .. }));
    let may_hold = reads.view;
    reads.view = may_hold.map(|view| HookForeground {
        holds_keys: false,
        ..view
    });
    reads.asked.borrow_mut().clear();
    let released = decide(&mut keys, RIGHT, false, &reads);
    assert_eq!(released.told(), KeyDecision::Swallow);
    for vk in [F, RIGHT] {
        let passed = press(&mut keys, &reads, vk).decision.act;
        assert!(
            matches!(passed, Act::Reaches { place: None, .. }),
            "{passed:?}"
        );
    }
    assert!(!reads.asked.borrow().contains(&"front"));
    reads.view = may_hold;
    let held = press(&mut keys, &reads, RIGHT);
    assert!(matches!(held.decision.act, Act::Held { place: 2, .. }));
}

/// Alt+F gets a mask where Core's view says that keys may be held, whatever window is in
/// front by now, so that Alt's release opens no menu: it waits behind the mask, unless
/// another window is in front, whose view says nothing of it. Elsewhere there is none.
#[test]
fn a_gesture_is_masked_only_where_cores_view_lets_keys_be_held() {
    const ALT: u16 = 0xA4;
    for (front, holds_keys, released) in [
        (7, true, KeyDecision::Swallow),
        (8, true, KeyDecision::Pass),
        (7, false, KeyDecision::Pass),
    ] {
        let view = HookForeground {
            holds_keys,
            ..view(FocusTextKind::None, 0)
        };
        let reads = Script {
            front,
            ..Script::of(Some(view))
        };
        let mut keys = KeyDecider::fresh();
        let alt = decide(&mut keys, ALT, true, &reads);
        assert_eq!(alt.told(), KeyDecision::Pass);
        let bound = decide(&mut keys, F, true, &reads);
        let Act::Gesture { mask, .. } = bound.decision.act else {
            panic!("Alt+F is bound: {bound:?}");
        };
        assert_eq!(mask, holds_keys.then_some((1, 2)), "in front {front}");
        let up = decide(&mut keys, ALT, false, &reads);
        assert_eq!(up.told(), released, "in front {front}, {holds_keys}");
        if released == KeyDecision::Swallow {
            assert!(matches!(
                up.decision.act,
                Act::Reaches { place: Some(3), .. }
            ));
        }
    }
}

/// The Verbatim modifier down when Core handles a switch away from the
/// user's input desktop gets no release: the first key after the view counts
/// the switch forms no gesture with it. An Alt physically down then stays
/// down, and does.
#[test]
fn a_switch_away_in_the_view_forgets_all_but_the_alts_physically_down() {
    let mut keys = KeyDecider::fresh();
    let before = Script::of(None);
    let caps = decide(&mut keys, CAPS, true, &before);
    assert_eq!(caps.told(), KeyDecision::Swallow);
    let mut switched = Script::of(Some(view(FocusTextKind::None, 1)));
    let typed = decide(&mut keys, V, true, &switched);
    assert_eq!(typed.told(), KeyDecision::Pass);
    switched.alts.left = true;
    switched.view = Some(view(FocusTextKind::None, 2));
    let bound = decide(&mut keys, F, true, &switched);
    assert!(bound.decision.emitted().is_some(), "{bound:?}");
}

/// Core's responsiveness is judged from the stamp and the counter read, by
/// the counter's frequency: the Verbatim modifier is swallowed while Core
/// waits, and passes around it past the Core activity limit.
#[test]
fn cores_responsiveness_is_judged_from_its_reading() {
    let mut keys = KeyDecider::fresh();
    let mut reads = Script::of(None);
    let press = decide(&mut keys, CAPS, true, &reads);
    let act = ActName::Swallowed;
    assert_eq!(press.named(), DecidedAs::Swallow { act });
    reads.core = CoreReading::Busy {
        since: NonZeroU64::new(100).unwrap(),
        counter: 120,
    };
    let press = decide(&mut keys, CAPS, true, &reads);
    let act = ActName::Reaches;
    assert_eq!(press.named(), DecidedAs::Pass { act });
}

/// A press gets the next number and a release the last press's; a key
/// Verbatim sent itself is numbered, and Core is told nothing of it.
#[test]
fn a_press_is_numbered_and_a_release_is_its_presss() {
    let mut keys = KeyDecider::fresh();
    let reads = Script::of(None);
    let numbered = [(F, true), (F, false), (V, true)]
        .map(|(vk, pressed)| decide(&mut keys, vk, pressed, &reads).key.get());
    assert_eq!(numbered, [1, 1, 2]);
    let control = KeyEvent::new(0xA2, false, true).injected();
    let Ok(Decided::Key(own)) = keys.decide((control, OWN_INPUT_TAG), &reads) else {
        panic!("the machine decides it");
    };
    assert_eq!((own.key.get(), own.for_core()), (3, None));
}

/// Windows' fields are read into the transition: the message says whether it is
/// a press, with Alt down or not, and one no documented message or key code is of
/// is no key.
#[test]
fn a_transition_is_read_from_windows_fields() {
    let flags = FLAG_EXTENDED | FLAG_INJECTED;
    let documented = [
        (KEY_DOWN, true),
        (SYSTEM_KEY_DOWN, true),
        (KEY_UP, false),
        (SYSTEM_KEY_UP, false),
    ];
    for (message, pressed) in documented {
        let right = KeyEvent::new(RIGHT, true, pressed).scanned(0x4D).injected();
        assert_eq!(
            Received::of(message as usize, (0x27, 0x4D, flags), 0, true),
            Received::Key(right)
        );
        assert_eq!(
            Received::of(message as usize, (0x1_0027, 0, 0), 0, true),
            Received::Undocumented
        );
    }
    for message in [0, 0x102, usize::MAX] {
        let read = Received::of(message, (0x27, 0x4D, flags), 0, true);
        assert_eq!(read, Received::Undocumented);
    }
}

/// Only a debug build's hook reads the tag of the key it panics at.
#[test]
fn the_fault_tag_is_read_by_a_debug_build_alone() {
    let read = |debug| Received::of(KEY_DOWN as usize, (0x07, 0, 0), FAULT_TAG, debug);
    assert_eq!(read(true), Received::Fault);
    assert_eq!(read(false), Received::Key(KeyEvent::new(0x07, false, true)));
}

/// A key is decided whole by the table in force as it came, whose generation
/// its record names, one replaced while the key is down included.
#[test]
fn a_keys_record_names_the_table_it_was_decided_by() {
    let mut keys = KeyDecider::fresh();
    let mut reads = Script::of(None);
    reads.table = laptop(GestureMap::of(&[("kb:v", KeyUse::Swallowed)]));
    let first = decide(&mut keys, V, true, &reads);
    let second = TableGeneration::FIRST.next();
    reads.table = HookTable {
        generation: second,
        ..laptop(GestureMap::of(&[]))
    };
    let after = [true, false].map(|pressed| decide(&mut keys, V, pressed, &reads));
    assert_eq!(
        [&first, &after[0], &after[1]].map(|key| (key.told(), key.read.table)),
        [
            (KeyDecision::Swallow, TableGeneration::FIRST),
            (KeyDecision::Pass, second),
            (KeyDecision::Pass, second),
        ]
    );
}
