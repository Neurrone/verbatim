//! A panic in the hook procedure (`docs/design/containment.md`, section
//! 3.3): the key's fallback, the state forgotten, and the restart asked of
//! the thread's loop.

use std::sync::Mutex;

use windows::Win32::UI::WindowsAndMessaging::{KBDLLHOOKSTRUCT_FLAGS, PM_REMOVE, PeekMessageW};

use super::tests::{holding_state, right_arrow};
use super::*;

/// The hook state of the calling thread, as the hook thread holds it, one
/// holding Right Arrow, its reports collected in `reports`.
fn install(reports: &Arc<Mutex<Vec<KeyReport>>>) -> crate::ViewPublisher {
    let (state, publisher) = holding_state(reports);
    HOOK_STATE.with(|hooked| *hooked.borrow_mut() = Some(state));
    publisher
}

/// Right Arrow's transition as Windows gives it to the procedure.
fn right_arrow_struct(pressed: bool) -> (WPARAM, KBDLLHOOKSTRUCT) {
    let event = right_arrow(pressed);
    let message = if pressed { WM_KEYDOWN } else { WM_KEYUP };
    let kbd = KBDLLHOOKSTRUCT {
        vkCode: u32::from(event.vk),
        scanCode: event.scan_code,
        flags: KBDLLHOOKSTRUCT_FLAGS(LLKHF_EXTENDED.0),
        time: 0,
        dwExtraInfo: 0,
    };
    (WPARAM(message as usize), kbd)
}

/// Whether the calling thread's queue holds the hook loop's restart,
/// taking it.
fn restart_asked() -> bool {
    let mut msg = MSG::default();
    // SAFETY: an owned buffer, for this thread's own messages.
    unsafe {
        PeekMessageW(
            &raw mut msg,
            None,
            crate::WM_CORE_RESTART,
            crate::WM_CORE_RESTART,
            PM_REMOVE,
        )
    }
    .as_bool()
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

/// Each call of the procedure starts the raw-input count again, so the
/// crossing is the eleventh transition raw input reports after it.
#[test]
fn a_call_of_the_procedure_resets_the_count() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let _publisher = install(&reports);
    let reported = |times: u32| {
        HOOK_STATE.with(|state| {
            let mut state = state.borrow_mut();
            let state = state.as_mut().unwrap();
            (0..times)
                .map(|_| state.count.reported())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(reported(10), vec![crate::count::Counted::Counted; 10]);
    let (wparam, kbd) = right_arrow_struct(false);
    let _ = transition(wparam, &kbd);
    assert_eq!(reported(10), vec![crate::count::Counted::Counted; 10]);
    assert_eq!(reported(1), vec![crate::count::Counted::Crossed]);
}

/// The crossing tells Core once that the hook appears removed, naming the
/// window in front.
#[test]
fn the_crossing_is_told_once_with_the_window_in_front() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let _publisher = install(&reports);
    for _ in 0..30 {
        counted(Ok(crate::count::RawInput::Keyboard));
    }
    counted(Ok(crate::count::RawInput::Other));
    let removed: Vec<_> = reports
        .lock()
        .unwrap()
        .iter()
        .filter(|report| matches!(report, KeyReport::AppearsRemoved { .. }))
        .cloned()
        .collect();
    assert_eq!(removed.len(), 1, "{removed:?}");
}
