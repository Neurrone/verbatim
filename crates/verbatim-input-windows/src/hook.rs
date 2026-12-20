//! The code that runs on the hook thread: the hook procedure, which gathers
//! each key's inputs, has the decision machine decide it, and carries out
//! its verdict, and the thread's one message loop.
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
use std::sync::Arc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VK_LMENU, VK_NUMLOCK, VK_RMENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId,
    HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED, MSG, PostThreadMessageW,
    TranslateMessage, WM_INPUT, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use verbatim_input::extra::{FAULT_TAG, passed_on_sequence, source_of};
use verbatim_input::state::{
    Act, DecisionMachine, HoldPermit, KeyInput, PressReport, VK_MASK, Verdict,
};
use verbatim_input::{FrontWindow, KeyDecision, KeyEvent};
use verbatim_model::stroke::Stroke;
use verbatim_model::{CoreReading, HookForeground, KeySeq};
use verbatim_process::guardian::page::StampReader;
use verbatim_process::panics::{Panicked, catching};

use crate::count::{Counted, RawCount, RawInput, RawInputWindow};
use crate::typed::Typed;
use crate::{CoreRestart, Effects, ForegroundView, KeyPorts, KeyReport, count, typed};

/// Per-hook-thread state reached by the hook procedure.
///
/// The hook procedure is a bare `extern "system"` function with no user
/// pointer, so it reaches its state through this thread-local. The procedure
/// only ever runs on the thread that installed the hook, so a thread-local is
/// exactly the right scope and needs no synchronization.
pub(crate) struct HookState {
    machine: DecisionMachine,
    ports: KeyPorts,
    typing: typed::Typing,
    /// The last key number given out, to a key press: this thread is the
    /// one minter of key numbers.
    last_key: KeySeq,
    /// Core's view of the foreground window ([`ForegroundView`]).
    foreground: Arc<ForegroundView>,
    /// Reads the window in front: `GetForegroundWindow`, a local read, or
    /// a fixed window in tests.
    front: fn() -> HWND,
    /// Core's busy stamp, read once for each key the machine decides.
    stamp: StampReader,
    /// Reads the performance counter the stamp is compared with, or a
    /// scripted one in tests.
    counter: fn() -> u64,
    /// The ring of key records, while the run is recorded.
    pub(crate) records: Option<crate::records::KeyRing>,
    /// Raw input's key transitions since the procedure's last call.
    pub(crate) count: RawCount,
    /// The window that takes the keyboard's raw input, whose registration
    /// follows the window in front; none when it could not be made, and
    /// the hook runs uncounted.
    pub(crate) raw_input: Option<RawInputWindow>,
    /// The message the procedure posts after a panic.
    core_restart: CoreRestart,
}

impl HookState {
    /// A hook state with nothing held, deciding with `machine`, posting
    /// `core_restart` after a panic.
    pub(crate) fn new(
        machine: DecisionMachine,
        (ports, foreground, stamp): Effects,
        typing: typed::Typing,
        core_restart: CoreRestart,
    ) -> Self {
        Self {
            machine,
            ports,
            typing,
            last_key: KeySeq::NONE_YET,
            foreground,
            front: || {
                // SAFETY: a local read with no preconditions.
                unsafe { GetForegroundWindow() }
            },
            stamp,
            // The counter counts from the system's start, so it is never
            // negative.
            counter: || u64::try_from(verbatim_process::clock::counter()).unwrap_or(0),
            records: None,
            count: RawCount::default(),
            raw_input: None,
            core_restart,
        }
    }

    /// Gives out the next key number.
    fn next_key(&mut self) -> KeySeq {
        self.last_key = KeySeq::after(self.last_key);
        self.last_key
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
/// half-done. The process ends with the restart that follows. Its raw-input
/// window, which no key's deciding touches, is dropped, so its
/// registration ends with the count. Gives back the restart's message the
/// state held, none when no state was installed.
pub(crate) fn forget_state() -> Option<CoreRestart> {
    HOOK_STATE.with(|state| {
        let mut taken = state.try_borrow_mut().ok()?.take()?;
        let core_restart = taken.core_restart;
        let raw_input = taken.raw_input.take();
        std::mem::forget(taken);
        drop(raw_input);
        Some(core_restart)
    })
}

/// The window in front changed to `front`: the raw-input registration
/// follows it ([`RawInputWindow::follow_foreground`]). A refused change is
/// not told, since the hook thread may not log; the next change decides
/// again.
pub(crate) fn follow_foreground(front: HWND) {
    HOOK_STATE.with(|state| {
        let Ok(mut state) = state.try_borrow_mut() else {
            return;
        };
        if let Some(window) = state.as_mut().and_then(|state| state.raw_input.as_mut()) {
            let _refused = window.follow_foreground(front);
        }
    });
}

/// Runs the hook thread's message loop until `WM_QUIT` (or a `GetMessageW`
/// error) ends it, or `core_restart`. A low-level hook only fires while its installing thread
/// pumps messages, and Windows calls the hook procedure from within this
/// loop's waits, so keys are handled one at a time, in the one order the
/// thread takes them. The thread's windows are its COM apartment's hidden
/// one, whose messages are dispatched, as Microsoft requires of a
/// single-threaded apartment, and the count's raw-input window. It runs no
/// other loop while the hook is installed. Each keyboard `WM_INPUT` its
/// raw-input window is posted is counted before it is dispatched, so
/// Windows' own procedure frees its data after the read. The changes of the
/// window in front, which the raw-input registration follows, are handed
/// to their procedure inside `GetMessageW`, between keys (`count`).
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
        if msg.message == WM_INPUT {
            counted(count::read(msg.lParam));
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
/// panic reads (`docs/design/containment.md`, section 3.3).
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
            // thread's own can fill.
            unsafe {
                let _ = PostThreadMessageW(thread, core_restart.number(), WPARAM(0), LPARAM(0));
            }
        }
        handed.fallback()
    })
}

/// Decides one transition: the procedure's body, which notes in `handed`
/// when it hands the key to Core to send again.
fn decide_transition(
    wparam: WPARAM,
    kbd: &KBDLLHOOKSTRUCT,
    handed: &mut HandedToCore,
) -> KeyDecision {
    // Windows documents four key messages; a transition with any other,
    // or a virtual-key code beyond 16 bits, which no documented code
    // is, is not decided, and passes on untouched.
    let pressed = u32::try_from(wparam.0)
        .ok()
        .and_then(|message| match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => Some(true),
            WM_KEYUP | WM_SYSKEYUP => Some(false),
            _undocumented => None,
        });
    let event = pressed
        .zip(u16::try_from(kbd.vkCode).ok())
        .map(|(pressed, vk)| KeyEvent {
            vk,
            scan_code: kbd.scanCode,
            extended: kbd.flags.contains(LLKHF_EXTENDED),
            injected: kbd.flags.contains(LLKHF_INJECTED),
            pressed,
        });

    // Read only while the run is recorded: the clock read is the
    // record's alone.
    let raw = || crate::records::Raw {
        vk: kbd.vkCode,
        scan: kbd.scanCode,
        flags: kbd.flags.0,
        time: kbd.time,
        extra: kbd.dwExtraInfo,
        arrived: verbatim_process::clock::now_us(),
    };
    HOOK_STATE.with(|state| {
        // A key delivered while another is still being handled, should a
        // post ever dispatch sent messages, passes through untouched
        // rather than panicking on the borrow, which would abort.
        let Ok(mut state) = state.try_borrow_mut() else {
            return KeyDecision::Pass;
        };
        let Some(state) = state.as_mut() else {
            return KeyDecision::Pass;
        };
        // Each call starts the raw-input count again.
        state.count.called();
        let raw = state.records.is_some().then(raw);
        // The control protocol's `InjectFault { fault: PanicHook }`: a
        // debug build panics at the key's tag before deciding the key, so
        // that it is not handed to Core and passes. Recorded first as a key
        // not decided, its tag in its record. A release build reads no tag
        // that any program could send.
        let fault = cfg!(debug_assertions) && kbd.dwExtraInfo == FAULT_TAG;
        if fault {
            record(state, raw, crate::records::Decided::Undecided);
        }
        assert!(!fault, "the keyboard hook's fault: a panic on purpose");
        if let Some(event) = event {
            decide_reading(state, event, (kbd.scanCode, kbd.dwExtraInfo), raw, handed)
        } else {
            record(state, raw, crate::records::Decided::Undecided);
            KeyDecision::Pass
        }
    })
}

/// Counts a `WM_INPUT` read as `read`: a keyboard's transition adds one,
/// and the crossing tells Core the hook appears removed, with the window
/// in front and its process; an input that could not be read is told once.
pub(crate) fn counted(read: windows::core::Result<RawInput>) {
    HOOK_STATE.with(|state| {
        let Ok(mut state) = state.try_borrow_mut() else {
            return;
        };
        let Some(state) = state.as_mut() else {
            return;
        };
        match read {
            Ok(RawInput::Keyboard) => {
                if state.count.reported() == Counted::Crossed {
                    let window = (state.front)();
                    let front = typed::window_handle(window).map(|_| {
                        let mut process = 0;
                        // SAFETY: a local read into this frame's integer.
                        let thread =
                            unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
                        FrontWindow {
                            window: window.0.addr().cast_signed(),
                            process: (thread != 0).then_some(process),
                        }
                    });
                    state.ports.report(KeyReport::AppearsRemoved {
                        transitions: count::APPEARS_REMOVED,
                        front,
                    });
                }
            }
            Ok(RawInput::Other) => {}
            Err(error) => {
                if state.count.unread() {
                    state.ports.report(KeyReport::RawInputUnread {
                        os_error: error.code().0,
                    });
                }
            }
        }
    });
}

/// What Core's `view` lets the machine do with a key of virtual-key code
/// `vk`, and the window in front when it was read for that, by
/// [`HoldPermit::gate`] and [`HoldPermit::for_window`]. A window whose process has higher integrity
/// than Verbatim's is one where keys may not be held, since Windows would
/// drop a key sent again to it ([`ForegroundView`]). Enter is held only in
/// a text field other than a terminal, as NVDA binds its new-line script
/// only where a new line is announced, never in a terminal (NVDA's
/// `script_caret_newLine`, `editableText.py` 208 to 238), and not while an
/// input method or a keyboard text service composes typing in the window
/// in front (`composes`), where NVDA's focus is the composition, which has
/// no new-line script (`NVDAHelper/__init__.py` 419 to 427): there it may
/// only be deferred.
fn permit(
    view: Option<HookForeground>,
    (outstanding, vk): (bool, u16),
    front: fn() -> HWND,
    composes: impl Fn(HWND) -> bool,
) -> (HoldPermit, Option<HWND>) {
    let Some(view) = HoldPermit::gate(view, outstanding) else {
        return (HoldPermit::None, None);
    };
    let window = front();
    let permit = typed::window_handle(window).map_or(HoldPermit::None, |front| {
        HoldPermit::for_window(view, front, vk, || composes(window))
    });
    (permit, Some(window))
}

/// [`permit`] for the key of virtual-key code `vk`, from Core's `view`,
/// the machine's unsent keys and the hook's translator, which knows whether an
/// input method composes in the window in front.
fn key_permit(
    state: &HookState,
    view: Option<HookForeground>,
    vk: u16,
) -> (HoldPermit, Option<HWND>) {
    permit(
        view,
        (state.machine.has_outstanding(), vk),
        state.front,
        |window| state.typing.composes(window, view),
    )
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
    let deferred: Vec<(u16, bool)> = state.machine.deferred_transitions().collect();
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

/// Reads Core's view for a key. No release reaches the hook for a key
/// down before a switch away from the user's input desktop: on the first
/// key after Core handled one, as the view's desktop part counts them,
/// the machine forgets its modifiers and its unsent keys, as Core dropped its
/// held keys (NVDA: `winAPI/secureDesktop.py` 43 to 45), all but an Alt
/// still physically down, which NVDA reads from the keyboard's state to
/// judge the task switcher (NVDA: `appModules/explorer.py` 40 to 45).
fn read_view(state: &mut HookState) -> Option<HookForeground> {
    let view = state.foreground.get();
    if let Some(view) = view {
        state.machine.desktop(view.desktop_switches, alts_down);
    }
    view
}

/// The Alt keys physically down, each as the hook names it (Right Alt
/// extended), read from the asynchronous key state, which a low-level hook
/// sees updated for every key before the one it is deciding.
fn alts_down() -> Vec<(u16, bool)> {
    [(VK_LMENU.0, false), (VK_RMENU.0, true)]
        .into_iter()
        // SAFETY: GetAsyncKeyState takes any virtual-key code.
        .filter(|&(vk, _)| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0)
        .collect()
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
            repeat: 0,
        },
        key_seq,
        pressed_at_us: unix_us(),
    });
}

/// Gathers one key transition's inputs, has the machine decide it, carries
/// out its effect on speech, and reports what it caused, each report
/// carrying the key's number; `scan_code` and `extra_info` are the key
/// event's own.
#[cfg(test)]
pub(crate) fn decide(
    state: &mut HookState,
    event: KeyEvent,
    scan_code: u32,
    extra_info: usize,
) -> KeyDecision {
    decide_reading(
        state,
        event,
        (scan_code, extra_info),
        None,
        &mut HandedToCore::No,
    )
}

/// Pushes the record of a key received as `raw`, decided as `decided`,
/// while the run is recorded: before anything the key posts, so that its
/// `key` line, which Core's shell writes as it drains the records before
/// it takes its ring, comes before the `take` of any of its posts.
fn record(
    state: &mut HookState,
    raw: Option<crate::records::Raw>,
    decided: crate::records::Decided,
) {
    if let (Some(raw), Some(records)) = (raw, state.records.as_mut()) {
        records.push(raw, decided);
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
/// decision read ([`record`]), while the run is recorded; `scan_code` and
/// `extra_info` are the key event's own. A key held or deferred is noted
/// in `handed` once it is handed to Core.
fn decide_reading(
    state: &mut HookState,
    event: KeyEvent,
    (scan_code, extra_info): (u32, usize),
    raw: Option<crate::records::Raw>,
    handed: &mut HandedToCore,
) -> KeyDecision {
    // A key Verbatim passes on, with the modifiers sent around it, goes
    // straight to the application, reading nothing: it was decided and
    // reported when it was pressed. The machine forgets its
    // unsent keys up to that place.
    if let Some(place) = passed_on_sequence(extra_info) {
        state.machine.passed_on(place);
        record(state, raw, crate::records::Decided::PassedOn);
        return KeyDecision::Pass;
    }
    // Whether either Alt key is down is the machine's to keep; its
    // change is reported ahead of what the key did.
    let alt_was = state.machine.alt_down();
    let source = source_of(extra_info);
    // The key's time, which the machine decides by. Only a passed key's
    // report reuses it; the other reports read the time again.
    let now_us = unix_us();
    let view = read_view(state);
    let (permit, window) = key_permit(state, view, event.vk);
    let num_lock = num_lock_on();
    // One relaxed load, and the counter only while Core's thread is busy
    // (`docs/design/containment.md`, section 3.1).
    let core = CoreReading::of(state.stamp.read(), state.counter);
    let decision = state.machine.on_key(KeyInput {
        event,
        now: now_us,
        num_lock,
        source,
        permit,
        // From the view alone, reading no window: a mask decided for a
        // window no longer in front is dropped by Windows or sent to the
        // new one, and every transition behind it reads the window in
        // front for its own permit, since a key is then unsent.
        may_mask: view.is_some_and(|view| view.holds_keys),
        core: core.responsiveness(verbatim_process::clock::frequency()),
    });
    let stroke = |sequence| Stroke {
        vk: event.vk,
        scan_code,
        extended: event.extended,
        sequence,
    };
    let key_seq = if event.pressed {
        state.next_key()
    } else {
        state.last_key
    };
    let verdict = decision.verdict();
    let act = match &decision.act {
        Act::Swallowed => "swallowed",
        Act::Gesture { .. } => "gesture",
        Act::Held { .. } => "held",
        Act::Reaches { .. } => "reaches",
        Act::Shared { .. } => "shared",
    };
    let decided = crate::records::Decided::Machine {
        seq: key_seq,
        passed: verdict == Verdict::Pass,
        act,
        view,
        window: window.map(|window| window.0.addr().cast_signed()),
        num_lock,
        core,
    };
    record(state, raw, decided);
    let alt_down = state.machine.alt_down();
    if alt_down != alt_was {
        state.ports.report(KeyReport::Alt { down: alt_down });
    }
    if let Some(effect) = decision.speech {
        state.ports.speech(effect, key_seq);
    }
    #[cfg(test)]
    panic_point(PanicStage::BeforePost);
    state
        .ports
        .decided(key_seq, now_us, (event, source), &decision);
    if matches!(verdict, Verdict::Hold(_) | Verdict::Defer(_)) {
        *handed = HandedToCore::Yes;
    }
    #[cfg(test)]
    panic_point(PanicStage::AfterPost);
    match decision.act {
        Act::Swallowed => {}
        Act::Gesture { gesture, mask } => {
            state.ports.report(KeyReport::Gesture {
                gesture,
                key_seq,
                pressed_at_us: unix_us(),
            });
            report_mask(state, mask);
        }
        Act::Held {
            gesture,
            key,
            place,
        } => state.ports.report(KeyReport::Held {
            gesture,
            key,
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
                    (event.vk, scan_code),
                    key_seq,
                    typing,
                    now_us,
                    (view, window),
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
    if verdict == Verdict::Pass {
        KeyDecision::Pass
    } else {
        KeyDecision::Swallow
    }
}

#[cfg(test)]
mod panic_tests;
#[cfg(test)]
mod tests;
