//! What a page of the settings dialog does as a control takes the focus: a test binary
//! of its own, since wxWidgets runs once per process.

#![allow(clippy::expect_used, clippy::indexing_slicing, reason = "a test")]
#![expect(unsafe_code, reason = "the test acts on the dialog's windows")]

use std::cell::RefCell;

use verbatim_config::dialog::{PageId, Shown, ToDialog};
use verbatim_gui::{GuiOutside, LoopEnd, menu};
use verbatim_model::synth::{RunningSynth, SynthId};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, SetFocus, SetKeyboardState, VK_LBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetNextDlgTabItem, GetParent, GetWindowRect, KillTimer, SWP_NOMOVE, SWP_NOZORDER, SetTimer,
    SetWindowPos,
};

thread_local! {
    /// What is done once the dialog is shown.
    static ONCE_SHOWN: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

/// A timer's procedure: does [`ONCE_SHOWN`].
unsafe extern "system" fn once_shown(_: HWND, _: u32, timer: usize, _: u32) {
    // SAFETY: no pointers; ends the timer that called this.
    let _ = unsafe { KillTimer(None, timer) };
    if let Some(act) = ONCE_SHOWN.take() {
        act();
    }
}

/// Gives `control` the focus, with the mouse's button down or up as the thread's
/// messages have it, whatever the button itself is.
fn focus(control: HWND, pressed: bool) {
    let mut keys = [0; 256];
    keys[usize::from(VK_LBUTTON.0)] = if pressed { 0x80 } else { 0 };
    // SAFETY: the array is as large as is read.
    unsafe { SetKeyboardState(&keys) }.expect("the thread's keys are set");
    // SAFETY: a window of this thread.
    unsafe { SetFocus(Some(control)) }.expect("the control takes the focus");
}

/// Where the top of `control` is on the screen.
fn top(control: HWND) -> i32 {
    let mut place = RECT::default();
    // SAFETY: a window of this thread, and a place to write to.
    unsafe { GetWindowRect(control, &raw mut place) }.expect("the control has a place");
    place.top
}

/// Where the last control of the page that is shown is: at first, once a press of the
/// mouse gave it the focus, and once the keyboard did, with the dialog at its least
/// size.
fn places_of_the_last() -> [i32; 3] {
    // SAFETY: no arguments.
    let dialog = unsafe { GetActiveWindow() };
    let next = |after| {
        // SAFETY: windows of this thread.
        unsafe { GetNextDlgTabItem(dialog, after, false) }.expect("a control to tab to")
    };
    let first = next(None);
    let on_page = std::iter::successors(Some(next(Some(first))), |control| {
        Some(next(Some(*control))).filter(|next| *next != first)
    })
    // SAFETY: as above.
    .filter(|control| unsafe { GetParent(*control) }.is_ok_and(|parent| parent != dialog));
    let last = on_page.last().expect("the page has controls");
    // SAFETY: as above. The dialog takes its least size instead.
    unsafe { SetWindowPos(dialog, None, 0, 0, 1, 1, SWP_NOMOVE | SWP_NOZORDER) }
        .expect("the dialog takes a size");
    focus(first, false);
    let at_first = top(last);
    focus(last, true);
    let pressed = top(last);
    focus(first, false);
    focus(last, false);
    [at_first, pressed, top(last)]
}

/// A page that does not fit scrolls to a control below it that takes the focus by the
/// keyboard. A click moves nothing under the mouse, whose button may be up again
/// before its press is handled.
#[test]
fn a_page_scrolls_to_the_focus_but_not_at_a_click() {
    let (handle, menu_loop) = menu();
    let shown = Shown {
        values: Vec::new(),
        choices: Vec::new(),
        synthesizer: Some(RunningSynth {
            synthesizer: SynthId::new("espeak"),
            settings: Vec::new(),
        }),
    };
    let page = PageId::audio();
    let _ = handle.tell(ToDialog::Show { page, shown }.into());
    let (tell, told) = std::sync::mpsc::channel();
    ONCE_SHOWN.set(Some(Box::new(move || {
        let _ = tell.send(places_of_the_last());
        drop(handle.end());
    })));
    let outside = GuiOutside {
        tell: Box::new(|_| {}),
        // Asked as the page is built. The main loop hears the timer, once the dialog
        // is shown.
        list_outputs: Box::new(|| {
            // SAFETY: a procedure that lives as long as the program.
            unsafe { SetTimer(None, 0, 0, Some(once_shown)) };
            Ok(verbatim_audio::ListedOutputs::default())
        }),
    };
    let ended = menu_loop.run(outside, verbatim_recording::recorder::unrecorded());
    assert_eq!(ended.expect("wxWidgets starts"), LoopEnd::Asked);
    let [at_first, pressed, tabbed] = told.recv().expect("the dialog is shown");
    assert_eq!(pressed, at_first);
    assert!(tabbed < at_first, "{tabbed} is not above {at_first}");
}
