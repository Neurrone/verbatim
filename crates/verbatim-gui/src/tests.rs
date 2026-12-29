//! Exit under each menu, message boxes over the frame, and the menu's end.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::time::Instant;

use verbatim_config::gui::{MenuEnded, MenuPosted, ToGui};
use verbatim_log::LineKind;
use verbatim_test_log::{Line, logged};

use crate::gui_core::{
    Act, ModalPhase, exit_chosen, log_native_modal, native_modal_returned, native_modal_shown,
};
use crate::lifecycle::{Exit, Frame, Lifecycle, OpenSettings};
use crate::*;

/// `lines`, each as its message and its fields, `name=value`, in order, a
/// defect's after `defect: `.
fn written(lines: &[Line]) -> Vec<String> {
    let text = |line: &Line| {
        let mut text = line.message.clone();
        for (name, value) in &line.fields {
            let _ = write!(text, " {name}={value}");
        }
        if line.kind == LineKind::Defect {
            text.insert_str(0, "defect: ");
        }
        text
    };
    lines.iter().map(text).collect()
}

/// The box about to show is logged with its title, and its return with
/// the time it took, into Verbatim's log.
#[test]
fn native_modal_logs_the_title_and_the_time() {
    let ((), lines) = logged(|| {
        log_native_modal("Synthesizer Error", ModalPhase::Shown);
        log_native_modal(
            "Synthesizer Error",
            ModalPhase::Returned {
                after_us: 5_168_049,
            },
        );
    });
    assert_eq!(
        written(&lines),
        [
            "a native message box is about to show title=\"Synthesizer Error\"",
            "a native message box returned title=\"Synthesizer Error\" returned_after_ms=5168.0",
        ]
    );
}

/// Records what the GUI did, in order.
#[derive(Default)]
struct Acts(RefCell<Vec<String>>);

impl Act for Acts {
    fn focus_message_boxes(&self) {
        self.0
            .borrow_mut()
            .push("focus the message boxes".to_owned());
    }

    fn quit(&self) {
        self.0.borrow_mut().push("quit".to_owned());
    }

    fn blocked(&self) {
        self.0.borrow_mut().push("say why".to_owned());
    }
}

/// Derived from NVDA's source, not a capture:
/// on a refusal NVDA raises every blocking message box and focuses
/// the last opened (`nvda/source/gui/blockAction.py` 25-31, 100-104;
/// `gui/message.py` 819-827, the boxes in the order they were shown,
/// 771), and only then says why, delayed so that the focus does not
/// cut it.
#[test]
fn exit_refused_under_a_message_box_focuses_the_box_before_saying_why() {
    let lifecycle = Lifecycle::new();
    let shown = lifecycle.message_box_shown();
    let acts = Acts::default();
    exit_chosen(lifecycle.request_exit(), &acts);
    assert_eq!(*acts.0.borrow(), ["focus the message boxes", "say why"]);
    assert_eq!(lifecycle.message_box_closed(shown), Frame::Hide);
    let acts = Acts::default();
    exit_chosen(lifecycle.request_exit(), &acts);
    assert_eq!(*acts.0.borrow(), ["quit"]);
}

/// Every native message box blocks Exit and the settings dialog while
/// it is up, not only the boxes Rust asks for: here the Synthesizer
/// Error box the C++ layer shows over the settings dialog. Source as
/// the test above: NVDA counts every `gui.messageBox`
/// (`gui/message.py` 55-77).
#[test]
fn a_native_message_box_blocks_exit_and_settings_while_it_is_up() {
    let mut lifecycle = Lifecycle::new();
    assert_eq!(lifecycle.request_settings(), OpenSettings::Create);
    let shown = native_modal_shown(&lifecycle, "Synthesizer Error");
    assert_eq!(lifecycle.request_exit(), Exit::Blocked);
    assert_eq!(lifecycle.request_settings(), OpenSettings::Blocked);
    assert_eq!(
        native_modal_returned(&lifecycle, shown, "Synthesizer Error", 1_200_000),
        Frame::Keep,
        "the settings dialog still needs the frame"
    );
    assert_eq!(lifecycle.request_exit(), Exit::Quit);
    assert_eq!(lifecycle.request_settings(), OpenSettings::FocusExisting);
}

/// A box shown over the bare frame with another shown inside its loop,
/// as the question of an OK pressed for the user can be: the inner box's return keeps the frame,
/// which the outer box still needs, and the outer box's return hides
/// it.
#[test]
fn the_last_box_to_return_over_the_bare_frame_hides_it() {
    let lifecycle = Lifecycle::new();
    let outer = native_modal_shown(&lifecycle, "Synthesizer Error");
    let inner = native_modal_shown(&lifecycle, "Configuration File Error");
    assert_eq!(
        native_modal_returned(&lifecycle, inner, "Configuration File Error", 800_000),
        Frame::Keep
    );
    assert_eq!(
        native_modal_returned(&lifecycle, outer, "Synthesizer Error", 2_000_000),
        Frame::Hide
    );
}

/// The menu holds Settings, then Exit.
#[test]
fn the_menu_holds_settings_then_exit() {
    let choices: Vec<_> = menu_items().into_iter().map(|item| item.choice).collect();
    assert_eq!(choices, [ffi::MenuChoice::Settings, ffi::MenuChoice::Exit]);
}

/// Once the loop has returned and dropped its channel, a show is
/// `Ended` and an end is `Gone` at once; while it holds its channel and
/// has not run, an end waits to its deadline.
#[test]
fn a_menu_handle_after_its_loop_has_gone_is_answered_at_once() {
    let (handle, menu_loop) = menu();
    let ending = handle.end();
    assert_eq!(ending.wait(Instant::now()), MenuEnded::TimedOut);
    drop(menu_loop);
    assert_eq!(handle.tell(ToGui::Menu(MenuAt::Pointer)), MenuPosted::Ended);
    // A deadline already passed: only an end already known is `Gone`.
    assert_eq!(handle.end().wait(Instant::now()), MenuEnded::Gone);
}
