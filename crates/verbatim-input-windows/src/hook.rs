//! The code that runs on the hook thread: the hook procedure, which gathers
//! each key's inputs, has the decision machine decide it, and carries out
//! its verdict, and the thread's one message loop
//! (`books/dev/src/explanation/design/ownership.md`).
//!
//! Nothing here blocks or takes a lock: `cargo xtask ci` checks that this
//! module names nothing that does (`xtask/src/ownership.rs`, the hook
//! rule). Everything a key causes leaves through [`KeyPorts`], in the
//! order the thread handled it, and the thread numbers every key
//! press ([`KeySeq`]) in that same order.

use std::cell::RefCell;
use std::sync::Arc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VK_LMENU, VK_NUMLOCK, VK_RMENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT,
    LLKHF_EXTENDED, LLKHF_INJECTED, MSG, TranslateMessage, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};

use verbatim_input::state::{
    Act, DecisionMachine, HoldPermit, KeyInput, KeySource, PressReport, VK_MASK, Verdict,
};
use verbatim_input::{KeyDecision, KeyEvent};
use verbatim_model::stroke::Stroke;
use verbatim_model::{HookForeground, KeySeq, TraceId};

use crate::typed::Typed;
use crate::{
    Effects, ForegroundView, KeyPorts, KeyReport, OWN_INPUT_TAG, passed_on_sequence, typed,
};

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
    /// The ring of key records, while the run is recorded.
    pub(crate) records: Option<crate::records::KeyRing>,
}

impl HookState {
    /// A hook state with nothing held, deciding with `machine`.
    pub(crate) fn new(
        machine: DecisionMachine,
        (ports, foreground): Effects,
        typing: typed::Typing,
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
            records: None,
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

/// Runs the hook thread's message loop until `WM_QUIT` (or a `GetMessageW`
/// error) ends it. A low-level hook only fires while its installing thread
/// pumps messages, and Windows calls the hook procedure from within this
/// loop's waits, so keys are handled one at a time, in the one order the
/// thread takes them. The thread's only window is its COM apartment's
/// hidden one, whose messages are dispatched, as Microsoft requires of a
/// single-threaded apartment. It runs no other loop while the hook is
/// installed.
pub(crate) fn pump_messages() {
    let mut msg = MSG::default();
    loop {
        // SAFETY: `msg` is a valid, owned message buffer; a null window handle
        // retrieves messages for this thread, including the posted `WM_QUIT`.
        let result = unsafe { GetMessageW(&raw mut msg, None, 0, 0) };
        // `GetMessageW` returns 0 for WM_QUIT and -1 for an error; both end
        // the loop.
        if result.0 <= 0 {
            break;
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
        let decision = HOOK_STATE.with(|state| {
            // A key delivered while another is still being handled, should a
            // post ever dispatch sent messages, passes through untouched
            // rather than panicking on the borrow, which would abort.
            let Ok(mut state) = state.try_borrow_mut() else {
                return KeyDecision::Pass;
            };
            let Some(state) = state.as_mut() else {
                return KeyDecision::Pass;
            };
            let raw = state.records.is_some().then(raw);
            if let Some(event) = event {
                decide_reading(state, event, kbd.scanCode, kbd.dwExtraInfo, raw)
            } else {
                record(state, raw, crate::records::Decided::Undecided);
                KeyDecision::Pass
            }
        });

        if decision == KeyDecision::Swallow {
            return LRESULT(1);
        }
    }

    // SAFETY: passing the transition to the next hook in the chain with the
    // parameters we received is always sound; a null handle is accepted.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// What Core's `view` lets the machine do with a key, of virtual-key code
/// `vk`, and the window in front when it was read for that. The
/// window is read only when the view lets keys be held and either the
/// focus has text or a key waits in the machine's line (`outstanding`);
/// otherwise the permit is [`HoldPermit::None`] with no call. The view
/// applies only while the window it names is still in front: until Core
/// catches up with a change, no key is held or deferred. A window whose
/// process has higher integrity than Verbatim's is one where keys may not
/// be held, since Windows would drop a key sent again to it
/// ([`ForegroundView`]). With the view's window in front, which keys are
/// held is [`HoldPermit::in_front`]'s rule: Enter is held only in a text
/// field other than a terminal, as NVDA binds its new-line script only
/// where a new line is announced, never in a terminal (NVDA's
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
    let Some(view) =
        view.filter(|view| view.holds_keys && (view.focus_text.has_text() || outstanding))
    else {
        return (HoldPermit::None, None);
    };
    let window = front();
    let permit = if typed::window_handle(window) == view.window {
        HoldPermit::in_front(view.focus_text, vk, || composes(window))
    } else {
        HoldPermit::None
    };
    (permit, Some(window))
}

/// [`permit`] for the key of virtual-key code `vk`, from Core's `view`,
/// the machine's line and the hook's translator, which knows whether an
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
    let trace_id = TraceId::mint();
    let deferred: Vec<(u16, bool)> = state.machine.deferred_transitions().collect();
    let front = state.front;
    let typed = state.typing.translate(
        (vk, scan_code),
        &deferred,
        (|| window.unwrap_or_else(front), view),
    );
    if let Some(Typed::Text(text)) = typed {
        state.ports.report(KeyReport::Typed {
            trace_id,
            key_seq,
            text,
            pressed_at_us,
        });
        return;
    }
    if typing == PressReport::TranslatedOrPassed {
        state.ports.report(KeyReport::Passed {
            trace_id,
            key_seq,
            pressed_at_us,
        });
    }
    // A control character ends the word after what else the key did.
    if typed == Some(Typed::Control) {
        state.ports.report(KeyReport::Control {
            trace_id: TraceId::mint(),
            key_seq,
            pressed_at_us,
        });
    }
}

/// Reports a gesture's mask, if it has one, after the gesture: the unknown
/// key pressed and released, from its places in line, sent on as any
/// deferred transition.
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

/// Who sent a key, by its event's extra information.
fn source_of(extra_info: usize) -> KeySource {
    if extra_info == OWN_INPUT_TAG {
        KeySource::Own
    } else {
        KeySource::User
    }
}

/// Reads Core's view for a key. No release reaches the hook for a key
/// down before a switch away from the user's input desktop: on the first
/// key after Core handled one, as the view's desktop part counts them,
/// the machine forgets its modifiers and its line, as Core dropped its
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
        gesture: verbatim_input::state::EmittedGesture {
            trace_id: TraceId::mint(),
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
    decide_reading(state, event, scan_code, extra_info, None)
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

/// [`decide`], recording the key as received, `raw`, with what the
/// decision read ([`record`]), while the run is recorded.
fn decide_reading(
    state: &mut HookState,
    event: KeyEvent,
    scan_code: u32,
    extra_info: usize,
    raw: Option<crate::records::Raw>,
) -> KeyDecision {
    // A key Verbatim passes on, with the modifiers sent around it, goes
    // straight to the application, reading nothing: it was decided and
    // reported when it was pressed. Its place takes the line up to it.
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
    let decision = state.machine.on_key(KeyInput {
        event,
        now: now_us,
        num_lock,
        source,
        permit,
        // From the view alone, reading no window: a mask decided for a
        // window no longer in front is dropped by Windows or sent to the
        // new one, and every transition behind it reads the window in
        // front for its own permit, since the line is then not empty.
        may_mask: view.is_some_and(|view| view.holds_keys),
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
    };
    record(state, raw, decided);
    let alt_down = state.machine.alt_down();
    if alt_down != alt_was {
        state.ports.report(KeyReport::Alt { down: alt_down });
    }
    if let Some(effect) = decision.speech {
        state.ports.speech(effect, key_seq);
    }
    state
        .ports
        .decided(key_seq, now_us, (event, source), &decision);
    match decision.act {
        Act::Swallowed => {}
        Act::Gesture { gesture, mask } => {
            state.ports.report(KeyReport::Gesture {
                gesture: gesture.stamped(TraceId::mint()),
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
            gesture: gesture.stamped(TraceId::mint()),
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
                    gesture: observed.stamped(TraceId::mint()),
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
mod tests {
    use std::sync::Mutex;

    use verbatim_input::GestureMap;
    use verbatim_input::state::DecisionConfig;
    use verbatim_model::{FocusTextKind, GestureId, HookForeground, WindowHandle};

    use super::*;
    use crate::ports::Outlet;
    use crate::{PASSED_ON_TAG, passed_on_info};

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
        fn speech(&mut self, _: verbatim_input::KeySpeechEffect, _: KeySeq) {}

        fn decided(
            &mut self,
            _: KeySeq,
            _: u64,
            _: (KeyEvent, verbatim_input::KeySource),
            _: &verbatim_input::Decision,
        ) {
        }

        fn report(&mut self, report: KeyReport) {
            self.0.lock().unwrap().push(report);
        }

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

    /// A letter passed to the application is not translated for ports
    /// that take no typing, Core's, and they are told nothing of it; the
    /// old reducer's ports are told the text it typed.
    #[test]
    fn a_key_is_translated_only_for_ports_that_take_typing() {
        let reports = Arc::new(Mutex::new(Vec::new()));
        let mut state = HookState::new(
            DecisionMachine::new(DecisionConfig::default(), GestureMap::new([])),
            (Recorded::untyped(&reports), Arc::new(ForegroundView::new())),
            typed::Typing::default(),
        );
        state.front = counted_front;
        assert_eq!(
            decide(&mut state, letter_x(true), 0x2D, 0),
            KeyDecision::Pass
        );
        assert_eq!(described(&reports.lock().unwrap()), Vec::<String>::new());
        assert_eq!(FRONT_READS.with(std::cell::Cell::get), 0, "not translated");

        let mut state = HookState::new(
            DecisionMachine::new(DecisionConfig::default(), GestureMap::new([])),
            (Recorded::ports(&reports), Arc::new(ForegroundView::new())),
            typed::Typing::default(),
        );
        state.front = counted_front;
        assert_eq!(
            decide(&mut state, letter_x(true), 0x2D, 0),
            KeyDecision::Pass
        );
        assert_eq!(FRONT_READS.with(std::cell::Cell::get), 1, "translated");
    }

    /// Enter's virtual-key code, the main keyboard's and the numpad's.
    const VK_ENTER: u16 = 0x0D;

    /// The Verbatim modifier down when Core handles a switch away from
    /// the user's input desktop gets no release: the first key after the
    /// view counts the switch forms no gesture with it.
    #[test]
    fn a_switch_away_in_the_view_forgets_the_modifier_down_before_it() {
        const CAPS: u16 = 0x14;
        const V: u16 = 0x56;
        let key = |vk| KeyEvent::new(vk, false, true);
        let map = GestureMap::new([GestureId::parse("kb:v+verbatim").expect("valid id")]);
        let view = Arc::new(ForegroundView::new());
        let mut state = HookState::new(
            DecisionMachine::new(DecisionConfig::default(), map),
            (Recorded::ports(&Arc::default()), Arc::clone(&view)),
            typed::Typing::default(),
        );
        assert_eq!(decide(&mut state, key(CAPS), 0, 0), KeyDecision::Swallow);
        view.set(Some(HookForeground {
            window: WindowHandle(1),
            holds_keys: false,
            focus_text: FocusTextKind::None,
            keyboard_thread: None,
            desktop_switches: 1,
        }));
        assert_eq!(decide(&mut state, key(V), 0, 0), KeyDecision::Pass);
    }

    /// A hook state observing Escape, holding Right Arrow, whose reports
    /// are collected in `reports`, with Core's view of the window in front
    /// letting keys be held and the focus having text.
    fn holding_state(reports: &Arc<Mutex<Vec<KeyReport>>>) -> HookState {
        let right = GestureId::parse("kb:rightarrow").expect("valid id");
        let escape = GestureId::parse("kb:escape").expect("valid id");
        let map = GestureMap::new([]).with_observed([escape]).with_held([(
            right,
            verbatim_model::CaretKey {
                motion: verbatim_model::CaretMotion::NextCharacter,
                select: false,
            },
        )]);
        let sink = Arc::clone(reports);
        let foreground = Arc::new(ForegroundView::new());
        foreground.set(Some(in_front()));
        let mut state = HookState::new(
            DecisionMachine::new(DecisionConfig::default(), map),
            (Recorded::ports(&sink), foreground),
            typed::Typing::default(),
        );
        state.front = window_in_front;
        state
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
            window: WindowHandle(7),
            holds_keys: true,
            focus_text: FocusTextKind::Field,
            // SAFETY: no preconditions.
            keyboard_thread: Some(unsafe {
                windows::Win32::System::Threading::GetCurrentThreadId()
            }),
            desktop_switches: 0,
        }
    }

    /// Ports that, at each post, write the key records pushed so far, as
    /// Core's shell does once it has taken its ring, and note how many `key`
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
        fn speech(&mut self, _: verbatim_input::KeySpeechEffect, _: KeySeq) {
            self.post();
        }

        fn decided(
            &mut self,
            _: KeySeq,
            _: u64,
            _: (KeyEvent, verbatim_input::KeySource),
            _: &verbatim_input::Decision,
        ) {
            self.post();
        }

        fn report(&mut self, _: KeyReport) {
            self.post();
        }

        fn takes_typing(&self) -> bool {
            false
        }
    }

    /// A key's record is pushed before anything the key posts, so its
    /// `key` line comes before the `take` of any of its posts.
    #[test]
    fn a_keys_record_is_pushed_before_its_posts() {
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
        let foreground = Arc::new(ForegroundView::new());
        foreground.set(Some(in_front()));
        let escape_id = GestureId::parse("kb:escape").expect("valid id");
        let map = GestureMap::new([]).with_observed([escape_id]);
        let mut state = HookState::new(
            DecisionMachine::new(DecisionConfig::default(), map),
            (ports, foreground),
            typed::Typing::default(),
        );
        state.front = window_in_front;
        state.records = Some(ring);
        let escape = KeyEvent::new(0x1B, false, true).scanned(0x01);
        let raw = crate::records::Raw {
            vk: 0x1B,
            scan: 0x01,
            flags: 0,
            time: 0,
            extra: 0,
            arrived: 0,
        };
        decide_reading(&mut state, escape, 0x01, 0, Some(raw));
        let seen = seen.lock().unwrap().clone();
        assert!(!seen.is_empty(), "the key posted");
        assert!(
            seen.iter().all(|&keys| keys == 1),
            "the key's line was written before each post: {seen:?}"
        );
    }

    /// The letter X, a key neither held nor observed, pressed or released.
    fn letter_x(pressed: bool) -> KeyEvent {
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
        let mut state = holding_state(&reports);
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
            decide(&mut state, key(vk, extended, pressed), 0, 0);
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
        let mut state = holding_state(&reports);
        let escape = KeyEvent::new(0x1B, false, true).scanned(0x01);
        assert_eq!(decide(&mut state, escape, 0x01, 0), KeyDecision::Pass);
        // Escape's U+001B ends no word (Dickson, 2026-11-19).
        assert_eq!(described(&reports.lock().unwrap()), ["observed kb:escape"]);
    }

    /// Enter, held only: in a text field it is held and reported as its
    /// gesture; in a terminal, or with no text, it passes, reported as the
    /// carriage return it types and as no gesture.
    #[test]
    fn enter_is_held_in_a_field_and_typed_in_a_terminal() {
        let reports = Arc::new(Mutex::new(Vec::new()));
        let id = |raw| GestureId::parse(raw).expect("valid id");
        let sink = Arc::clone(&reports);
        let foreground = Arc::new(ForegroundView::new());
        foreground.set(Some(in_front()));
        let mut state = HookState::new(
            DecisionMachine::new(
                DecisionConfig::default(),
                GestureMap::new([]).with_held_only([id("kb:enter"), id("kb:numpadenter")].map(
                    |gesture| {
                        let key = verbatim_model::CaretKey {
                            motion: verbatim_model::CaretMotion::NewLine,
                            select: false,
                        };
                        (gesture, key)
                    },
                )),
            ),
            (Recorded::ports(&sink), foreground),
            typed::Typing::default(),
        );
        state.front = window_in_front;
        let key = |vk, extended, pressed| KeyEvent::new(vk, extended, pressed).scanned(0x1C);
        let press = |state: &mut HookState, vk, extended| {
            [true, false].map(|pressed| decide(state, key(vk, extended, pressed), 0x1C, 0))
        };
        let (swallow, pass) = (KeyDecision::Swallow, KeyDecision::Pass);
        // Enter and the numpad's Enter, each held in the field.
        assert_eq!(press(&mut state, 0x0D, false), [swallow, swallow]);
        state.machine.passed_on(1);
        assert_eq!(press(&mut state, 0x0D, true), [swallow, swallow]);
        state.machine.passed_on(2);
        // Shift+Enter, no caret key, passes as the carriage return it types.
        assert_eq!(decide(&mut state, key(0xA0, false, true), 0, 0), pass);
        assert_eq!(press(&mut state, 0x0D, false), [pass, pass]);
        assert_eq!(decide(&mut state, key(0xA0, false, false), 0, 0), pass);
        // In a terminal, or with no text, Enter passes as typed text.
        for focus_text in [FocusTextKind::Terminal, FocusTextKind::None] {
            state.foreground.set(Some(HookForeground {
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
        state.foreground.set(Some(in_front()));
        let before = reports.lock().unwrap().len();
        assert_eq!(decide(&mut state, key(0xA2, false, true), 0, 0), pass);
        assert_eq!(press(&mut state, 0x0D, false), [pass, pass]);
        assert_eq!(decide(&mut state, key(0xA2, false, false), 0, 0), pass);
        assert!(
            !reports.lock().unwrap()[before..]
                .iter()
                .any(|report| matches!(report, KeyReport::Held { .. })),
            "Control+Enter is not held"
        );
    }

    /// Enter in a field is held unless an input method or text service
    /// composes in the window in front, where it may only be deferred; a
    /// caret key is held there all the same; in a terminal Enter is never
    /// held.
    #[test]
    fn enter_is_not_held_while_an_input_method_composes() {
        const RIGHT: u16 = 0x27;
        let composing = |_| true;
        let not = |_| false;
        let field = Some(in_front());
        let terminal = Some(HookForeground {
            focus_text: FocusTextKind::Terminal,
            ..in_front()
        });
        let permit_of = |view, vk, composes: &dyn Fn(HWND) -> bool| {
            permit(view, (false, vk), window_in_front, composes).0
        };
        assert_eq!(permit_of(field, VK_ENTER, &not), HoldPermit::HoldAndDefer);
        assert_eq!(permit_of(field, VK_ENTER, &composing), HoldPermit::Defer);
        assert_eq!(
            permit_of(field, RIGHT, &composing),
            HoldPermit::HoldAndDefer
        );
        assert_eq!(permit_of(terminal, VK_ENTER, &not), HoldPermit::Defer);
        assert_eq!(permit_of(terminal, RIGHT, &not), HoldPermit::HoldAndDefer);
    }

    /// While Core's view of the window in front says keys may not be held
    /// for it, as for a window of higher integrity than Verbatim's, a caret
    /// key passes unheld and is reported observed, and no key is deferred
    /// behind a key held before the window came to the front, whose
    /// release is still held back with it.
    #[test]
    fn no_key_is_held_where_core_says_none_may_be() {
        let reports = Arc::new(Mutex::new(Vec::new()));
        let mut state = holding_state(&reports);
        assert_eq!(
            decide(&mut state, right_arrow(true), 0x4D, 0),
            KeyDecision::Swallow
        );
        state.foreground.set(Some(HookForeground {
            holds_keys: false,
            ..in_front()
        }));
        assert_eq!(
            decide(&mut state, right_arrow(false), 0x4D, 0),
            KeyDecision::Swallow
        );
        assert_eq!(
            decide(&mut state, letter_x(true), 0x2D, 0),
            KeyDecision::Pass
        );
        assert_eq!(
            decide(&mut state, right_arrow(true), 0x4D, 0),
            KeyDecision::Pass
        );
        assert_eq!(
            described(&reports.lock().unwrap()),
            ["held kb:rightarrow #1", "typed x", "observed kb:rightarrow"]
        );
        // Back at a window where keys may be held, they are held again.
        state.foreground.set(Some(in_front()));
        assert_eq!(
            decide(&mut state, right_arrow(true), 0x4D, 0),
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
        let mut state = holding_state(&reports);
        state.foreground.set(Some(HookForeground {
            window: WindowHandle(8),
            ..in_front()
        }));
        assert_eq!(
            decide(&mut state, right_arrow(true), 0x4D, 0),
            KeyDecision::Pass
        );
        state.foreground.set(None);
        assert_eq!(
            decide(&mut state, right_arrow(true), 0x4D, 0),
            KeyDecision::Pass
        );
        state.foreground.set(Some(HookForeground {
            focus_text: FocusTextKind::None,
            ..in_front()
        }));
        assert_eq!(
            decide(&mut state, right_arrow(true), 0x4D, 0),
            KeyDecision::Pass
        );
        assert_eq!(
            described(&reports.lock().unwrap()),
            [
                "observed kb:rightarrow",
                "observed kb:rightarrow",
                "observed kb:rightarrow"
            ]
        );
        state.foreground.set(Some(in_front()));
        assert_eq!(
            decide(&mut state, right_arrow(true), 0x4D, 0),
            KeyDecision::Swallow
        );
    }

    /// Right Arrow, an extended key, pressed or released.
    fn right_arrow(pressed: bool) -> KeyEvent {
        KeyEvent::new(0x27, true, pressed).scanned(0x4D)
    }

    /// A key carrying [`PASSED_ON_TAG`], a held key Verbatim passes on,
    /// passes straight through, reported to nobody, though holding is on;
    /// a key the end-to-end harness injects, with its stroke number, is the
    /// user's and is held, and its stroke's end reported behind it.
    #[test]
    fn a_key_passed_on_passes_untouched_and_a_harness_key_is_held() {
        let reports = Arc::new(Mutex::new(Vec::new()));
        let mut state = holding_state(&reports);
        assert_eq!(
            decide(&mut state, right_arrow(true), 0x4D, PASSED_ON_TAG),
            KeyDecision::Pass
        );
        assert_eq!(
            decide(&mut state, right_arrow(false), 0x4D, PASSED_ON_TAG),
            KeyDecision::Pass
        );
        assert!(reports.lock().unwrap().is_empty());
        let numbered = usize::try_from(verbatim_input::harness::encode(7, true)).unwrap();
        let injected = |pressed| right_arrow(pressed).injected();
        assert_eq!(
            decide(&mut state, injected(true), 0x4D, 0),
            KeyDecision::Swallow
        );
        assert_eq!(
            decide(&mut state, injected(false), 0x4D, numbered),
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
        let foreground = Arc::new(ForegroundView::new());
        foreground.set(Some(HookForeground {
            focus_text: FocusTextKind::None,
            ..in_front()
        }));
        let map = GestureMap::new([GestureId::parse("kb:verbatim+alt+home").expect("valid id")]);
        let mut state = HookState::new(
            DecisionMachine::new(DecisionConfig::default(), map),
            (Recorded::ports(&sink), foreground),
            typed::Typing::default(),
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
                decided.push(decide(&mut state, event, event.scan_code, extra_info));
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
        let repeats: Vec<u8> = reports
            .iter()
            .filter_map(|report| match report {
                KeyReport::Gesture { gesture, .. } => Some(gesture.repeat),
                KeyReport::Observed { .. }
                | KeyReport::Held { .. }
                | KeyReport::Deferred { .. }
                | KeyReport::Passed { .. }
                | KeyReport::Typed { .. }
                | KeyReport::Control { .. }
                | KeyReport::Alt { .. }
                | KeyReport::Handled(_) => None,
            })
            .collect();
        assert_eq!(repeats, [0, 1]);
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
        let mut state = holding_state(&reports);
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
            decided.push(decide(&mut state, event, event.scan_code, extra_info));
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
}
