//! What the keyboard hook's tests share: Verbatim's own hook, a hook of the
//! test's own, and the desktop's keyboard, sent keys only while the test's
//! window is in front and left as it was found.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::sync::{MutexGuard, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;
use verbatim_agent::desktop::{foreground_info, programs_with_windows};
use verbatim_input::{FromHook, GestureMap, HookRules, HookTable, KeySpeechEffect, KeyUse};
use verbatim_input_windows::{
    ForegroundView, InputHook, KeyPorts, KeyRecords, OWN_INPUT_TAG, RecordsHalfFull, TableInForce,
    ViewPublisher,
};
use verbatim_model::{KeySeq, WindowHandle};
use verbatim_pipes::port_queue::{PortQueue, Received, port_queue};
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::Stamped;
use verbatim_win32::busy_stamp::StampWriter;
use verbatim_win32::keyboard::{KeyInput, is_down, send};
use verbatim_windows_calls::api::Injected;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG,
    PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_QUIT,
};

use crate::common::{WAIT, turn};

/// A key a test sends: its virtual-key code, its scan code and whether it is
/// an extended key.
#[derive(Clone, Copy, Debug)]
pub struct Key(pub u16, u16, bool);

pub const A: Key = Key(0x41, 0x1E, false);
pub const B: Key = Key(0x42, 0x30, false);
pub const V: Key = Key(0x56, 0x2F, false);
pub const INSERT: Key = Key(0x2D, 0x52, true);
pub const RIGHT: Key = Key(0x27, 0x4D, true);
pub const DOWN: Key = Key(0x28, 0x50, true);
pub const END: Key = Key(0x23, 0x4F, true);
pub const LEFT_SHIFT: Key = Key(0xA0, 0x2A, false);
pub const LEFT_CONTROL: Key = Key(0xA2, 0x1D, false);
pub const LEFT_ALT: Key = Key(0xA4, 0x38, false);
pub const NUM_LOCK: Key = Key(0x90, 0x45, true);
/// Keys no keyboard sold today has and nothing in Windows acts on.
pub const F13: Key = Key(0x7C, 0x64, false);
pub const F14: Key = Key(0x7D, 0x65, false);
pub const F15: Key = Key(0x7E, 0x66, false);

impl Key {
    fn input(self, up: bool, extra: usize) -> KeyInput {
        let Self(vk, scan, extended) = self;
        KeyInput {
            vk,
            scan,
            extended,
            unicode: false,
            up,
            extra,
        }
    }

    /// Its press.
    pub fn press(self) -> KeyInput {
        self.input(false, 0)
    }

    /// Its release.
    pub fn release(self) -> KeyInput {
        self.input(true, 0)
    }

    /// Whether Windows has it down.
    pub fn is_down(self) -> bool {
        is_down(self.0)
    }
}

/// The programs, less their `.exe`, whose keyboard hook would be measured in
/// place of the test's.
const READERS: [&str; 4] = ["nvda", "jfw", "narrator", "verbatim-core"];

/// The desktop's keyboard for one test, left as it was found.
pub struct Keyboard {
    num_lock: bool,
    /// Every key sent, for its drop to release what a failed test left down.
    sent: RefCell<Vec<KeyInput>>,
    _turn: MutexGuard<'static, ()>,
}

impl Keyboard {
    /// Takes the keyboard.
    ///
    /// # Panics
    ///
    /// While another screen reader runs on this desktop, or Verbatim, after
    /// [`WAIT`] for one that another test runs to end.
    #[expect(
        clippy::disallowed_methods,
        reason = "no one event tells of a program on this desktop alone ending"
    )]
    pub fn take() -> Self {
        let turn = turn();
        let started = Instant::now();
        loop {
            let programs = programs_with_windows();
            let readers: Vec<&String> = programs
                .iter()
                .filter(|name| READERS.contains(&name.to_lowercase().trim_end_matches(".exe")))
                .collect();
            if readers.is_empty() {
                break;
            }
            assert!(
                started.elapsed() < WAIT,
                "{readers:?} runs on this desktop, and its keyboard hook would be measured: end it first"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        Self {
            num_lock: num_lock_on(),
            sent: RefCell::default(),
            _turn: turn,
        }
    }

    /// Sends `keys` with one `SendInput` while `window`, a window of the
    /// test's, is in front.
    ///
    /// # Panics
    ///
    /// When another window is, with nothing sent; or when Windows takes fewer.
    pub fn send(&self, window: WindowHandle, keys: &[KeyInput]) {
        assert_in_front(window);
        self.sent.borrow_mut().extend(keys);
        assert_eq!(
            send(keys),
            Injected::All(u32::try_from(keys.len()).expect("a few keys"))
        );
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        // Verbatim's own tag, so that a Verbatim started since says nothing.
        let tap = |key: Key| [false, true].map(|up| key.input(up, OWN_INPUT_TAG));
        for key in self.sent.take() {
            if is_down(key.vk) {
                let release = KeyInput {
                    up: true,
                    extra: OWN_INPUT_TAG,
                    ..key
                };
                let _ = send(&[release]);
            }
        }
        if num_lock_on() != self.num_lock {
            let _ = send(&tap(NUM_LOCK));
        }
    }
}

/// Holds that `window` is in front.
///
/// # Panics
///
/// When it is not, naming the one that is.
pub fn assert_in_front(window: WindowHandle) {
    let front = foreground_info().foreground;
    let own = u64::try_from(isize::from(window)).expect("a window's handle is not negative");
    assert!(
        front.as_ref().is_some_and(|front| front.window == own),
        "the test's window is no longer in front, so no key is sent: {front:?}"
    );
}

/// Whether Num Lock is on, read on a thread of its own: a thread that has
/// taken keys from its queue reads it as of the last one.
fn num_lock_on() -> bool {
    let read = || {
        // SAFETY: GetKeyState takes any virtual-key code.
        #[expect(unsafe_code, reason = "GetKeyState is a raw call")]
        let state = unsafe { GetKeyState(i32::from(NUM_LOCK.0)) };
        state & 1 != 0
    };
    std::thread::spawn(read).join().expect("a read")
}

/// A key as Verbatim's hook was given it, and what the hook made of it: its
/// `key` line of a recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Given(pub Value);

impl Given {
    /// The number `name` of its line.
    pub fn number(&self, name: &str) -> u64 {
        self.0[name].as_u64().expect("a number")
    }

    /// Whether it is `key` pressed, or released.
    pub fn is(&self, input: KeyInput) -> bool {
        self.number("vk") == u64::from(input.vk) && (self.number("flags") & UP != 0) == input.up
    }
}

/// The flags of a key as a hook is given it: `LLKHF_EXTENDED`,
/// `LLKHF_INJECTED` and `LLKHF_UP`.
pub const EXTENDED: u64 = 0x01;
pub const INJECTED: u64 = 0x10;
pub const UP: u64 = 0x80;

/// What Verbatim's hook posts Core.
pub struct Told(Option<Stamped<FromHook>>);

impl From<Stamped<FromHook>> for Told {
    fn from(told: Stamped<FromHook>) -> Self {
        Self(Some(told))
    }
}

impl From<RecordsHalfFull> for Told {
    fn from(RecordsHalfFull: RecordsHalfFull) -> Self {
        Self(None)
    }
}

/// Verbatim's own hook, installed as Core installs it and unhooked when
/// dropped, with its record of each key.
pub struct VerbatimHook {
    _hook: InputHook,
    memory: Memory,
    records: KeyRecords,
    /// How many of the records a test has been given.
    read: usize,
    told: PortQueue<Told>,
    _speech: PortQueue<Stamped<(KeySpeechEffect, KeySeq)>>,
    /// Core's view of the window in front, none until a test publishes one.
    pub view: ViewPublisher,
}

impl VerbatimHook {
    /// Installs it with NVDA's desktop layout and `gestures`.
    pub fn start(gestures: &[(&str, KeyUse)]) -> Self {
        let memory = Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .expect("a recording in memory");
        let (core, told) = port_queue().expect("Core's port");
        let (speech, speech_taken) = port_queue().expect("speech's port");
        let (view, seen) = ForegroundView::new();
        let table = HookTable::first(HookRules::of_test(GestureMap::of(gestures)));
        let (hook, records) = InputHook::start_recorded(
            (
                (
                    KeyPorts::to_core(core, speech),
                    TableInForce::new(table).1,
                    seen,
                    // No Core's thread stamps it, so it always reads waiting.
                    StampWriter::private().1,
                ),
                || std::process::abort(),
            ),
            memory.recorder,
        )
        .expect("the hook is installed");
        Self {
            _hook: hook,
            memory,
            records: records.expect("the run is recorded"),
            read: 0,
            told,
            _speech: speech_taken,
            view,
        }
    }

    /// The keys it was given since the last call.
    pub fn given(&mut self) -> Vec<Given> {
        self.records.drain();
        let written = self.memory.written().expect("the recording loads");
        let keys = written.iter().filter(|(kind, _)| *kind == "key");
        let new: Vec<Given> = keys
            .skip(self.read)
            .map(|(_, line)| Given(serde_json::from_str(line).expect("a key's line")))
            .collect();
        self.read += new.len();
        new
    }

    /// The keys it was given since the last call, once `last` is among them.
    ///
    /// # Panics
    ///
    /// When it is not within [`WAIT`].
    #[expect(
        clippy::disallowed_methods,
        reason = "the hook tells no one of a key that Core takes nothing from"
    )]
    pub fn given_until(&mut self, last: KeyInput) -> Vec<Given> {
        let started = Instant::now();
        let mut given = Vec::new();
        loop {
            given.extend(self.given());
            if given.iter().any(|key| key.is(last)) {
                return given;
            }
            assert!(
                started.elapsed() < WAIT,
                "the hook is not given {last:?}, only {given:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The next thing it tells Core.
    ///
    /// # Panics
    ///
    /// When it tells nothing within [`WAIT`].
    pub fn told(&mut self) -> FromHook {
        match self.told.recv_timeout(WAIT) {
            Received::Item(Told(Some(told))) => told.item().clone(),
            Received::Item(Told(None))
            | Received::Io(_)
            | Received::TimedOut
            | Received::Closed => panic!("the hook tells Core nothing more"),
        }
    }
}

/// What a test's own hook does with a key pressed or released: whether it
/// swallows it.
type OnKey = Box<dyn FnMut(KeyInput) -> bool + Send>;

thread_local! {
    /// What the hook of this thread does.
    static ON_KEY: RefCell<Option<OnKey>> = const { RefCell::new(None) };
}

/// A keyboard hook of the test's own, on a thread of its own.
pub struct OwnHook {
    thread: u32,
    ended: Option<JoinHandle<windows::core::Result<()>>>,
}

impl OwnHook {
    /// Installs it, to call `on_key` for each key it is given.
    #[expect(unsafe_code, reason = "a hook and its message loop are raw calls")]
    pub fn start(on_key: OnKey) -> Self {
        let (ready, installed) = mpsc::channel();
        let ended = std::thread::spawn(move || {
            ON_KEY.set(Some(on_key));
            // SAFETY: a procedure of the right type that lives as long as the
            // process; a low-level hook needs no module of its own.
            let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(own_hook), None, 0) }
                .expect("the hook");
            // SAFETY: no preconditions.
            let thread = unsafe { GetCurrentThreadId() };
            ready.send(thread).expect("the test waits");
            let mut message = MSG::default();
            // SAFETY: `message` is a local the call writes; no window filter.
            while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.as_bool() {
                // SAFETY: the message just retrieved.
                unsafe { DispatchMessageW(&raw const message) };
            }
            // SAFETY: the hook installed above, removed once.
            unsafe { UnhookWindowsHookEx(hook) }
        });
        Self {
            thread: installed.recv_timeout(WAIT).expect("the hook is installed"),
            ended: Some(ended),
        }
    }

    /// Removes the hook, and gives Windows' answer.
    pub fn remove(mut self) -> windows::core::Result<()> {
        self.end().expect("removed once")
    }

    #[expect(unsafe_code, reason = "PostThreadMessageW is a raw call")]
    fn end(&mut self) -> Option<windows::core::Result<()>> {
        let ended = self.ended.take()?;
        // SAFETY: a thread of this process's, whose message carries no pointer.
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) }
            .expect("the hook's thread runs");
        Some(ended.join().expect("the hook's thread ends"))
    }
}

impl Drop for OwnHook {
    fn drop(&mut self) {
        let _ = self.end();
    }
}

#[expect(unsafe_code, reason = "a hook procedure is an extern function")]
unsafe extern "system" fn own_hook(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION.cast_signed() {
        // SAFETY: for HC_ACTION, Windows' own structure for the call's length.
        let key = unsafe { &*(data.0 as *const KBDLLHOOKSTRUCT) };
        let flags = u64::from(key.flags.0);
        let input = KeyInput {
            vk: u16::try_from(key.vkCode).expect("a key code"),
            scan: u16::try_from(key.scanCode).expect("a scan code"),
            extended: flags & EXTENDED != 0,
            unicode: false,
            up: flags & UP != 0,
            extra: key.dwExtraInfo,
        };
        let swallows =
            ON_KEY.with_borrow_mut(|on_key| on_key.as_mut().is_some_and(|on_key| on_key(input)));
        if swallows {
            return LRESULT(1);
        }
    }
    // SAFETY: this hook's own call, passed on unchanged.
    unsafe { CallNextHookEx(None, code, message, data) }
}
