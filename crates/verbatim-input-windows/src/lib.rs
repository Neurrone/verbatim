//! The low-level keyboard hook thread.
//!
//! A dedicated thread installs a `WH_KEYBOARD_LL` hook and runs a message
//! loop; the hook procedure runs on that same thread, gathers each
//! transition's inputs, feeds it to the pure [`DecisionMachine`], which
//! decides it whole, carries out the verdict, returning `1` to swallow or
//! calling `CallNextHookEx` to pass, and hands what each key caused to
//! [`KeyPorts`], which turns it into the reducer's commands and posts them.
//! The code that runs on the thread is in the `hook` and `ports` modules;
//! this one holds what other threads call: [`InputHook`], and Core's view
//! the thread reads ([`ForegroundView`]).
//! The thread takes nothing else from another thread but the `WM_QUIT`
//! that stops it: every input it numbers is a key.
//!
//! # The never-block constraint
//!
//! This is the single most important rule in this crate. Windows silently
//! removes a low-level hook whose procedure takes longer than
//! `LowLevelHooksTimeout` (a per-user registry value, 300 ms by default) to
//! return. If that happens the hook stops firing and Verbatim goes deaf to the
//! keyboard with no error. Therefore the hook procedure must never block:
//!
//! - It runs the pure decision machine, which does no I/O and takes
//!   microseconds against the gesture map it owns.
//! - It reports through one concrete type, [`KeyPorts`], never a callback,
//!   so no code that blocks can be handed to it: it looks keys up in fixed
//!   tables and posts to completion ports, the reducer's and the speech
//!   queue's, whose post never waits and takes no lock; a backlog waits in memory in front of the reducer, as the
//!   communication design keeps every backlog
//!   (`books/dev/src/reference/crates/verbatim-process.md`, "Why the transport is built this way").
//! - It touches no lock, and makes no call that dispatches sent messages,
//!   which would deliver the next key while this one is half handled.
//!   `cargo xtask ci` checks the hook thread's modules for both
//!   (`books/dev/src/explanation/design/ownership.md`).
//!
//! Besides bound gestures the hook reports what a passed key did that the
//! reducer needs to know: an observed gesture (a caret key) and the text a
//! key types. With each key it gives the decision machine whether Num
//! Lock is on, who made the key, and what Core's view lets it hold.
//!
//! # Key numbers
//!
//! The hook thread is the one minter of key numbers ([`KeySeq`]): every key
//! press takes the next number in the order the thread handles it, and
//! every report of what it caused carries it. A press cancels speech at once, from this
//! thread, while the previous press's speech may still be on its way; the
//! cancel therefore names its press's number, and the speech manager drops
//! speech caused by an earlier press that reaches it after the cancel, as
//! NVDA, which queues a key's cancel in order behind the earlier keys'
//! scripts, never speaks it (`docs/nvda/input.md`, "What a key press does
//! to speech").

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it
// (`docs/design/lints-and-unsafe.md`, section 5).
#![allow(unsafe_code)]

mod hook;
mod ports;
mod records;

pub use records::KeyRecords;
mod typed;

pub use ports::{KeyCommand, KeyPorts, LastKey, SeenKey};

use std::io;
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use arc_swap::ArcSwapOption;
use windows::Win32::Foundation::{HINSTANCE, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_QUIT,
};

use verbatim_input::map::GestureMap;
use verbatim_input::state::{DecisionConfig, DecisionMachine, EmittedGesture};
use verbatim_model::stroke::Stroke;
use verbatim_model::{HookForeground, KeySeq, TraceId};
use verbatim_process::scheduling::{ThreadPriority, prioritize_role};

/// The `dwExtraInfo` Verbatim puts on keys it injects for its own purposes
/// (the Control tap that lets it take the foreground). The hook leaves
/// speech alone for them, as NVDA ignores the keys it injects itself; keys
/// injected on a user's behalf, such as the end-to-end harness's, carry no
/// tag and cancel speech like typed ones.
pub const OWN_INPUT_TAG: usize = 0x5642_544D;

/// The high half of the `dwExtraInfo` Verbatim puts on a key it held back
/// and now passes on to the application (`books/dev/src/explanation/design/key-holding.md`);
/// the low half is the key's place in line ([`Stroke::sequence`]), or
/// 0 on the modifiers and releases sent around a held key. The hook passes
/// these keys straight down the hook chain, deciding and reporting
/// nothing, as NVDA ignores the keys its caret scripts send. Keys injected
/// on a user's behalf, such as the end-to-end harness's, carry other
/// values and are held like typed ones.
pub const PASSED_ON_TAG: usize = 0x5642_4B50 << 32;

/// The bits of `dwExtraInfo` that hold [`PASSED_ON_TAG`].
const PASSED_ON_MASK: usize = 0xFFFF_FFFF << 32;

/// The `dwExtraInfo` of a key passed on with place in line `sequence`.
#[must_use]
pub fn passed_on_info(sequence: u32) -> usize {
    // A `usize` is 64 bits wherever the tag's shift compiles, so the
    // sequence widens losslessly into its low half.
    PASSED_ON_TAG | usize::from_ne_bytes(u64::from(sequence).to_ne_bytes())
}

/// The place in line a key passed on carries, when `extra_info` is
/// [`passed_on_info`]'s.
pub(crate) fn passed_on_sequence(extra_info: usize) -> Option<u32> {
    (extra_info & PASSED_ON_MASK == PASSED_ON_TAG)
        .then(|| u32::try_from(extra_info & !PASSED_ON_MASK).unwrap_or(0))
}

/// Core's view of the foreground window, as the keyboard hook needs it
/// (`books/dev/src/explanation/architecture.md`, "Standing rules without a number"): the focus listener learns which window is in
/// front, Core decides from it whether keys may be held back for it,
/// whether the focus has text whose caret keys are held
/// (`books/dev/src/explanation/design/key-holding.md`), and which thread's keyboard layout
/// translates its keys, and the reducer's thread publishes that here after
/// each input ([`ForegroundView::set`]). The hook reads it with one
/// lock-free load per key and applies it only while the window it names is
/// still the foreground window, as the hook reads it locally; until Core
/// catches up with a change, no key is held or deferred and keys are
/// translated with the layout of the thread Windows names as the window's
/// owner. The hook itself hooks no event.
#[derive(Debug, Default)]
pub struct ForegroundView(ArcSwapOption<HookForeground>);

impl ForegroundView {
    /// A view of no foreground window yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Publishes Core's newest view, when it changed.
    pub fn set(&self, view: Option<HookForeground>) {
        if self.get() != view {
            self.0.store(view.map(Arc::new));
        }
    }

    /// The view published last.
    fn get(&self) -> Option<HookForeground> {
        self.0.load().as_deref().copied()
    }
}

/// What the hook thread is given to act on and report keys through, and
/// Core's view it reads: the ports, and the foreground.
type Effects = (KeyPorts, Arc<ForegroundView>);

/// What a key the hook handled caused, reported after the key's effect on
/// speech. Every report of a press carries its key number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyReport {
    /// The key completed an observed gesture (`Decision::observed`): a
    /// caret key whose result the reducer speaks, a clearing key, or an
    /// editing chord.
    Observed {
        /// The gesture.
        gesture: EmittedGesture,
        /// The key's number.
        key_seq: KeySeq,
        /// Microseconds since the Unix epoch when the hook procedure ran,
        /// the clock outposts stamp what they observe with (`observed_at_us`
        /// and the latency log). The
        /// application receives the key only after the hook returns, so
        /// anything an outpost read before this time came before the key.
        /// This is not the key event's own `time`, which counts
        /// milliseconds since startup at the system timer's resolution of
        /// about 16 ms: converted to this clock it could fall after the
        /// application handled the key.
        pressed_at_us: u64,
    },
    /// A caret key the hook held back from the application, because Core's
    /// view lets it be ([`ForegroundView`]): the reducer has the caret read, then
    /// has the key sent again ([`Stroke`], tagged [`PASSED_ON_TAG`]).
    /// Its release is held back too.
    Held {
        /// The gesture.
        gesture: EmittedGesture,
        /// The caret key the gesture map gives the gesture.
        key: verbatim_model::CaretKey,
        /// The key's number.
        key_seq: KeySeq,
        /// As [`KeyReport::Observed`]'s.
        pressed_at_us: u64,
        /// The key to send again.
        stroke: Stroke,
    },
    /// A key transition the hook would have passed to the application but
    /// held back, because a held key ahead of it has not reached the
    /// application yet: it is passed on after the keys ahead of it, in the
    /// order pressed, never read (`books/dev/src/explanation/design/key-holding.md`, "Keys
    /// behind a held key"). What the key did is reported as for a key
    /// passed at once, by the other reports, which come before this one.
    Deferred {
        /// The transition to send again.
        stroke: Stroke,
        /// Whether it is a press; a release otherwise.
        pressed: bool,
    },
    /// Any other key passed to the application, typing no text, that is not
    /// a modifier or a lock key: the source of a caret key judged by where
    /// the caret landed (`CaretMotion::Other`).
    Passed {
        /// Minted when the key was observed.
        trace_id: TraceId,
        /// The key's number.
        key_seq: KeySeq,
        /// As [`KeyReport::Observed`]'s.
        pressed_at_us: u64,
    },
    /// The key types `text` into the focused application: the source of a
    /// typed key's press (`PressAction::Typed`). A tab is a tab character and Enter a
    /// carriage return; a dead key types nothing until the key after it.
    Typed {
        /// Minted when the key was observed.
        trace_id: TraceId,
        /// The key's number.
        key_seq: KeySeq,
        /// The text typed.
        text: String,
        /// When the key was pressed, in microseconds on the run's shared
        /// clock.
        pressed_at_us: u64,
    },
    /// The key types a control character other than a tab, a carriage
    /// return, Backspace's and Control+Backspace's (Control+C, Control+Enter
    /// and the like; Escape's never), which ends the word being typed, as
    /// NVDA's typed-character rule takes it (`docs/parity/input.md`,
    /// "Typed-character echo"). It comes after the key's other reports: a
    /// key that completes no observed gesture is also reported
    /// [`KeyReport::Passed`].
    Control {
        /// Minted when the key was observed.
        trace_id: TraceId,
        /// The key's number.
        key_seq: KeySeq,
        /// As [`KeyReport::Typed`]'s.
        pressed_at_us: u64,
    },
    /// A bound gesture fired, or a lock key reached the operating system
    /// (its `kb:` gesture), for the reducer to run or announce.
    Gesture {
        /// The gesture.
        gesture: EmittedGesture,
        /// The key's number.
        key_seq: KeySeq,
        /// As [`KeyReport::Observed`]'s.
        pressed_at_us: u64,
    },
    /// Whether either Alt key is down changed, reported before anything
    /// else the transition caused, for Core's key state, which the task
    /// switcher's item reads (`books/dev/src/reference/crates/verbatim-core.md`, "The caret key on
    /// the event queue"). Repeats, and keys Verbatim
    /// passes on itself, change nothing and are not reported.
    Alt {
        /// Whether Alt is now down.
        down: bool,
    },
    /// An end-to-end harness's numbered key stroke has been handled by the
    /// hook (`verbatim_input::harness`): everything it caused was reported
    /// before this.
    Handled(u64),
}

/// A running keyboard hook. Dropping it stops the hook thread and unhooks.
#[derive(Debug)]
pub struct InputHook {
    thread_id: u32,
    /// The hook's thread, which gives back its end of the key records'
    /// ring as it ends.
    join: Option<JoinHandle<Option<records::KeyRing>>>,
}

impl InputHook {
    /// Installs the low-level keyboard hook on a fresh dedicated thread.
    ///
    /// `config` chooses the Verbatim modifier keys and the double-tap timeout,
    /// and `map` the bound, observed and held gestures the decision machine
    /// owns.
    /// `ports` carries out each key press's effect on speech (cancel, or
    /// pause and resume), before anything the press caused is reported, so
    /// speech it causes is never the speech it cancels, and then turns
    /// everything each key caused into the reducer's commands and posts
    /// them, on the hook thread ([`KeyPorts`]). `foreground` is Core's
    /// view of the window in front ([`ForegroundView`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the hook thread cannot be spawned, or
    /// `SetWindowsHookExW` fails.
    pub fn start(
        config: DecisionConfig,
        map: GestureMap,
        ports: KeyPorts,
        foreground: Arc<ForegroundView>,
    ) -> io::Result<Self> {
        Self::start_with(config, map, (ports, foreground), None)
    }

    /// [`InputHook::start`], recording each key the hook receives through
    /// `recorder` while it records: the hook pushes each key's record into
    /// a ring of its own, whose other end, given back, writes them
    /// (`docs/design/recording.md`, section 3.4).
    ///
    /// # Errors
    ///
    /// As [`InputHook::start`].
    pub fn start_recorded(
        config: DecisionConfig,
        map: GestureMap,
        (ports, foreground): (KeyPorts, Arc<ForegroundView>),
        recorder: &'static verbatim_recording::recorder::Recorder,
    ) -> io::Result<(Self, Option<KeyRecords>)> {
        let (ring, records) = records::ends(recorder).unzip();
        Self::start_with(config, map, (ports, foreground), ring).map(|hook| (hook, records))
    }

    fn start_with(
        config: DecisionConfig,
        map: GestureMap,
        (ports, foreground): Effects,
        records: Option<records::KeyRing>,
    ) -> io::Result<Self> {
        // The thread reports back either its id (hook installed) or the error
        // that stopped it, so `start` can surface installation failure.
        let (ready_tx, ready_rx) = mpsc::channel::<io::Result<u32>>();

        let join = thread::Builder::new()
            .name("verbatim-input-hook".to_owned())
            .spawn(move || hook_thread(config, map, (ports, foreground), records, &ready_tx))?;

        match ready_rx.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                join: Some(join),
            }),
            Ok(Err(error)) => {
                let _ = join.join();
                Err(error)
            }
            Err(mpsc::RecvError) => {
                let _ = join.join();
                Err(io::Error::other(
                    "hook thread exited before reporting readiness",
                ))
            }
        }
    }
}

impl InputHook {
    /// Unhooks and joins the hook's thread, then writes the key records
    /// it pushed before it ended through `records`, counting as lost those
    /// it dropped after the last that fitted.
    pub fn stop_recorded(mut self, records: &mut KeyRecords) {
        match self.end() {
            Some(ring) => records.end(&ring),
            // A thread that panicked gives back no ring; its panic is
            // recorded as such.
            None => records.drain(),
        }
    }

    /// Unhooks and joins the hook's thread, giving back its end of the
    /// key records' ring.
    fn end(&mut self) -> Option<records::KeyRing> {
        // Wake the hook thread's message loop so it unhooks and returns.
        // SAFETY: posting WM_QUIT to a thread id is always sound; the target
        // thread may already have exited, in which case this simply fails.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        self.join.take().and_then(|join| join.join().ok().flatten())
    }
}

impl Drop for InputHook {
    fn drop(&mut self) {
        let _ring = self.end();
    }
}

/// The hook thread's priority: it decides each key and hands it on, for
/// microseconds per key, and Windows removes a low-level hook that keeps a
/// key waiting too long (`books/dev/src/reference/crates/verbatim-process.md`, "Why the transport is built this way").
const HOOK_PRIORITY: ThreadPriority = ThreadPriority::Highest;

/// The body of the hook thread: install the hook, publish readiness, pump
/// messages until `WM_QUIT`, then unhook, giving back its end of the key
/// records' ring.
fn hook_thread(
    config: DecisionConfig,
    map: GestureMap,
    effects: Effects,
    records: Option<records::KeyRing>,
    ready_tx: &mpsc::Sender<io::Result<u32>>,
) -> Option<records::KeyRing> {
    prioritize_role("keyboard hook", HOOK_PRIORITY);
    // COM for the text services' profile manager, which typing asks which
    // keyboard profile is active (`typed`); it lives as long as the thread
    // and is released before COM is uninitialized.
    let _apartment = Apartment::enter();
    // SAFETY: `GetModuleHandleW(None)` takes no pointer and returns this
    // process's module handle, the standard `hmod` for a low-level hook
    // whose procedure lives in this module; a failure is reported below.
    let hinstance = match unsafe { GetModuleHandleW(None) } {
        Ok(module) => HINSTANCE(module.0),
        Err(error) => {
            let _ = ready_tx.send(Err(io::Error::from_raw_os_error(error.code().0)));
            return records;
        }
    };

    // SAFETY: `keyboard_hook` has the required `HOOKPROC` signature and lives
    // for the process lifetime; `hinstance` is this module. On success we own
    // the returned hook and must unhook it before returning.
    let hook = match unsafe {
        SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(hook::keyboard_hook),
            Some(hinstance),
            0,
        )
    } {
        Ok(hook) => hook,
        Err(error) => {
            let _ = ready_tx.send(Err(io::Error::from_raw_os_error(error.code().0)));
            return records;
        }
    };

    let (typing, typing_error) = typed::Typing::with_text_services();
    if let Some(error) = typing_error {
        tracing::warn!(%error, "the text services' profile manager could not be made");
    }
    // Install this thread's decision state before announcing readiness, so the
    // procedure never runs against an empty thread-local.
    hook::HOOK_STATE.with(|state| {
        let mut hook_state =
            hook::HookState::new(DecisionMachine::new(config, map), effects, typing);
        hook_state.records = records;
        *state.borrow_mut() = Some(hook_state);
    });

    // SAFETY: reads a thread-owned integer.
    let thread_id = unsafe { GetCurrentThreadId() };
    if ready_tx.send(Ok(thread_id)).is_err() {
        // The starter is gone; unhook and leave.
        // SAFETY: `hook` is the handle we just installed.
        unsafe {
            let _ = UnhookWindowsHookEx(hook);
        }
        return hook::HOOK_STATE.with(|state| state.borrow_mut().take()?.records);
    }

    hook::pump_messages();

    // SAFETY: `hook` is the handle installed above and not yet unhooked.
    unsafe {
        let _ = UnhookWindowsHookEx(hook);
    }
    hook::HOOK_STATE.with(|state| state.borrow_mut().take()?.records)
}

/// COM initialized on this thread as a single-threaded apartment, until
/// dropped. The text services' profile manager is an apartment-model
/// object (its `InProcServer32` key's `ThreadingModel` is `Apartment`), so
/// made in this apartment it lives on this thread and each call to it is
/// direct. From a multithreaded apartment COM would make it on its own host
/// thread instead: every call would then wait on a call into that thread,
/// which the hook thread must never do, and it would answer with that
/// thread's profile. The hook thread's message loop dispatches the
/// apartment's messages.
struct Apartment {
    entered: bool,
}

impl Apartment {
    /// Enters the apartment; a failure is logged, and leaves typing without
    /// the text services.
    fn enter() -> Self {
        // SAFETY: called once at the start of the hook thread, which has
        // not initialized COM.
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if let Err(error) = result.ok() {
            tracing::warn!(%error, "COM could not be initialized on the hook thread");
        }
        Self {
            entered: result.is_ok(),
        }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.entered {
            // SAFETY: balances the successful `CoInitializeEx` on this
            // thread, after every COM object it made was released.
            unsafe { CoUninitialize() };
        }
    }
}
