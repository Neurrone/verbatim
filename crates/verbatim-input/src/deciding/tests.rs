//! The decision of a key over scripted reads: which it asks, in what order,
//! and what each lets the machine do.

use std::cell::RefCell;

use verbatim_model::{CaretKey, CaretMotion, FocusTextKind, GestureId};

use super::*;
use crate::extra::{OWN_INPUT_TAG, passed_on_info};
use crate::state::Act;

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

/// A decider binding Verbatim+V and Alt+F, holding Right Arrow, and Enter
/// in a field.
fn decider() -> KeyDecider {
    let id = |name| GestureId::parse(name).unwrap();
    let key = |motion| CaretKey {
        motion,
        select: false,
    };
    let map = GestureMap::new([id("kb:v+verbatim"), id("kb:alt+f")])
        .with_held([(id("kb:rightarrow"), key(CaretMotion::NextCharacter))])
        .with_held_only([(id("kb:enter"), key(CaretMotion::NewLine))]);
    KeyDecider::new(DecisionConfig::default(), map)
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
    let mut keys = decider();
    let plain = ["now", "view", "num lock", "core"];
    let fronted = ["now", "view", "front", "num lock", "core"];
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
                "now", "view", "alts", "front", "composes", "num lock", "core",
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
    let mut keys = decider();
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
        assert_eq!(decider().decide((event, 0), &reads), Err(missed));
        assert_eq!(reads.asked.borrow().last(), Some(&missed));
    }
}

/// Enter in a field is held unless an input method or text service
/// composes in the window in front, where it may only be deferred; a caret
/// key is held there all the same; in a terminal Enter is never held; and
/// nothing is where another window, or none, is in front.
#[test]
fn enter_is_not_held_while_an_input_method_composes() {
    let holds = |text, vk, composes, front| {
        let reads = Script {
            front,
            composes,
            ..Script::of(Some(view(text, 0)))
        };
        let decided = decide(&mut decider(), vk, true, &reads);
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
}

/// The Verbatim modifier down when Core handles a switch away from the
/// user's input desktop gets no release: the first key after the view counts
/// the switch forms no gesture with it. An Alt physically down then stays
/// down, and does.
#[test]
fn a_switch_away_in_the_view_forgets_all_but_the_alts_physically_down() {
    let mut keys = decider();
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
    let mut keys = decider();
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
    let mut keys = decider();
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

/// Windows' fields are read into the transition, a key code no documented
/// code is into none.
#[test]
fn a_transition_is_read_from_windows_fields() {
    let read = KeyEvent::hooked(0x27, 0x4D, FLAG_EXTENDED | FLAG_INJECTED | FLAG_UP, false);
    let right = KeyEvent::new(RIGHT, true, false).scanned(0x4D).injected();
    assert_eq!(read, Some(right));
    assert_eq!(KeyEvent::hooked(0x1_0027, 0, 0, true), None);
}
