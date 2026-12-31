//! What Verbatim's keyboard hook relies on: which keys Windows gives it, what
//! becomes of those it swallows, and what it can read as it is given one.

use std::io::{BufRead as _, BufReader, Write as _};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use verbatim_agent::low::{LOW, LowTest};
use verbatim_input::state::Verdict;
use verbatim_input::{FromHook, KeyUse};
use verbatim_live::core_shell::acts;
use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
use verbatim_model::{FocusTextKind, GestureId, HookForeground, WindowHandle};
use verbatim_recording::recorder::unrecorded;
use verbatim_win32::integrity::own_integrity;
use verbatim_win32::keyboard::{KeyInput, send};
use verbatim_windows_calls::api::Injected;
use verbatim_windows_calls::api::others::ShellApi as _;

use super::hooks::{
    A, B, DOWN, END, EXTENDED, F13, F14, F15, Given, INJECTED, INSERT, Key, Keyboard, LEFT_ALT,
    LEFT_CONTROL, LEFT_SHIFT, NUM_LOCK, OwnHook, RIGHT, UP, V, VerbatimHook, assert_in_front,
};
use crate::common::{KeyMoved, OwnWindow, WAIT, bring_to_front};

/// `VK_SHIFT`, as a window is given either Shift.
const SHIFT: usize = 0x10;
/// `VK_CONTROL`, as a window is given either Control.
const CONTROL: usize = 0x11;

/// What a window is given of `keys`.
fn moved(keys: &[KeyInput]) -> Vec<KeyMoved> {
    keys.iter()
        .map(|key| {
            let vk = match usize::from(key.vk) {
                0xA0 => SHIFT,
                0xA2 => CONTROL,
                other => other,
            };
            if key.up {
                KeyMoved::Released(vk)
            } else {
                KeyMoved::Pressed(vk)
            }
        })
        .collect()
}

/// Core's view of `window` in front, a text field whose caret keys are held
/// when `holds_keys`, after `desktop_switches` switches of the desktop.
fn view(window: WindowHandle, holds_keys: bool, desktop_switches: u32) -> HookForeground {
    HookForeground {
        window,
        holds_keys,
        focus_text: FocusTextKind::Field,
        keyboard_thread: None,
        desktop_switches,
    }
}

/// A burst of keys, each with extra information of its own, is given to the
/// hook once each, in order and as sent; the window in front is given all but
/// those of the gesture the hook swallows, Insert and V.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn each_key_is_given_once_and_a_swallowed_one_goes_no_further() {
    let keyboard = Keyboard::take();
    let own = OwnWindow::show_in_front();
    let mut hook = VerbatimHook::start(&[("kb:verbatim+v", KeyUse::Swallowed)]);
    let mut keys = vec![
        A.press(),
        A.release(),
        INSERT.press(),
        V.press(),
        V.release(),
        INSERT.release(),
        RIGHT.press(),
        RIGHT.release(),
        LEFT_SHIFT.press(),
        B.press(),
        B.release(),
        LEFT_SHIFT.release(),
    ];
    for (at, key) in (0x1000..).zip(&mut keys) {
        key.extra = at;
    }
    keyboard.send(own.window(), &keys);
    let passed: Vec<KeyInput> = keys
        .iter()
        .copied()
        .filter(|key| ![INSERT.0, V.0].contains(&key.vk))
        .collect();
    assert_eq!(own.keys(passed.len()), moved(&passed));
    // Once the window has the last key, the hook has been given every one.
    let given: Vec<[u64; 5]> = hook
        .given()
        .iter()
        .map(|key| ["message", "vk", "scan", "flags", "extra"].map(|name| key.number(name)))
        .collect();
    let sent: Vec<[u64; 5]> = keys
        .iter()
        .map(|key| {
            let extended = if key.extended { EXTENDED } else { 0 };
            let (message, up) = if key.up { (0x101, UP) } else { (0x100, 0) };
            [
                message,
                key.vk.into(),
                key.scan.into(),
                INJECTED | extended | up,
                key.extra as u64,
            ]
        })
        .collect();
    assert_eq!(given, sent);
}

/// As a hook is given a key, `GetAsyncKeyState` has every earlier key as it
/// was left, in the same burst too, but the one being given not yet, and never
/// one that was swallowed; Verbatim's reading of the Alt keys and of Num Lock
/// follows them. The hook that reads here is installed after Verbatim's, so it
/// is given each key first.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn key_states_in_the_hook_count_each_earlier_key_and_no_swallowed_one() {
    let keyboard = Keyboard::take();
    let own = OwnWindow::show_in_front();
    let mut hook = VerbatimHook::start(&[]);
    let (tell, told) = mpsc::channel();
    let watched = OwnHook::start(Box::new(move |_| {
        // The test may have ended.
        let _ = tell.send([LEFT_SHIFT, F13, INSERT].map(Key::is_down));
        false
    }));
    // Insert is the Verbatim key, which the hook swallows.
    let keys = [
        INSERT.press(),
        LEFT_SHIFT.press(),
        F13.press(),
        F13.release(),
        LEFT_SHIFT.release(),
        INSERT.release(),
        F14.press(),
        F14.release(),
    ];
    keyboard.send(own.window(), &keys);
    let states = keys.map(|_| told.recv_timeout(WAIT).expect("the hook is given a key"));
    let [shift, f13] = [[true, false, false], [true, true, false]];
    let none = [false; 3];
    assert_eq!(states, [none, none, shift, f13, shift, none, none, none]);
    watched.remove().expect("removed");
    let _ = hook.given_until(F14.release());

    let window = own.window();
    let mut alts = |keys: &[KeyInput], switches| {
        keyboard.send(window, keys);
        let last = *keys.last().expect("a key");
        let _ = hook.given_until(last);
        // The hook reads the Alt keys at its first key after a switch.
        hook.view.set(Some(view(window, false, switches)));
        keyboard.send(window, &[F13.press(), F13.release()]);
        hook.given_until(F13.release())[0].0["read"]["alts_down"].clone()
    };
    assert_eq!(
        alts(&[LEFT_ALT.press()], 1),
        json!({"left": true, "right": false})
    );
    assert_eq!(
        alts(&[LEFT_ALT.release()], 2),
        json!({"left": false, "right": false})
    );

    let toggled = [
        NUM_LOCK.press(),
        NUM_LOCK.release(),
        F14.press(),
        F14.release(),
    ];
    keyboard.send(window, &[toggled, toggled].concat());
    let mut given = Vec::new();
    while given.len() < 2 * toggled.len() {
        given.extend(hook.given_until(F14.release()));
    }
    let num_lock: Vec<bool> = given
        .iter()
        .map(|key| key.0["read"]["num_lock"].as_bool().expect("read"))
        .collect();
    let before = num_lock[0];
    let after = !before;
    assert_eq!(
        num_lock,
        [before, after, after, after, after, before, before, before]
    );
}

/// A Down Arrow held back with Control down, and the keys deferred behind it,
/// sent again by Core's shell: each passes the hook once, one after another,
/// the window is given them in the order pressed, and Windows has no key down
/// once they have gone.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_held_key_sent_again_passes_once_and_leaves_the_key_states_right() {
    let keyboard = Keyboard::take();
    let own = OwnWindow::show_in_front();
    let gesture = "kb:control+downarrow";
    let mut hook = VerbatimHook::start(&[(gesture, KeyUse::Held)]);
    hook.view.set(Some(view(own.window(), true, 0)));
    let keys = [
        LEFT_CONTROL.press(),
        DOWN.press(),
        DOWN.release(),
        LEFT_CONTROL.release(),
        END.press(),
        END.release(),
    ];
    keyboard.send(own.window(), &keys);
    let _ = hook.given_until(END.release());
    assert_eq!(own.keys(1), moved(&keys[..1]));
    assert!(LEFT_CONTROL.is_down() && !DOWN.is_down() && !END.is_down());

    let gesture = GestureId::parse(gesture).expect("a gesture");
    let mut unsent = Vec::new();
    while unsent.len() < 4 {
        let FromHook::Key(key) = hook.told() else {
            panic!("the hook tells Core of keys alone");
        };
        let event = key.event();
        let stroke = |sequence| Stroke {
            vk: event.vk,
            scan_code: event.scan_code,
            extended: event.extended,
            sequence,
        };
        match key.decision().verdict() {
            Verdict::Hold(place) => {
                unsent.push(SentTransition::Held(HeldStroke::of(
                    &gesture,
                    stroke(place),
                )));
            }
            Verdict::Defer(place) => unsent.push(SentTransition::Deferred {
                stroke: stroke(place),
                pressed: event.pressed,
            }),
            // The Control passed at once.
            Verdict::Pass | Verdict::Swallow => assert_eq!(event.vk, LEFT_CONTROL.0),
        }
    }
    assert_in_front(own.window());
    let sent = acts(unrecorded()).send_keys(&unsent).expect("a live call");
    assert_eq!(sent, Injected::All(5));
    assert_eq!(own.keys(5), moved(&keys[1..]));
    let given = hook.given();
    assert!(
        given.len() == 5
            && given.iter().zip(&keys[1..]).all(|(given, key)| {
                given.is(*key) && given.0["decision"]["decision"] == "passed on"
            }),
        "{given:#?}"
    );
    for key in [LEFT_CONTROL, DOWN, END] {
        assert!(!key.is_down(), "{key:?}");
    }
}

/// How long the slow procedure takes: past the longest Windows waits for one,
/// 1 second.
const PAST_THE_LIMIT: Duration = Duration::from_millis(1_300);

#[expect(
    clippy::disallowed_methods,
    reason = "a procedure past Windows' limit is what is tested"
)]
fn be_slow() {
    std::thread::sleep(PAST_THE_LIMIT);
}

/// A hook's procedure that takes longer than Windows waits loses the key it was
/// given, which goes on to the window though the procedure would swallow it.
/// The hook stays: it is given the next key, whose swallowing counts, and
/// Windows removes it when asked.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_procedure_past_the_time_limit_loses_that_key_alone() {
    let keyboard = Keyboard::take();
    let own = OwnWindow::show_in_front();
    let (tell, told) = mpsc::channel();
    let hook = OwnHook::start(Box::new(move |key| {
        let slow = key.vk == F13.0 && !key.up;
        if slow {
            be_slow();
        }
        // The test may have ended.
        let _ = tell.send((key.vk, key.up));
        slow || key.vk == F14.0
    }));
    let started = Instant::now();
    keyboard.send(own.window(), &[F13.press()]);
    assert_eq!(own.keys(1), moved(&[F13.press()]));
    let waited = started.elapsed();
    assert!(waited < PAST_THE_LIMIT, "given after {waited:?}");
    println!("Windows gave the window the key after {waited:?}");
    let given = || told.recv_timeout(WAIT).expect("the hook is given a key");
    assert_eq!(given(), (F13.0, false));
    keyboard.send(
        own.window(),
        &[
            F14.press(),
            F14.release(),
            F13.release(),
            F15.press(),
            F15.release(),
        ],
    );
    let next = [
        (F14.0, false),
        (F14.0, true),
        (F13.0, true),
        (F15.0, false),
        (F15.0, true),
    ];
    assert_eq!(next.map(|_| given()), next);
    assert_eq!(
        own.keys(3),
        moved(&[F13.release(), F15.press(), F15.release()])
    );
    hook.remove().expect("Windows still has the hook");
}

/// The environment variable by which the test below knows it is the helper.
const HELPER: &str = "VERBATIM_MATRIX_LOW_HOOK";

/// Starts a line of the helper's own among those of the test harness.
const MARK: &str = "helper: ";

/// Verbatim's hook in a process of lower integrity than the window in front's,
/// as Verbatim's is while an elevated program's window is. There the hook is
/// given no key, neither a press nor the release of a key pressed before, and
/// `GetAsyncKeyState` says that a key held down is up. `SendInput` says it sent
/// keys that nobody is given, not even the hook. Back at a window of its own
/// level the hook is given keys again, and nothing tells it of those it missed.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn with_a_window_of_higher_integrity_in_front_the_hook_is_given_nothing() {
    if std::env::var_os(HELPER).is_some() {
        helper();
        return;
    }
    let keyboard = Keyboard::take();
    let own = OwnWindow::show_in_front();
    let mut helper = Helper::start();
    let below = helper.window;

    bring_to_front(below);
    keyboard.send(below, &[F13.press()]);
    let given = helper.given_until(F13.press());
    assert_eq!(given.len(), 1, "{given:?}");
    assert_eq!(helper.ask("down"), true);

    bring_to_front(own.window());
    assert!(F13.is_down());
    assert_eq!(helper.ask("down"), false, "a key held is told as up");
    let above = [F13.release(), F14.press(), F14.release()];
    keyboard.send(own.window(), &above);
    assert_eq!(own.keys(3), moved(&above));
    assert_in_front(own.window());
    assert_eq!(helper.ask("send"), "All(2)");
    // Had the window been given the helper's keys, they would come first.
    let marker = [A.press(), A.release()];
    keyboard.send(own.window(), &marker);
    assert_eq!(own.keys(2), moved(&marker));

    bring_to_front(below);
    let back = [B.press(), B.release()];
    keyboard.send(below, &back);
    let given = helper.given_until(B.release());
    assert!(
        given.len() == 2 && given.iter().zip(back).all(|(given, key)| given.is(key)),
        "{given:?}"
    );
    assert_eq!(helper.ask("down"), false);
}

/// The test above in its child at Low integrity: installs Verbatim's hook,
/// shows a window, and answers each line it reads with one, until none is left.
fn helper() {
    let say = |line: &str| {
        let mut output = std::io::stdout();
        writeln!(output, "\n{MARK}{line}")
            .and_then(|()| output.flush())
            .expect("the test reads");
    };
    assert_eq!(own_integrity(), Some(LOW), "the helper's integrity");
    let mut hook = VerbatimHook::start(&[]);
    let own = OwnWindow::show();
    say(&isize::from(own.window()).to_string());
    for line in std::io::stdin().lines() {
        let line = line.expect("the test's line");
        let answer = match line.as_str() {
            "down" => json!(F13.is_down()),
            "send" => json!(format!("{:?}", send(&[F15.press(), F15.release()]))),
            "given" => hook.given().into_iter().map(|key| key.0).collect(),
            other => panic!("no such line: {other}"),
        };
        say(&answer.to_string());
    }
}

/// The helper as its parent has it.
struct Helper {
    asks: std::io::PipeWriter,
    lines: mpsc::Receiver<String>,
    window: WindowHandle,
    _process: LowTest,
}

impl Helper {
    fn start() -> Self {
        let (reads, asks) = std::io::pipe().expect("a pipe");
        let (answers, writes) = std::io::pipe().expect("a pipe");
        let process = LowTest::start(
            "system::keyboard_hook::with_a_window_of_higher_integrity_in_front_the_hook_is_given_nothing",
            (HELPER, "1"),
            Some((reads, writes)),
        );
        let (tell, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(answers).lines().map_while(Result::ok) {
                match line.strip_prefix(MARK) {
                    Some(line) => {
                        // The test may have ended.
                        let _ = tell.send(line.to_owned());
                    }
                    None => println!("the helper's harness: {line}"),
                }
            }
        });
        let window: isize = lines
            .recv_timeout(WAIT)
            .expect("the helper's window")
            .parse()
            .expect("a handle");
        Self {
            asks,
            lines,
            window: WindowHandle::new(window).expect("a window"),
            _process: process,
        }
    }

    /// The helper's answer to `line`.
    fn ask(&mut self, line: &str) -> Value {
        writeln!(self.asks, "{line}").expect("the helper reads");
        let answer = self.lines.recv_timeout(WAIT).expect("the helper answers");
        serde_json::from_str(&answer).expect("an answer")
    }

    /// The keys its hook was given since the last call, once `last` is among
    /// them.
    fn given_until(&mut self, last: KeyInput) -> Vec<Given> {
        let started = Instant::now();
        let mut given: Vec<Given> = Vec::new();
        while !given.iter().any(|key| key.is(last)) {
            assert!(
                started.elapsed() < WAIT,
                "its hook is not given {last:?}, only {given:?}"
            );
            let Value::Array(new) = self.ask("given") else {
                panic!("a list of keys");
            };
            given.extend(new.into_iter().map(Given));
        }
        given
    }
}
