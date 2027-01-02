//! What Windows' two messages on a session's end do to the GUI's windows.

use std::cell::RefCell;
use std::time::Instant;

use verbatim_model::HIDDEN_FRAME_TITLE;
use verbatim_model::synth::{RunningSynth, SynthId};
use verbatim_settings::dialog::{Notice, PageId, Shown, ToDialog};
use verbatim_settings::gui::MenuEnded;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::UDM_GETBUDDY;
use windows::Win32::UI::WindowsAndMessaging::{
    ENDSESSION_CLOSEAPP, ENDSESSION_LOGOFF, EnumChildWindows, EnumThreadWindows, GetClassNameW,
    GetWindowTextW, IsWindow, IsWindowVisible, KillTimer, SendMessageW, SetTimer, SetWindowTextW,
    WM_ENDSESSION, WM_QUERYENDSESSION,
};
use windows::core::{BOOL, HSTRING};

use crate::faults::tests::run_again;
use crate::{Ending, GuiOutside, LoopEnd, MenuHandle, menu};

/// What is typed into the dialog and not applied.
const TYPED: &str = "37";

/// What the child does at a tick of its timer.
enum Step {
    /// It waits for this many dialogs and boxes, then asks whether the session may end
    /// and cancels that.
    Open(usize),
    /// It looks at what was open, then asks again and ends the session.
    Cancelled(Open),
    /// It looks again, then ends the GUI as Core does.
    Ended(Open),
}

/// The GUI as it was before the first question.
struct Open {
    /// The thread's top-level windows, the hidden frame first, each with whether it is
    /// visible.
    windows: Vec<(HWND, bool)>,
    /// The field that was typed into; none with no dialog.
    typed: Option<HWND>,
}

/// The child's own.
struct Child {
    step: Step,
    handle: MenuHandle,
    /// What was not as it should be.
    wrong: Vec<String>,
    ending: Option<Ending>,
}

thread_local! {
    static CHILD: RefCell<Option<Child>> = const { RefCell::new(None) };
}

unsafe extern "system" fn add(window: HWND, windows: LPARAM) -> BOOL {
    // SAFETY: the vector that the one call of this file's that has this procedure gives,
    // for as long as that call runs.
    unsafe { &mut *(windows.0 as *mut Vec<HWND>) }.push(window);
    true.into()
}

/// The windows that `enumerate` gives to [`add`].
fn listed(enumerate: impl FnOnce(LPARAM)) -> Vec<HWND> {
    let mut windows = Vec::<HWND>::new();
    enumerate(LPARAM(&raw mut windows as isize));
    windows
}

fn is_visible(window: HWND) -> bool {
    // SAFETY: no pointers; any handle may be asked about.
    unsafe { IsWindowVisible(window) }.as_bool()
}

fn class(window: HWND) -> String {
    let mut name = [0; 64];
    // SAFETY: a buffer to write to.
    let length = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..usize::try_from(length).expect("a length")])
}

fn text(window: HWND) -> String {
    let mut text = [0; 64];
    // SAFETY: a buffer to write to, and a window of this thread.
    let length = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..usize::try_from(length).expect("a length")])
}

impl Open {
    /// The thread's windows, once `count` dialogs and boxes are visible.
    fn of(count: usize) -> Option<Self> {
        // SAFETY: no arguments.
        let thread = unsafe { GetCurrentThreadId() };
        let windows = listed(|windows| {
            // SAFETY: the procedure is given the vector that it takes.
            let _ = unsafe { EnumThreadWindows(thread, Some(add), windows) };
        });
        let dialogs: Vec<HWND> = windows
            .iter()
            .copied()
            .filter(|&window| is_visible(window) && class(window) == "#32770")
            .collect();
        if dialogs.len() != count {
            return None;
        }
        let typed = dialogs
            .iter()
            .flat_map(|&dialog| {
                listed(|children| {
                    // SAFETY: as above.
                    let _ = unsafe { EnumChildWindows(Some(dialog), Some(add), children) };
                })
            })
            .find(|&child| class(child) == "msctls_updown32")
            .map(|spin| {
                // SAFETY: no pointers; a control of this thread.
                let field = unsafe { SendMessageW(spin, UDM_GETBUDDY, None, None) };
                HWND(field.0 as *mut _)
            });
        if let Some(field) = typed {
            // SAFETY: a window of this thread.
            unsafe { SetWindowTextW(field, &HSTRING::from(TYPED)) }
                .expect("the field takes a text");
        }
        let mut windows: Vec<(HWND, bool)> = windows
            .into_iter()
            .map(|window| (window, is_visible(window)))
            .collect();
        windows.sort_by_key(|&(window, _)| text(window) != HIDDEN_FRAME_TITLE);
        assert_eq!(text(windows[0].0), HIDDEN_FRAME_TITLE);
        Some(Self { windows, typed })
    }

    /// Asks each window whether the session may end, as Windows does, and then tells
    /// each whether it `ends`, adding each that refuses to `wrong`.
    fn told(&self, ends: bool, why: u32, wrong: &mut Vec<String>) {
        let why = Some(LPARAM(isize::try_from(why).expect("it fits")));
        for &(window, _) in &self.windows {
            // SAFETY: neither message has a pointer; a window that has gone fails the call.
            let may = unsafe { SendMessageW(window, WM_QUERYENDSESSION, None, why) };
            if may.0 == 0 {
                wrong.push(format!("{} {:?} refuses", class(window), text(window)));
            }
        }
        for &(window, _) in &self.windows {
            let ends = Some(WPARAM(usize::from(ends)));
            // SAFETY: as above.
            unsafe { SendMessageW(window, WM_ENDSESSION, ends, why) };
        }
    }

    /// Adds to `wrong` what is not as it was, `after` a message.
    fn changed(&self, after: &str, wrong: &mut Vec<String>) {
        for &(window, visible) in &self.windows {
            // SAFETY: no pointers; any handle may be asked about.
            if !unsafe { IsWindow(Some(window)) }.as_bool() {
                wrong.push(format!("after {after}, a window has gone"));
            } else if is_visible(window) != visible {
                let (class, text) = (class(window), text(window));
                wrong.push(format!(
                    "after {after}, {class} {text:?} was visible: {visible}"
                ));
            }
        }
        if let Some(field) = self.typed
            && text(field) != TYPED
        {
            wrong.push(format!("after {after}, the change is {:?}", text(field)));
        }
    }
}

/// The child's timer, which its boxes' loops dispatch as the main loop does.
unsafe extern "system" fn tick(_: HWND, _: u32, timer: usize, _: u32) {
    // Taken for the length of a step, in which a message sent can be followed by a tick.
    let Some(mut child) = CHILD.take() else {
        return;
    };
    child.step = match child.step {
        Step::Open(count) => match Open::of(count) {
            Some(open) => {
                open.told(false, ENDSESSION_LOGOFF, &mut child.wrong);
                Step::Cancelled(open)
            }
            None => Step::Open(count),
        },
        Step::Cancelled(open) => {
            open.changed("the cancelled end", &mut child.wrong);
            // On the standard error too, since wxWidgets' own handler ends the process.
            eprintln!("{:?}", child.wrong);
            open.told(true, ENDSESSION_CLOSEAPP, &mut child.wrong);
            Step::Ended(open)
        }
        Step::Ended(open) => {
            open.changed("the end", &mut child.wrong);
            // SAFETY: no pointers; ends the timer that called this.
            let _ = unsafe { KillTimer(None, timer) };
            child.ending = Some(child.handle.end());
            Step::Ended(open)
        }
    };
    CHILD.set(Some(child));
}

/// Windows' question whether the session may end is answered yes by every window and
/// closes none, whichever dialog or box is open, and takes no change typed and not yet
/// applied. The end itself does nothing either, and the GUI ends as asked after both, as
/// it does where Restart Manager closes the guardian, which then quits Core.
///
/// Each case is a child, this executable again, since wxWidgets runs once per process.
#[test]
fn a_sessions_end_asked_cancelled_and_come_closes_nothing_of_the_gui() {
    const CASE: &str = "VERBATIM_GUI_SESSION_END_TEST_CHILD";
    /// What the child writes at its end: wxWidgets' own handler of the session's end
    /// exits with 0 before it, as one that finds no test does.
    const ENDED: &str = "the GUI ended as asked";
    let Ok(case) = std::env::var(CASE) else {
        for case in ["dialog", "box", "dialog and box"] {
            let test = "tests::session_end::a_sessions_end_asked_cancelled_and_come_closes_nothing_of_the_gui";
            let (code, error) = run_again(test, CASE, case);
            assert_eq!(code, 0, "{case}: {error}");
            assert!(
                error.contains(ENDED),
                "{case}: the child ended early: {error}"
            );
        }
        return;
    };
    let (handle, menu_loop) = menu();
    let mut count = 0;
    if case.contains("dialog") {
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
        count += 1;
    }
    if case.contains("box") {
        let _ = handle.tell(ToDialog::Notice(Notice::SettingsFileFailed).into());
        count += 1;
    }
    CHILD.set(Some(Child {
        step: Step::Open(count),
        handle,
        wrong: Vec::new(),
        ending: None,
    }));
    // SAFETY: a procedure that lives as long as the program.
    unsafe { SetTimer(None, 0, 10, Some(tick)) };
    let outside = GuiOutside {
        tell: Box::new(|_| {}),
        list_outputs: Box::new(|| Ok(verbatim_audio::ListedOutputs::default())),
    };
    let ended = menu_loop.run(outside, verbatim_recording::recorder::unrecorded());
    assert_eq!(ended.expect("wxWidgets starts"), LoopEnd::Asked);
    let child = CHILD.take().expect("no step is under way");
    assert_eq!(child.wrong, Vec::<String>::new());
    let Step::Ended(open) = child.step else {
        panic!("the session's end was not told");
    };
    assert_eq!(open.typed.is_some(), case.contains("dialog"));
    let ending = child.ending.expect("the GUI's end was asked for");
    assert_eq!(ending.wait(Instant::now()), MenuEnded::Gone);
    eprintln!("{ENDED}");
}
