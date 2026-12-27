//! A panic in the hook procedure
//! (`books/dev/src/explanation/design/containment.md`, "A panic on the hook's
//! thread"): the key's fallback, the state forgotten, and the restart asked of
//! the thread's loop; and the loop's end, which unhooks before it restarts.

use std::cell::Cell;
use std::sync::{Condvar, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use windows::Win32::UI::WindowsAndMessaging::{
    KBDLLHOOKSTRUCT_FLAGS, PM_REMOVE, PeekMessageW, WM_NULL,
};

use super::tests::{core_restart, holding_state, letter_x, right_arrow};
use super::*;

/// The hook state of the calling thread, as the hook thread holds it, one
/// holding Right Arrow, its reports collected in `reports`.
fn install(reports: &Arc<Mutex<Vec<KeyReport>>>) -> crate::ViewPublisher {
    let (state, publisher) = holding_state(reports);
    HOOK_STATE.with(|hooked| *hooked.borrow_mut() = Some(state));
    publisher
}

/// `event`'s transition as Windows gives it to the procedure.
fn as_given(event: KeyEvent) -> (WPARAM, KBDLLHOOKSTRUCT) {
    let message = if event.pressed { WM_KEYDOWN } else { WM_KEYUP };
    let flags = if event.extended { LLKHF_EXTENDED.0 } else { 0 };
    let kbd = KBDLLHOOKSTRUCT {
        vkCode: u32::from(event.vk),
        scanCode: event.scan_code,
        flags: KBDLLHOOKSTRUCT_FLAGS(flags),
        time: 0,
        dwExtraInfo: 0,
    };
    (WPARAM(message as usize), kbd)
}

/// Right Arrow's transition as Windows gives it to the procedure.
fn right_arrow_struct(pressed: bool) -> (WPARAM, KBDLLHOOKSTRUCT) {
    as_given(right_arrow(pressed))
}

/// Whether the calling thread's queue holds the hook loop's restart,
/// taking it.
fn restart_asked() -> bool {
    let mut msg = MSG::default();
    let number = core_restart().number();
    // SAFETY: an owned buffer, for this thread's own messages.
    unsafe { PeekMessageW(&raw mut msg, None, number, number, PM_REMOVE) }.as_bool()
}

/// Arms the hook's panic point on this thread's next key, `before` or
/// after its post to Core.
fn panic_at(stage: PanicStage) -> verbatim_faults::Guard {
    let thread = std::thread::current().id();
    verbatim_faults::arm(
        verbatim_faults::Fault::HookPanics,
        move |subject: &PanicPoint| subject.thread == thread && subject.stage == stage,
        1,
    )
}

/// A held key whose procedure panics before its post to Core is passed,
/// since Core will never send it; after its post it is swallowed, since
/// Core sends it from its unsent keys. Either way the state is forgotten,
/// the loop is asked to restart, and the next key passes, deciding nothing.
#[test]
fn a_panic_passes_or_swallows_as_the_key_was_handed_to_core() {
    for (stage, fallback) in [
        (PanicStage::BeforePost, KeyDecision::Pass),
        (PanicStage::AfterPost, KeyDecision::Swallow),
    ] {
        let reports = Arc::new(Mutex::new(Vec::new()));
        let _publisher = install(&reports);
        let (wparam, kbd) = right_arrow_struct(true);
        {
            let _armed = panic_at(stage);
            assert_eq!(transition(wparam, &kbd), fallback, "{stage:?}");
        }
        assert!(
            HOOK_STATE.with(|state| state.borrow().is_none()),
            "forgotten"
        );
        assert!(restart_asked(), "the loop is asked to restart");
        let (wparam, kbd) = right_arrow_struct(false);
        assert_eq!(transition(wparam, &kbd), KeyDecision::Pass, "no state");
    }
}

/// A key deferred behind a held one, its press and its release, falls
/// back as a held key does: passed when the procedure panics before its
/// post to Core, swallowed after it, since Core then sends it from its
/// unsent keys.
#[test]
fn a_deferred_transition_falls_back_as_it_was_handed_to_core() {
    for pressed in [true, false] {
        for (stage, fallback) in [
            (PanicStage::BeforePost, KeyDecision::Pass),
            (PanicStage::AfterPost, KeyDecision::Swallow),
        ] {
            let reports = Arc::new(Mutex::new(Vec::new()));
            let _publisher = install(&reports);
            let (wparam, kbd) = right_arrow_struct(true);
            assert_eq!(transition(wparam, &kbd), KeyDecision::Swallow, "held");
            if !pressed {
                let (wparam, kbd) = as_given(letter_x(true));
                assert_eq!(transition(wparam, &kbd), KeyDecision::Swallow, "deferred");
            }
            let (wparam, kbd) = as_given(letter_x(pressed));
            {
                let _armed = panic_at(stage);
                assert_eq!(
                    transition(wparam, &kbd),
                    fallback,
                    "{stage:?}, pressed {pressed}"
                );
            }
            assert!(HOOK_STATE.with(|state| state.borrow().is_none()));
            assert!(restart_asked(), "the loop is asked to restart");
        }
    }
}

/// The key the control plane sends for `InjectFault { fault: PanicHook }`,
/// its tag on a key that would be held, panics before it is decided: it
/// passes, reporting nothing, the state is forgotten, and the loop is asked
/// to restart. Its record, pushed before the panic, holds it undecided
/// with its tag.
#[test]
fn the_fault_tag_panics_before_the_key_is_decided() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let _publisher = install(&reports);
    let memory = Box::leak(Box::new(
        verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
            pid: std::num::NonZeroU32::MIN,
            generation: std::num::NonZeroU32::MIN,
        })
        .unwrap(),
    ));
    let (ring, mut records) = crate::records::ends(memory.recorder).unwrap();
    HOOK_STATE.with(|state| state.borrow_mut().as_mut().unwrap().records = Some(ring));
    let (wparam, mut kbd) = right_arrow_struct(true);
    kbd.dwExtraInfo = verbatim_input::extra::FAULT_TAG;
    assert_eq!(transition(wparam, &kbd), KeyDecision::Pass);
    assert!(reports.lock().unwrap().is_empty(), "nothing reported");
    records.drain();
    let lines = memory.written().unwrap();
    let [(kind, line), (_, counted)] = lines.as_slice() else {
        panic!("one record, and the key's fallback: {lines:?}");
    };
    assert!(counted.contains(r#""panicked_passed":1"#), "{counted}");
    let line: serde_json::Value = serde_json::from_str(line).unwrap();
    assert_eq!(*kind, "key");
    assert_eq!(line["decision"]["decision"], "undecided", "{line}");
    assert_eq!(line["extra"], verbatim_input::extra::FAULT_TAG, "{line}");
    assert!(
        HOOK_STATE.with(|state| state.borrow().is_none()),
        "forgotten"
    );
    assert!(restart_asked(), "the loop is asked to restart");
}

/// A key answered with the hook's state out of reach, and the answer after a panic,
/// are counted, and told once by the next drain of the records; one decided is not.
/// The counts are the process's, which each test has to itself.
#[test]
fn keys_the_hook_cannot_record_are_counted() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let memory = Box::leak(Box::new(
        verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
            pid: std::num::NonZeroU32::MIN,
            generation: std::num::NonZeroU32::MIN,
        })
        .unwrap(),
    ));
    let (_ring, mut records) = crate::records::ends(memory.recorder).unwrap();
    let (wparam, kbd) = right_arrow_struct(true);
    let _publisher = install(&reports);
    assert_eq!(transition(wparam, &kbd), KeyDecision::Swallow, "decided");
    HOOK_STATE.with(|state| {
        let _handling = state.borrow_mut();
        assert_eq!(transition(wparam, &kbd), KeyDecision::Pass);
    });
    for stage in [
        PanicStage::BeforePost,
        PanicStage::AfterPost,
        PanicStage::AfterPost,
    ] {
        let _publisher = install(&reports);
        let _armed = panic_at(stage);
        transition(wparam, &kbd);
    }
    for _ in 0..4 {
        assert_eq!(transition(wparam, &kbd), KeyDecision::Pass, "no state");
    }
    records.drain();
    records.drain();
    let counted = r#"{"hand":{"route":"keys_unrecorded","item":{"during_another":1,"with_no_state":4,"panicked_passed":1,"panicked_swallowed":2}}}"#;
    assert_eq!(memory.written().unwrap(), [("send", counted.to_owned())]);
}

thread_local! {
    /// Whether the loop-end test's thread has unhooked.
    static UNHOOKED: Cell<bool> = const { Cell::new(false) };
}

/// Each loop-end test's thread, once restarted, with whether it had
/// unhooked first.
static RESTARTED: Mutex<Vec<(ThreadId, bool)>> = Mutex::new(Vec::new());
/// Signalled at each restart.
static RESTART_SIGNAL: Condvar = Condvar::new();

/// The tests' restart: tells whether its thread had unhooked, then parks
/// for good, as Core's does.
fn signal_and_park() -> ! {
    let unhooked = UNHOOKED.with(Cell::get);
    RESTARTED
        .lock()
        .unwrap()
        .push((std::thread::current().id(), unhooked));
    RESTART_SIGNAL.notify_all();
    loop {
        std::thread::park();
    }
}

/// Runs the hook thread's loop and end on a thread of its own, after
/// `before` has queued its messages, and whether the thread restarted
/// having unhooked first; `None` if it did not restart within 10 seconds,
/// a bound the restart never comes near.
fn loop_end(before: impl FnOnce(CoreRestart) + Send + 'static) -> Option<bool> {
    let thread = std::thread::spawn(move || {
        let core_restart = core_restart();
        before(core_restart);
        let ended = run_loop(core_restart);
        let _ring = crate::end_thread(ended, || UNHOOKED.with(|u| u.set(true)), signal_and_park);
    })
    .thread()
    .id();
    let restarted = RESTARTED.lock().unwrap();
    let (restarted, _) = RESTART_SIGNAL
        .wait_timeout_while(restarted, Duration::from_secs(10), |restarted| {
            !restarted.iter().any(|(id, _)| *id == thread)
        })
        .unwrap();
    restarted
        .iter()
        .find(|(id, _)| *id == thread)
        .map(|(_, unhooked)| *unhooked)
}

/// Posts `message` to the calling thread's own queue.
fn post_to_self(message: u32) {
    // SAFETY: reads a thread-owned integer.
    let thread = unsafe { GetCurrentThreadId() };
    // SAFETY: posts to the calling thread's own queue.
    unsafe { PostThreadMessageW(thread, message, WPARAM(0), LPARAM(0)) }.expect("posted");
}

/// The restart message ends the loop, and the thread unhooks, then
/// restarts.
#[test]
fn the_restart_message_unhooks_then_restarts() {
    let restarted = loop_end(|core_restart| post_to_self(core_restart.number()));
    assert_eq!(restarted, Some(true), "restarted, having unhooked");
}

/// A panic in the loop ends it as the restart message does: the thread
/// unhooks, then restarts.
#[test]
fn a_panic_in_the_loop_unhooks_then_restarts() {
    let restarted = loop_end(|_| {
        let thread = std::thread::current().id();
        // Never disarmed: the thread parks for good.
        std::mem::forget(verbatim_faults::arm(
            verbatim_faults::Fault::HookPanics,
            move |subject: &PanicPoint| {
                subject.thread == thread && subject.stage == PanicStage::InLoop
            },
            1,
        ));
        post_to_self(WM_NULL);
    });
    assert_eq!(restarted, Some(true), "restarted, having unhooked");
}

/// Without a panic the same key is held, and the procedure asks nothing of
/// the loop.
#[test]
fn a_key_with_no_panic_is_held_and_asks_no_restart() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let _publisher = install(&reports);
    let (wparam, kbd) = right_arrow_struct(true);
    assert_eq!(transition(wparam, &kbd), KeyDecision::Swallow);
    assert!(HOOK_STATE.with(|state| state.borrow().is_some()));
    assert!(!restart_asked());
}
