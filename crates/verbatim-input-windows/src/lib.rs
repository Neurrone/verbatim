//! The low-level keyboard hook thread.
//!
//! A dedicated thread installs a `WH_KEYBOARD_LL` hook and runs a message
//! loop; the hook procedure runs on that same thread, has each transition
//! decided whole by the body the replay runs too ([`KeyDecider`]), carries out the verdict, returning `1` to swallow or
//! calling `CallNextHookEx` to pass, and hands what each key caused to
//! [`KeyPorts`], which posts each key Core takes something from to Core's
//! port.
//! The code that runs on the thread is in the `hook` and `ports` modules;
//! this one holds what other threads call: [`InputHook`], what Core
//! publishes and the thread reads, its view of the window in front
//! ([`ForegroundView`]) and the table of keys ([`TableInForce`]), and the hook's installation,
//! [`install_keyboard_hook`], which takes the thread's `KeyHookThread`
//! token, so it compiles only on the thread that token marks.
//! The thread takes nothing else from another thread but the `WM_QUIT`
//! that stops it: every input it numbers is a key. Its one other message
//! is its own, [`CoreRestart`]'s, a number registered by name so no
//! other thread message can be taken for it.
//!
//! # A panic on the hook thread
//!
//! The procedure and the thread's loop each run under
//! `verbatim_win32::catching::catching`
//! (`books/dev/src/explanation/design/containment.md`, "A panic on the hook's
//! thread"). A panic in the procedure returns the key's fallback, read
//! from the call's own `HandedToCore`: swallowed when the key was already
//! handed to Core to send again, held or deferred, and passed otherwise.
//! It then forgets the thread's state, which unwound part-way, so every key
//! after passes deciding nothing, and posts [`CoreRestart`] to its own
//! thread. The loop, on that message or on a panic of its own, ends; the
//! thread unhooks, and only then calls the `restart` [`InputHook::start_recorded`]
//! was given, Core's, which runs the guardian's crash handshake and asks
//! Core's thread to send its unsent keys and end. A thread parked with its
//! hook installed would hold every key until Windows removed the hook.
//! A debug build's procedure panics on purpose at a key tagged
//! `verbatim_input::extra::FAULT_TAG`, the control protocol's
//! `InjectFault { fault: PanicHook }`, before deciding it, so the key passes.
//!
//! # The table of keys
//!
//! Core makes the table from its settings and its commands, with the configuration
//! keys are judged by in it, so the hook swallows a key only
//! for a command Core has, and any other key passes. Core's thread writes the
//! first table's line to the recording, and only then installs the hook, which
//! cannot be made without a table: every key is decided with a table the
//! recording holds. A later table, which the step that changes a
//! setting it comes from asks for, is written and then stored the same way, by
//! Core's one [`TablePublisher`], and the hook uses it from its next key on:
//! it loads the table once, at the start of a key, and decides the whole key by
//! it. Neither thread waits for the other. A table replaced is freed by the last to
//! let go of it, the hook included ([`TablePublisher::set`]). What a table
//! replaced while a key is down changes of that key is in
//! `books/dev/src/explanation/design/key-holding.md`, "Keys held as the rules
//! change". A key
//! swallowed for a command that is gone when Core takes it runs nothing and is
//! lost; where the new settings give its gesture another command, that one runs.
//!
//! # The hook's removal
//!
//! A removal of the hook by Windows is not detected: Verbatim then hears
//! no gesture until it restarts, a documented limit
//! (`books/dev/src/explanation/design/containment.md`, "The hook's removal").
//!
//! A change to the hook thread passes `verbatim_menu_exit` (keys in Core's
//! own popup menu) and `notepad_keys` (caret keys and Notepad's Alt menu) end
//! to end.
//!
//! # The never-block constraint
//!
//! This is the single most important rule in this crate. Microsoft says
//! Windows silently removes a low-level hook whose procedure takes longer than
//! `LowLevelHooksTimeout` (a per-user registry value, at most 1 second from
//! Windows 10 version 1709) to return, and a key that waits that long
//! goes on without the hook's decision. A removed hook stops firing and
//! Verbatim goes deaf to the keyboard with no error. No removal was seen when
//! measured (`containment.md`, "The hook's removal"), but the key is lost. Therefore the hook procedure must never block:
//!
//! - It runs the pure decision machine, which does no I/O and takes
//!   microseconds against the table in force, one lock-free load a key.
//! - It reports through one concrete type, [`KeyPorts`]: it posts to Core's and to
//!   speech's completion ports, which neither waits nor takes a lock of
//!   Verbatim's. Of its user's code it runs only the conversion (`From`) of each
//!   post into its port's item, which Core's shell and speech's each keep in a module
//!   held to the same check as its own. Each post allocates its item, so its worst case is a wait
//!   for the process's heap. A backlog waits in memory in front of
//!   Core, as every backlog between Verbatim's processes does.
//! - It touches no lock, and makes no call that dispatches sent messages,
//!   which would deliver the next key while this one is half handled.
//!   `cargo xtask ci` checks the hook thread's modules for both.
//!
//! Besides bound gestures the hook reports what a passed key did that the
//! reducer needs to know: an observed gesture (a caret key) and the text a
//! key types. With each key it gives the decision machine whether Num
//! Lock is on, who made the key, what Core's view lets it hold, and
//! whether Core's thread keeps up: one relaxed load of Core's busy stamp
//! and, while it is busy, the performance counter, judged by the one Core
//! activity limit (`verbatim_model::CORE_ACTIVITY_LIMIT`), so that keys
//! pass around a stuck Core
//! (`books/dev/src/explanation/design/containment.md`, "Keys around a stuck
//! Core"). Both reads go into the key's record, from which the replay judges
//! it.
//!
//! # Key numbers
//!
//! The hook thread is the one minter of key numbers ([`KeySeq`]): every key
//! press takes the next number in the order the thread handles it, and
//! every report of what it caused carries it. A press cancels speech at once, from this
//! thread, while the previous press's speech may still be on its way; the
//! cancel therefore names its press's number, and the speech reducer drops
//! speech caused by an earlier press that reaches it after the cancel, as
//! NVDA, which queues a key's cancel in order behind the earlier keys'
//! scripts, never speaks it (`nvda/source/inputCore.py` 584 to 612,
//! `executeGesture`; `nvda/source/scriptHandler.py` 242 to 253,
//! `queueScript`).
//!
//! Tier: Windows-specific. The hook thread is its one thread. Start reading at `hook`, then `ports`.

// Unit tests may panic, index, cast and compute freely.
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
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it.
#![allow(unsafe_code)]

mod hook;
mod ports;
mod records;

pub use records::KeyRecords;
mod typed;

pub use ports::{KeyPorts, RecordsHalfFull};

use std::io;
use std::marker::PhantomData;
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

use arc_swap::{ArcSwap, ArcSwapOption};
use verbatim_log::{self as log, Category};
use windows::Win32::Foundation::{HINSTANCE, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    HHOOK, PostThreadMessageW, RegisterWindowMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WM_QUIT,
};
use windows::core::w;

use verbatim_input::state::RaisedGesture;
use verbatim_input::{HookTable, KeyDecider, TableGeneration};
use verbatim_model::stroke::Stroke;
use verbatim_model::{HookForeground, KeySeq};
use verbatim_recording::recorder::Recorder;
use verbatim_win32::busy_stamp::StampReader;
use verbatim_win32::catching::KeyHookThread;
use verbatim_win32::scheduling::{ThreadPriority, prioritize_role};
use verbatim_windows_calls::api::passed::HookApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};

pub use verbatim_input::extra::{PASSED_ON_TAG, passed_on_info};
pub use verbatim_model::stroke::OWN_INPUT_TAG;

/// Core's view of the foreground window, as the keyboard hook needs it:
/// Core decides from its
/// records whether keys may be held back for the window in front,
/// whether the focus has text whose caret keys are held,
/// and which thread's keyboard layout
/// translates its keys, and Core's shell publishes that here after each
/// step, on Core's thread, through the one [`ViewPublisher`]. The hook
/// reads it with one lock-free load per key and applies it only while the
/// window it names is still the foreground window, as the hook reads it
/// locally; until Core catches up with a change, no key is held or
/// deferred and keys are translated with the layout of the thread Windows
/// names as the window's owner. The hook reads no event for it.
#[derive(Debug, Default)]
pub struct ForegroundView(ArcSwapOption<HookForeground>);

impl ForegroundView {
    /// A view of no foreground window yet: its one publisher, which only
    /// the thread that made it can hold, and the reader the hook is given.
    #[must_use]
    pub fn new() -> (ViewPublisher, Arc<Self>) {
        let view = Arc::new(Self::default());
        let publisher = ViewPublisher {
            view: Arc::clone(&view),
            _confined: PhantomData,
        };
        (publisher, view)
    }

    /// The view published last, as the hook reads it for each key.
    #[must_use]
    pub fn get(&self) -> Option<HookForeground> {
        self.0.load().as_deref().copied()
    }
}

/// The one writer of a [`ForegroundView`]: neither `Clone`, `Send` nor
/// `Sync`, so it stays on the thread that made it, Core's, and no other
/// thread can publish a view (Claude, 2026-12-18).
#[derive(Debug)]
pub struct ViewPublisher {
    view: Arc<ForegroundView>,
    /// Keeps it on its thread.
    _confined: PhantomData<*const ()>,
}

impl ViewPublisher {
    /// The view it published last.
    #[must_use]
    pub fn published(&self) -> Option<HookForeground> {
        self.view.get()
    }

    /// Publishes `view`, Core's newest.
    pub fn set(&self, view: Option<HookForeground>) {
        self.view.0.store(view.map(Arc::new));
    }
}

/// The table the hook decides keys with, published as [`ForegroundView`] is,
/// and never missing: it is made with Core's first.
#[derive(Debug)]
pub struct TableInForce(ArcSwap<HookTable>);

impl TableInForce {
    /// `first` in force: its one publisher, which only the thread that made it
    /// can hold, and the reader the hook is given.
    #[must_use]
    pub fn new(first: HookTable) -> (TablePublisher, Arc<Self>) {
        let table = Arc::new(Self(ArcSwap::from_pointee(first)));
        let publisher = TablePublisher {
            table: Arc::clone(&table),
            _confined: PhantomData,
        };
        (publisher, table)
    }

    /// The table published last, which its taker holds until it lets go.
    #[must_use]
    pub fn get(&self) -> Arc<HookTable> {
        self.0.load_full()
    }
}

/// The one writer of a [`TableInForce`], on Core's thread, as a
/// [`ViewPublisher`] is of its view.
#[derive(Debug)]
pub struct TablePublisher {
    table: Arc<TableInForce>,
    /// Keeps it on its thread.
    _confined: PhantomData<*const ()>,
}

impl TablePublisher {
    /// The generation of the table in force.
    #[must_use]
    pub fn generation(&self) -> TableGeneration {
        self.table.get().generation
    }

    /// Puts `table` in force from the hook's next key on.
    ///
    /// The hook frees the one it replaces if it was deciding a key by it. Nothing
    /// keeps the table to spare the hook that, since freeing one of every command's
    /// gestures took 1 to 4 microseconds at the median and 1.5 ms at the longest,
    /// with every processor busy too (180,000 frees, 2026-12-28), against a limit
    /// of hundreds of milliseconds.
    pub fn set(&self, table: HookTable) {
        self.table.0.store(Arc::new(table));
    }
}

/// What the hook thread is given to act on and report keys through, and
/// what of Core's it reads: the ports, the table of keys, the foreground, and
/// the busy stamp of Core's thread.
pub type Effects = (
    KeyPorts,
    Arc<TableInForce>,
    Arc<ForegroundView>,
    StampReader,
);

/// What the hook thread calls once it has unhooked after a panic, its
/// process's restart, which never returns: Core's runs the guardian's
/// crash handshake, then asks Core's thread to send its unsent keys and
/// end (`verbatim-core-shell`'s `core_exit::restart`).
pub type Restart = fn() -> !;

/// The message the hook thread posts to itself after a panic in its
/// procedure, so that its loop ends and the thread unhooks before it
/// restarts its process. No other thread posts it: the thread takes no
/// work from another (`xtask/src/ownership.rs`, the hook rule). Its number
/// is registered by name, so no `WM_APP` message another component posts
/// to the thread can start a restart (Claude, 2026-12-20).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CoreRestart(std::num::NonZeroU32);

impl CoreRestart {
    /// The message's number, registered once by the hook thread at its
    /// start, before it installs the hook.
    ///
    /// # Errors
    ///
    /// Windows registered no number.
    pub(crate) fn register() -> io::Result<Self> {
        // SAFETY: a static, NUL-terminated name.
        let number = unsafe { RegisterWindowMessageW(w!("Verbatim.KeyboardHook.CoreRestart")) };
        std::num::NonZeroU32::new(number)
            .map(Self)
            .ok_or_else(io::Error::last_os_error)
    }

    /// The message's number.
    pub(crate) const fn number(self) -> u32 {
        self.0.get()
    }
}

/// What a key the hook handled caused, reported after the key's effect on
/// speech. Every report of a press carries its key number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyReport {
    /// The key completed an observed gesture (`Decision::observed`), whose
    /// result the reducer speaks.
    Observed {
        /// The gesture.
        gesture: RaisedGesture,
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
        gesture: RaisedGesture,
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
    /// order pressed, never read. What the key did is reported as for a key
    /// passed at once, by the other reports, which come before this one.
    Deferred {
        /// The transition to send again.
        stroke: Stroke,
        /// Whether it is a press; a release otherwise.
        pressed: bool,
    },
    /// Any other key passed to the application, typing no text, that is not
    /// a modifier or a lock key: the source of a caret key judged by where
    /// the caret landed.
    Passed {
        /// The key's number.
        key_seq: KeySeq,
        /// As [`KeyReport::Observed`]'s.
        pressed_at_us: u64,
    },
    /// The key types `text` into the focused application: the source of a
    /// typed key's press (`PressAction::Typed`). A tab is a tab character and Enter a
    /// carriage return; a dead key types nothing until the key after it.
    Typed {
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
        /// The key's number.
        key_seq: KeySeq,
        /// As [`KeyReport::Typed`]'s.
        pressed_at_us: u64,
    },
    /// A bound gesture fired, or a lock key reached the operating system
    /// (its `kb:` gesture), for the reducer to run or announce.
    Gesture {
        /// The gesture.
        gesture: RaisedGesture,
        /// The key's number.
        key_seq: KeySeq,
        /// As [`KeyReport::Observed`]'s.
        pressed_at_us: u64,
    },
    /// Whether either Alt key is down changed, reported before anything
    /// else the transition caused, for Core's key state, which the task
    /// switcher's item reads. Repeats, and keys Verbatim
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
    /// `ports` carries out each key press's effect on speech (cancel, or
    /// pause and resume), before anything the press caused is reported, so
    /// speech it causes is never the speech it cancels, and then hands
    /// Core each key it takes something from, on the hook thread
    /// ([`KeyPorts`]). `table` is the table of keys, which holds the Verbatim
    /// keys and all else keys are judged by, and whose line the caller has
    /// written ([`TableInForce`]), `foreground` Core's
    /// view of the window in front ([`ForegroundView`]), and `stamp` the
    /// busy stamp of Core's thread, read for each key, by which keys pass
    /// around a Core past its activity limit
    /// (`books/dev/src/explanation/design/containment.md`, "Keys around a
    /// stuck Core"). `restart` is what the thread calls after a panic,
    /// once it has unhooked ([`Restart`]).
    ///
    /// Each key the hook receives is recorded through `recorder` while it records: the hook pushes each key's record into
    /// a ring of its own, whose other end, given back, writes them, and
    /// tells Core's port when that ring is half full. The start is a line of its own.
    ///
    /// # Errors
    ///
    /// Returns an error if the hook thread cannot be spawned, or
    /// `SetWindowsHookExW` fails.
    pub fn start_recorded(
        effects: (Effects, Restart),
        recorder: &'static Recorder,
    ) -> io::Result<(Self, Option<KeyRecords>)> {
        let (ring, records) = records::ends(recorder).unzip();
        let hook = Recorded::new(RawHook, recorder).start(Starting { effects, ring })?;
        Ok((hook, records))
    }

    fn start_with(
        effects: (Effects, Restart),
        records: Option<records::KeyRing>,
    ) -> io::Result<Self> {
        // The thread reports back either its id (hook installed) or the error
        // that stopped it, so `start` can surface installation failure.
        let (ready_tx, ready_rx) = mpsc::channel::<io::Result<u32>>();

        // Marked as the keyboard hook's, so the panic hook runs no
        // handshake on it (`verbatim_process_record::panics`).
        let join = KeyHookThread::spawn("verbatim-input-hook", move |thread| {
            hook_thread(&thread, effects, records, &ready_tx)
        })?;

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
    pub fn stop_recorded(self, records: &mut KeyRecords) {
        match Recorded::new(RawHook, records.recorder).stop(self) {
            Ok(ring) => records.end(&ring),
            Err(error) => {
                log::warning!(
                    Category::Keyboard,
                    %error, "the keyboard hook's thread gave back no end of its key records"
                );
                records.drain();
            }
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

/// The live calls.
struct RawHook;

impl Misses for RawHook {
    type Miss = std::convert::Infallible;
}

impl Live for RawHook {}

/// What the hook's thread starts with.
struct Starting {
    effects: (Effects, Restart),
    /// Its end of the key records' ring, while Core records.
    ring: Option<records::KeyRing>,
}

/// There is one hook, so its line holds nothing of it.
impl Told for Starting {
    fn told(&self) -> serde_json::Value {
        ().told()
    }
}

impl Told for InputHook {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "thread": self.thread_id })
    }
}

/// Its records have lines of their own.
impl Told for records::KeyRing {
    fn told(&self) -> serde_json::Value {
        ().told()
    }
}

impl HookApi for RawHook {
    type Start = Starting;
    type Hook = InputHook;
    type Records = records::KeyRing;

    fn start(&mut self, Starting { effects, ring }: Starting) -> io::Result<InputHook> {
        InputHook::start_with(effects, ring)
    }

    fn stop(&mut self, mut hook: InputHook) -> io::Result<records::KeyRing> {
        (hook.end()).ok_or_else(|| io::Error::other("its thread panicked"))
    }
}

impl Drop for InputHook {
    fn drop(&mut self) {
        let _ring = self.end();
    }
}

/// The hook thread's priority: it decides each key and hands it on, for
/// microseconds per key, and a key that Windows keeps waiting too long goes on
/// without the hook.
const HOOK_PRIORITY: ThreadPriority = ThreadPriority::Highest;

/// The body of the hook thread: install the hook, publish readiness, pump messages until `WM_QUIT`, then
/// unhook, giving back its end of the key records' ring; or, after a
/// panic, unhook and restart.
fn hook_thread(
    thread: &KeyHookThread,
    (effects, restart): (Effects, Restart),
    records: Option<records::KeyRing>,
    ready_tx: &mpsc::Sender<io::Result<u32>>,
) -> Option<records::KeyRing> {
    prioritize_role("keyboard hook", HOOK_PRIORITY);
    // COM for the text services' profile manager, which typing asks which
    // keyboard profile is active (`typed`); it lives as long as the thread
    // and is released before COM is uninitialized.
    let _apartment = Apartment::enter();
    let core_restart = match CoreRestart::register() {
        Ok(core_restart) => core_restart,
        Err(error) => {
            let _ = ready_tx.send(Err(error));
            return records;
        }
    };
    let hook = match install_keyboard_hook(thread) {
        Ok(hook) => hook,
        Err(error) => {
            let _ = ready_tx.send(Err(io::Error::from_raw_os_error(error.code().0)));
            return records;
        }
    };

    let (typing, typing_error) = typed::Typing::with_text_services();
    if let Some(error) = typing_error {
        log::warning!(
            Category::Keyboard,
            %error, "the text services' profile manager could not be made"
        );
    }
    // Install this thread's decision state before announcing readiness, so the
    // procedure never runs against an empty thread-local.
    hook::HOOK_STATE.with(|state| {
        let mut hook_state =
            hook::HookState::new(KeyDecider::fresh(), effects, typing, core_restart);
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

    let ended = hook::run_loop(core_restart);
    let unhook = || {
        // SAFETY: `hook` is the handle installed above and not yet unhooked.
        unsafe {
            let _ = UnhookWindowsHookEx(hook);
        }
    };
    end_thread(ended, unhook, restart)
}

/// The hook thread's end once its loop ended as `ended`: `unhook` first,
/// then, at a quit, the key records' ring given back, or, after a panic,
/// the state forgotten and `restart` called, which never returns. A thread
/// parked with its hook installed would hold every key until Windows
/// removed the hook.
fn end_thread(
    ended: hook::LoopEnd,
    unhook: impl FnOnce(),
    restart: Restart,
) -> Option<records::KeyRing> {
    unhook();
    match ended {
        hook::LoopEnd::Quit => hook::HOOK_STATE.with(|state| state.borrow_mut().take()?.records),
        hook::LoopEnd::Restart => {
            // A panic in the loop unwound through the state too.
            let _forgotten = hook::forget_state();
            restart()
        }
    }
}

/// Installs Verbatim's low-level keyboard hook procedure on the calling
/// thread, which the token proves is the keyboard hook's: the token is made
/// only by [`KeyHookThread::spawn`] at that thread's start and is neither
/// `Send` nor `Sync`, so a hook installed on any other thread fails to
/// compile, and the panic hook's rule for that thread (no backtrace, no
/// handshake) holds wherever the procedure runs. The caller owns the
/// returned hook and unhooks it on the same thread.
///
/// A token cannot be made outside `spawn`, nor taken to another thread.
///
/// # Errors
///
/// This module's handle could not be read, or `SetWindowsHookExW` failed.
pub fn install_keyboard_hook(_thread: &KeyHookThread) -> windows::core::Result<HHOOK> {
    // SAFETY: `GetModuleHandleW(None)` takes no pointer and returns this
    // process's module handle, the standard `hmod` for a low-level hook
    // whose procedure lives in this module.
    let module = unsafe { GetModuleHandleW(None) }?;
    // SAFETY: `keyboard_hook` has the required `HOOKPROC` signature and lives
    // for the process lifetime; `module` is this module. The caller owns the
    // returned hook and unhooks it before its thread ends.
    unsafe {
        SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(hook::keyboard_hook),
            Some(HINSTANCE(module.0)),
            0,
        )
    }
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
            log::warning!(
                Category::Keyboard,
                %error, "COM could not be initialized on the hook thread"
            );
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
