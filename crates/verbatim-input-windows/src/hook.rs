//! The code that runs on the hook thread: the hook procedure, which has
//! each key decided by the body the replay runs too
//! (`verbatim_input::deciding`), over Windows' reads, and carries out its
//! verdict, and the thread's one message loop.
//!
//! Nothing here blocks or takes a lock: `cargo xtask ci` checks that this
//! module names nothing that does (`xtask/src/ownership.rs`, the hook
//! rule). Everything a key causes leaves through [`KeyPorts`], in the
//! order the thread handled it, and the thread numbers every key
//! press ([`KeySeq`]) in that same order.
//!
//! The procedure and the loop each run under `catching`; a panic in either
//! ends in the thread's restart, after the procedure's fallback for its key
//! (the crate's docs, "A panic on the hook thread").

use std::cell::RefCell;
use std::convert::Infallible;
use std::num::NonZeroU64;
use std::sync::Arc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VIRTUAL_KEY, VK_LMENU, VK_NUMLOCK, VK_RMENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT,
    LLKHF_EXTENDED, LLKHF_INJECTED, MSG, PostThreadMessageW, TranslateMessage, WM_KEYDOWN,
    WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use verbatim_input::HookTable;
use verbatim_input::deciding::{
    AltsDown, Decided, FLAG_EXTENDED, FLAG_INJECTED, KEY_DOWN, KEY_UP, KeyDecider, KeyReads,
    Received, SYSTEM_KEY_DOWN, SYSTEM_KEY_UP, ToldSpeech,
};
use verbatim_input::state::{Act, PressReport, VK_MASK, Verdict};
use verbatim_input::{KeyDecision, KeyEvent};
use verbatim_model::stroke::Stroke;
use verbatim_model::{CoreReading, HookForeground, KeySeq, WindowHandle};
use verbatim_process::guardian::page::StampReader;
use verbatim_process::panics::{Panicked, catching};

use crate::records::{Filled, Unrecorded};
use crate::typed::Typed;
use crate::{CoreRestart, Effects, ForegroundView, KeyPorts, KeyReport, TableInForce, typed};

// `verbatim-input` names Windows' flags and messages without Windows' crate.
const _: () = assert!(FLAG_EXTENDED == LLKHF_EXTENDED.0 && FLAG_INJECTED == LLKHF_INJECTED.0);
const _: () = assert!(
    KEY_DOWN == WM_KEYDOWN
        && KEY_UP == WM_KEYUP
        && SYSTEM_KEY_DOWN == WM_SYSKEYDOWN
        && SYSTEM_KEY_UP == WM_SYSKEYUP
);

/// Per-hook-thread state reached by the hook procedure.
///
/// The hook procedure is a bare `extern "system"` function with no user
/// pointer, so it reaches its state through this thread-local. The procedure
/// only ever runs on the thread that installed the hook, so a thread-local is
/// exactly the right scope and needs no synchronization.
pub(crate) struct HookState {
    keys: KeyDecider,
    ports: KeyPorts,
    typing: typed::Typing,
    /// Core's view of the foreground window ([`ForegroundView`]).
    foreground: Arc<ForegroundView>,
    /// The table it decides keys with ([`TableInForce`]).
    table: Arc<TableInForce>,
    /// Reads the window in front: `GetForegroundWindow`, a local read, or
    /// a fixed window in tests.
    front: fn() -> HWND,
    /// Reads the Alt keys physically down, or fixed ones in tests.
    alts: fn() -> AltsDown,
    /// Whether an input method composes in a window
    /// ([`typed::Typing::composes`]), or a fixed answer in tests.
    composes: fn(&typed::Typing, HWND, Option<HookForeground>) -> bool,
    /// Core's busy stamp, read once for each key the machine decides.
    stamp: StampReader,
    /// Reads the performance counter the stamp is compared with, or a
    /// scripted one in tests.
    counter: fn() -> u64,
    /// The ring of key records, while the run is recorded.
    pub(crate) records: Option<crate::records::KeyRing>,
    /// The message the procedure posts after a panic.
    core_restart: CoreRestart,
}

impl HookState {
    /// A hook state deciding with `keys`, posting
    /// `core_restart` after a panic.
    pub(crate) fn new(
        keys: KeyDecider,
        (ports, table, foreground, stamp): Effects,
        typing: typed::Typing,
        core_restart: CoreRestart,
    ) -> Self {
        Self {
            keys,
            ports,
            typing,
            foreground,
            table,
            front: || {
                // SAFETY: a local read with no preconditions.
                unsafe { GetForegroundWindow() }
            },
            alts: alts_down,
            composes: typed::Typing::composes,
            stamp,
            // The counter counts from the system's start, so it is never
            // negative.
            counter: || u64::try_from(verbatim_process::clock::counter()).unwrap_or(0),
            records: None,
            core_restart,
        }
    }
}

thread_local! {
    pub(crate) static HOOK_STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

/// Microseconds since the Unix epoch on the run's shared clock, as
/// outposts stamp their observations ([`verbatim_process::clock`]).
fn unix_us() -> u64 {
    verbatim_process::clock::now_us()
}

/// How the hook thread's loop ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LoopEnd {
    /// At `WM_QUIT`, or a failed `GetMessageW`: the hook is stopped.
    Quit,
    /// At [`CoreRestart`], after a panic in the procedure, or at a
    /// panic in the loop: the thread unhooks and restarts its process.
    Restart,
}

/// The edge names of the hook thread's catches.
const PROCEDURE: &str = "the keyboard hook's procedure";
const LOOP: &str = "the keyboard hook's loop";

/// Runs the thread's message loop under `catching`, a panic in it ending
/// it as a restart, as `core_restart` does.
pub(crate) fn run_loop(core_restart: CoreRestart) -> LoopEnd {
    match catching(LOOP, || pump_messages(core_restart)) {
        Ok(ended) => ended,
        // The panic hook has written its line.
        Err(Panicked { .. }) => LoopEnd::Restart,
    }
}

/// Forgets the thread's state without dropping it: after a panic its
/// machine unwound part-way, and a drop could run code the unwind left
/// half-done. The process ends with the restart that follows. Gives back
/// the restart's message the state held, none when no state was installed.
pub(crate) fn forget_state() -> Option<CoreRestart> {
    HOOK_STATE.with(|state| {
        let taken = state.try_borrow_mut().ok()?.take()?;
        let core_restart = taken.core_restart;
        std::mem::forget(taken);
        Some(core_restart)
    })
}

/// Runs the hook thread's message loop until `WM_QUIT` (or a `GetMessageW`
/// error) ends it, or `core_restart`. A low-level hook only fires while its installing thread
/// pumps messages, and Windows calls the hook procedure from within this
/// loop's waits, so keys are handled one at a time, in the one order the
/// thread takes them. The thread's windows are its COM apartment's hidden
/// one, whose messages are dispatched, as Microsoft requires of a
/// single-threaded apartment. It runs no other loop while the hook is
/// installed.
fn pump_messages(core_restart: CoreRestart) -> LoopEnd {
    let mut msg = MSG::default();
    loop {
        // SAFETY: `msg` is a valid, owned message buffer; a null window handle
        // retrieves messages for this thread, including the posted `WM_QUIT`.
        let result = unsafe { GetMessageW(&raw mut msg, None, 0, 0) };
        // `GetMessageW` returns 0 for WM_QUIT and -1 for an error; both end
        // the loop.
        if result.0 <= 0 {
            return LoopEnd::Quit;
        }
        #[cfg(test)]
        panic_point(PanicStage::InLoop);
        if msg.message == core_restart.number() && msg.hwnd.is_invalid() {
            return LoopEnd::Restart;
        }
        // SAFETY: `msg` is the message just taken.
        let _ = unsafe { TranslateMessage(&raw const msg) };
        // SAFETY: as above; it goes to the apartment's hidden window.
        unsafe { DispatchMessageW(&raw const msg) };
    }
}

/// The `WH_KEYBOARD_LL` procedure. Runs on the hook thread for every key
/// transition system-wide; see the crate's never-block constraint.
///
/// # Safety
///
/// Called by the operating system with `WH_KEYBOARD_LL` conventions: when
/// `code == HC_ACTION`, `lparam` points to a valid [`KBDLLHOOKSTRUCT`]. The
/// function only dereferences it in that case.
pub(crate) unsafe extern "system" fn keyboard_hook(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code == HC_ACTION.cast_signed() {
        // SAFETY: for HC_ACTION, `lparam` is a pointer to a KBDLLHOOKSTRUCT
        // owned by the OS for the duration of this call.
        let kbd = unsafe {
            &*std::ptr::with_exposed_provenance::<KBDLLHOOKSTRUCT>(lparam.0.cast_unsigned())
        };
        if transition(wparam, kbd) == KeyDecision::Swallow {
            return LRESULT(1);
        }
    }

    // SAFETY: passing the transition to the next hook in the chain with the
    // parameters we received is always sound; a null handle is accepted.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Whether one call of the procedure has handed its key to Core to send
/// again, held or deferred: a local of the call, which the fallback after a
/// panic reads (`books/dev/src/explanation/design/containment.md`, "A panic on
/// the hook's thread").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HandedToCore {
    /// Not handed: Core will never send the key.
    No,
    /// Handed: Core sends it from its unsent keys.
    Yes,
}

impl HandedToCore {
    /// What the key becomes after a panic: swallowed when Core sends it,
    /// passed otherwise.
    const fn fallback(self) -> KeyDecision {
        match self {
            Self::No => KeyDecision::Pass,
            Self::Yes => KeyDecision::Swallow,
        }
    }
}

/// Decides one transition under `catching`. A panic returns the key's
/// fallback, forgets the state and asks the loop to restart.
pub(crate) fn transition(wparam: WPARAM, kbd: &KBDLLHOOKSTRUCT) -> KeyDecision {
    let mut handed = HandedToCore::No;
    let decided = catching(PROCEDURE, || decide_transition(wparam, kbd, &mut handed));
    // The panic hook has written its line.
    decided.unwrap_or_else(|Panicked { .. }| {
        // A state is installed whenever a key is decided, so whenever one
        // panics.
        if let Some(core_restart) = forget_state() {
            // SAFETY: reads a thread-owned integer.
            let thread = unsafe { GetCurrentThreadId() };
            // SAFETY: posts to this thread's own queue, which nothing else
            // fills; refused only for a full queue, which no message of the
            // thread's own can fill. This thread writes no line, since a key
            // waits for it: the post is seen by the `panic` line before it and
            // by the lost hook that the loop it wakes then tells Core of.
            unsafe {
                let _ = PostThreadMessageW(thread, core_restart.number(), WPARAM(0), LPARAM(0));
            }
        }
        let fallback = handed.fallback();
        match fallback {
            KeyDecision::Pass => Unrecorded::PanickedPassed.note(),
            KeyDecision::Swallow => Unrecorded::PanickedSwallowed.note(),
        }
        fallback
    })
}

/// Decides one transition: the procedure's body, which notes in `handed`
/// when it hands the key to Core to send again.
fn decide_transition(
    wparam: WPARAM,
    kbd: &KBDLLHOOKSTRUCT,
    handed: &mut HandedToCore,
) -> KeyDecision {
    let received = Received::of(
        wparam.0,
        (kbd.vkCode, kbd.scanCode, kbd.flags.0),
        kbd.dwExtraInfo,
        cfg!(debug_assertions),
    );
    let raw = || crate::records::Raw {
        message: wparam.0,
        vk: kbd.vkCode,
        scan: kbd.scanCode,
        flags: kbd.flags.0,
        time: kbd.time,
        extra: kbd.dwExtraInfo,
    };
    HOOK_STATE.with(|state| {
        // A key delivered while another is still being handled, should a
        // post ever dispatch sent messages, passes through untouched
        // rather than panicking on the borrow, which would abort.
        let Ok(mut state) = state.try_borrow_mut() else {
            Unrecorded::DuringAnother.note();
            return KeyDecision::Pass;
        };
        let Some(state) = state.as_mut() else {
            Unrecorded::WithNoState.note();
            return KeyDecision::Pass;
        };
        let raw = state.records.is_some().then(raw);
        let Received::Key(event) = received else {
            record(state, raw, || crate::records::Decided::Undecided(unix_us()));
            // The control protocol's `InjectFault { fault: PanicHook }`: a
            // debug build panics at the key's tag before deciding the key, so
            // that it is not handed to Core and passes, its record pushed.
            assert!(
                received != Received::Fault,
                "the keyboard hook's fault: a panic on purpose"
            );
            return KeyDecision::Pass;
        };
        decide_reading(state, event, kbd.dwExtraInfo, raw, handed)
    })
}

/// What the decision of a key reads on the hook thread: each a local read,
/// taking no lock.
struct LiveReads<'a> {
    table: &'a TableInForce,
    foreground: &'a ForegroundView,
    front: fn() -> HWND,
    alts: fn() -> AltsDown,
    composes: fn(&typed::Typing, HWND, Option<HookForeground>) -> bool,
    typing: &'a typed::Typing,
    stamp: &'a StampReader,
    counter: fn() -> u64,
}

impl KeyReads for LiveReads<'_> {
    type Missed = Infallible;
    type Table<'a>
        = Arc<HookTable>
    where
        Self: 'a;

    fn table(&self) -> Result<Arc<HookTable>, Self::Missed> {
        Ok(self.table.get())
    }

    fn now(&self) -> Result<u64, Self::Missed> {
        Ok(unix_us())
    }

    fn view(&self) -> Result<Option<HookForeground>, Self::Missed> {
        Ok(self.foreground.get())
    }

    fn alts_down(&self) -> Result<AltsDown, Self::Missed> {
        Ok((self.alts)())
    }

    fn front(&self) -> Result<isize, Self::Missed> {
        Ok((self.front)().0.addr().cast_signed())
    }

    fn composes(&self, front: WindowHandle, view: HookForeground) -> Result<bool, Self::Missed> {
        let composes = (self.composes)(self.typing, as_windows(front.into()), Some(view));
        Ok(composes)
    }

    fn num_lock(&self) -> Result<bool, Self::Missed> {
        Ok(num_lock_on())
    }

    /// One relaxed load, and the counter only while Core's thread is busy
    /// (`books/dev/src/explanation/design/containment.md`, "Keys around a
    /// stuck Core").
    fn core(&self) -> Result<CoreReading, Self::Missed> {
        Ok(CoreReading::of(self.stamp.read(), self.counter))
    }

    fn frequency(&self) -> NonZeroU64 {
        verbatim_process::clock::frequency()
    }
}

/// The window [`KeyReads::front`] named, as Windows takes it.
fn as_windows(window: isize) -> HWND {
    HWND(std::ptr::without_provenance_mut(window.cast_unsigned()))
}

/// Reports what a key press that reaches the application, now or once
/// deferred, did: the text it types, or, for a key that types nothing and
/// may have edited the text ([`PressReport::TranslatedOrPassed`]), that it
/// was passed. `foreground` is Core's view and the window in front, when
/// it was read for the key's permit. Ports that take no typing, Core's,
/// are told nothing, and the key is not translated for them.
fn report_passed(
    state: &mut HookState,
    (vk, scan_code): (u16, u32),
    key_seq: KeySeq,
    typing: PressReport,
    pressed_at_us: u64,
    (view, window): (Option<HookForeground>, Option<HWND>),
) {
    if !state.ports.takes_typing() {
        return;
    }
    let deferred: Vec<(u16, bool)> = state.keys.machine().deferred_transitions().collect();
    let front = state.front;
    let typed = state.typing.translate(
        (vk, scan_code),
        &deferred,
        (|| window.unwrap_or_else(front), view),
    );
    if let Some(Typed::Text(text)) = typed {
        state.ports.report(KeyReport::Typed {
            key_seq,
            text,
            pressed_at_us,
        });
        return;
    }
    if typing == PressReport::TranslatedOrPassed {
        state.ports.report(KeyReport::Passed {
            key_seq,
            pressed_at_us,
        });
    }
    // A control character ends the word after what else the key did.
    if typed == Some(Typed::Control) {
        state.ports.report(KeyReport::Control {
            key_seq,
            pressed_at_us,
        });
    }
}

/// Reports a gesture's mask, if it has one, after the gesture: the unknown
/// key pressed and released, from its places among the unsent keys, sent on as
/// any deferred transition.
fn report_mask(state: &mut HookState, mask: Option<(u32, u32)>) {
    let Some((press, release)) = mask else {
        return;
    };
    for (sequence, pressed) in [(press, true), (release, false)] {
        state.ports.report(KeyReport::Deferred {
            stroke: Stroke {
                vk: VK_MASK,
                scan_code: 0,
                extended: false,
                sequence,
            },
            pressed,
        });
    }
}

/// The Alt keys physically down, read from the asynchronous key state,
/// which a low-level hook sees updated for every key before the one it is
/// deciding.
fn alts_down() -> AltsDown {
    // SAFETY: GetAsyncKeyState takes any virtual-key code.
    let down = |vk: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(vk.0)) } < 0;
    AltsDown {
        left: down(VK_LMENU),
        right: down(VK_RMENU),
    }
}

/// Whether Num Lock is on, which decides what the numpad's operator keys
/// are: the keyboard's own state, read locally before each key.
fn num_lock_on() -> bool {
    // SAFETY: GetKeyState takes any virtual-key code.
    let state = unsafe { GetKeyState(i32::from(VK_NUMLOCK.0)) };
    state & 1 != 0
}

/// Reports a transition deferred behind a held key, as `stroke`, after what
/// the key did, so that whoever passes it on has been told of it first.
fn report_deferred(state: &mut HookState, stroke: Option<Stroke>, pressed: bool) {
    if let Some(stroke) = stroke {
        state.ports.report(KeyReport::Deferred { stroke, pressed });
    }
}

/// Reports a lock key reaching the operating system, key `key_seq`, for
/// its new state to be announced, as NVDA announces it.
fn report_toggle(state: &mut HookState, toggle: verbatim_input::ToggleKey, key_seq: KeySeq) {
    state.ports.report(KeyReport::Gesture {
        gesture: verbatim_input::state::RaisedGesture {
            gesture: toggle.gesture(),
        },
        key_seq,
        pressed_at_us: unix_us(),
    });
}

/// Has one key transition decided ([`KeyDecider::decide`]), carries out its
/// effect on speech, and reports what it caused, each report carrying the
/// key's number; `extra_info` is the key event's own.
#[cfg(test)]
pub(crate) fn decide(state: &mut HookState, event: KeyEvent, extra_info: usize) -> KeyDecision {
    decide_reading(state, event, extra_info, None, &mut HandedToCore::No)
}

/// Pushes the record of a key received as `raw`, decided as `decided` says,
/// asked only while the run is recorded: before anything the key posts to Core,
/// so that its `key` line, which Core's shell writes as it drains the records
/// once it has an item of its port, before that item's `take`, comes before
/// Core's `take` of any of its posts.
fn record(
    state: &mut HookState,
    raw: Option<crate::records::Raw>,
    decided: impl FnOnce() -> crate::records::Decided,
) {
    if let (Some(raw), Some(records)) = (raw, state.records.as_mut()) {
        match records.push(raw, decided()) {
            Filled::Half => state.ports.records_half_full(),
            Filled::NotHalf => {}
        }
    }
}

/// Where the hook's panic point stands, for the tests of the procedure's
/// fallback: before or after the key's post to Core.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanicStage {
    BeforePost,
    AfterPost,
    InLoop,
}

/// The hook's panic point's subject: the thread whose key it is, since the
/// tests of one binary run on many, and the stage.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PanicPoint {
    pub(crate) thread: std::thread::ThreadId,
    pub(crate) stage: PanicStage,
}

/// Panics where a test armed the hook's panic point; never outside tests.
#[cfg(test)]
fn panic_point(stage: PanicStage) {
    let subject = PanicPoint {
        thread: std::thread::current().id(),
        stage,
    };
    let armed = verbatim_faults::hit(verbatim_faults::Fault::HookPanics, &subject);
    assert!(!armed, "the hook's panic point, {stage:?}");
}

/// [`decide`], recording the key as received, `raw`, with what the
/// decision read ([`record`]), while the run is recorded; `extra_info` is
/// the key event's own. A key held or deferred is noted in `handed` once it
/// is handed to Core.
fn decide_reading(
    state: &mut HookState,
    event: KeyEvent,
    extra_info: usize,
    raw: Option<crate::records::Raw>,
    handed: &mut HandedToCore,
) -> KeyDecision {
    // Whether either Alt key is down is the machine's to keep; its
    // change is reported ahead of what the key did.
    let alt_was = state.keys.machine().alt_down();
    let reads = LiveReads {
        table: &state.table,
        foreground: &state.foreground,
        front: state.front,
        alts: state.alts,
        composes: state.composes,
        typing: &state.typing,
        stamp: &state.stamp,
        counter: state.counter,
    };
    let Ok(decided) = state.keys.decide((event, extra_info), &reads);
    let decided = match decided {
        Decided::PassedOn => {
            record(state, raw, || crate::records::Decided::PassedOn(unix_us()));
            return KeyDecision::Pass;
        }
        Decided::Key(decided) => decided,
    };
    let key_seq = decided.key;
    let stroke = |sequence| Stroke {
        vk: event.vk,
        scan_code: event.scan_code,
        extended: event.extended,
        sequence,
    };
    let alt_down = state.keys.machine().alt_down();
    if alt_down != alt_was {
        state.ports.report(KeyReport::Alt { down: alt_down });
    }
    let speech = decided.decision.speech.map(|effect| ToldSpeech {
        effect,
        post: state.ports.speech(effect, key_seq),
    });
    record(state, raw, || crate::records::Decided::Machine {
        seq: key_seq,
        at: decided.at_us,
        named: decided.named(),
        speech,
        read: decided.read,
    });
    #[cfg(test)]
    panic_point(PanicStage::BeforePost);
    state.ports.decided(&decided);
    if matches!(
        decided.decision.verdict(),
        Verdict::Hold(_) | Verdict::Defer(_)
    ) {
        *handed = HandedToCore::Yes;
    }
    #[cfg(test)]
    panic_point(PanicStage::AfterPost);
    let told = decided.told();
    let (at_us, read) = (decided.at_us, decided.read);
    match decided.decision.act {
        Act::Swallowed => {}
        Act::Gesture { gesture, mask } => {
            state.ports.report(KeyReport::Gesture {
                gesture,
                key_seq,
                pressed_at_us: unix_us(),
            });
            report_mask(state, mask);
        }
        Act::Held { gesture, place } => state.ports.report(KeyReport::Held {
            gesture,
            key_seq,
            pressed_at_us: unix_us(),
            stroke: stroke(place),
        }),
        Act::Reaches {
            place,
            observed,
            typing,
            toggle,
        } => {
            if let Some(observed) = observed {
                state.ports.report(KeyReport::Observed {
                    gesture: observed,
                    key_seq,
                    pressed_at_us: unix_us(),
                });
            }
            if typing != PressReport::Nothing {
                report_passed(
                    state,
                    (event.vk, event.scan_code),
                    key_seq,
                    typing,
                    at_us,
                    (read.view, read.window.map(as_windows)),
                );
            }
            report_deferred(state, place.map(stroke), event.pressed);
            if let Some(toggle) = toggle {
                report_toggle(state, toggle, key_seq);
            }
        }
        Act::Shared { place } => report_deferred(state, place.map(stroke), event.pressed),
    }
    // A harness's stroke is complete with its last key event: say
    // so behind everything the stroke caused.
    if let Some(numbered) = u64::try_from(extra_info)
        .ok()
        .and_then(verbatim_input::harness::decode)
        && numbered.last
    {
        state.ports.report(KeyReport::Handled(numbered.number));
    }
    told
}

#[cfg(test)]
mod measure;
#[cfg(test)]
mod panic_tests;
#[cfg(test)]
mod replay_tests;
#[cfg(test)]
mod tests;
