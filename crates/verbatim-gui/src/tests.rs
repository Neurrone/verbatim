//! Exit under each menu, message boxes over the frame, and the menu's end.

use std::fmt::Write as _;
use std::time::Instant;

use verbatim_log::LineKind;

use crate::gui_core::{
    Act, ModalPhase, exit_chosen, exit_only_chosen, log_native_modal, native_modal_returned,
    native_modal_shown,
};
use crate::lifecycle::OpenSettings;
use crate::lifecycle::{Exit, Frame};
use crate::*;

/// Keeps each event logged while it is the thread's subscriber, as its
/// message and fields, `name=value`, in order, a defect's after
/// `defect: `.
#[derive(Default)]
struct Lines(std::sync::Mutex<Vec<String>>);

/// One event's message and fields.
struct Line(String);

impl tracing::field::Visit for Line {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0.insert_str(0, &format!("{value:?}"));
        } else {
            let _ = write!(self.0, " {}={value:?}", field.name());
        }
    }
}

impl tracing::Subscriber for Lines {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut line = Line(String::new());
        event.record(&mut line);
        if LineKind::of(event.metadata()).0 == LineKind::Defect {
            line.0.insert_str(0, "defect: ");
        }
        self.0.lock().expect("the lines").push(line.0);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// The box about to show is logged with its title, and its return with
/// the time it took, into Verbatim's log.
#[test]
fn native_modal_logs_the_title_and_the_time() {
    let lines = std::sync::Arc::new(Lines::default());
    tracing::subscriber::with_default(std::sync::Arc::clone(&lines), || {
        log_native_modal("Remove Theme", ModalPhase::Shown);
        log_native_modal("Remove Theme", ModalPhase::Returned { after_ms: 5_168 });
    });
    assert_eq!(
        *lines.0.lock().expect("the lines"),
        [
            "a native message box is about to show title=\"Remove Theme\"",
            "a native message box returned title=\"Remove Theme\" returned_after_ms=5168",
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

    fn raise(&self, event: GuiEvent) {
        self.0.borrow_mut().push(format!("{event:?}"));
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
    assert_eq!(
        *acts.0.borrow(),
        ["focus the message boxes", "BlockedByMessageBox"]
    );
    assert_eq!(lifecycle.message_box_closed(shown), Frame::Hide);
    let acts = Acts::default();
    exit_chosen(lifecycle.request_exit(), &acts);
    assert_eq!(*acts.0.borrow(), ["QuitRequested"]);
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
        native_modal_returned(&lifecycle, shown, "Synthesizer Error", 1_200),
        Frame::Keep,
        "the settings dialog still needs the frame"
    );
    assert_eq!(lifecycle.request_exit(), Exit::Quit);
    assert_eq!(lifecycle.request_settings(), OpenSettings::FocusExisting);
}

/// The system's file dialog blocks as a message box does: NVDA shows
/// its one file dialog (`gui/addonStoreGui/controls/storeDialog.py`
/// 446-455) through `displayDialogAsModal`, which it counts as a
/// message box (`gui/message.py` 77-78).
#[test]
fn exit_is_refused_behind_the_import_file_dialog() {
    let mut lifecycle = Lifecycle::new();
    assert_eq!(lifecycle.request_settings(), OpenSettings::Create);
    let shown = native_modal_shown(&lifecycle, "Import a Theme");
    assert_eq!(lifecycle.request_exit(), Exit::Blocked);
    native_modal_returned(&lifecycle, shown, "Import a Theme", 3_000);
    assert_eq!(lifecycle.request_exit(), Exit::Quit);
}

/// A box shown over the bare frame with another shown inside its loop,
/// as a `ShowMessage` box can be over a Synthesizer Error box once the
/// settings dialog has closed: the inner box's return keeps the frame,
/// which the outer box still needs, and the outer box's return hides
/// it.
#[test]
fn the_last_box_to_return_over_the_bare_frame_hides_it() {
    let lifecycle = Lifecycle::new();
    let outer = native_modal_shown(&lifecycle, "Synthesizer Error");
    let inner = native_modal_shown(&lifecycle, "Configuration File Error");
    assert_eq!(
        native_modal_returned(&lifecycle, inner, "Configuration File Error", 800),
        Frame::Keep
    );
    assert_eq!(
        native_modal_returned(&lifecycle, outer, "Synthesizer Error", 2_000),
        Frame::Hide
    );
}

/// Exit under the exit-only menu, allowed, calls the quit once, and
/// raises no event, since that GUI has no channel for one.
#[test]
fn exit_under_the_exit_only_menu_posts_the_quit() {
    let quits = std::cell::Cell::new(0);
    exit_only_chosen(Lifecycle::new().request_exit(), &|| {
        quits.set(quits.get() + 1);
    });
    assert_eq!(quits.get(), 1);
}

/// A refused Exit under the exit-only menu, which shows no box, posts
/// no quit and is logged as a defect.
#[test]
fn a_blocked_exit_under_the_exit_only_menu_is_a_defect() {
    let lifecycle = Lifecycle::new();
    let _shown = lifecycle.message_box_shown();
    let quits = std::cell::Cell::new(0);
    let lines = std::sync::Arc::new(Lines::default());
    tracing::subscriber::with_default(std::sync::Arc::clone(&lines), || {
        exit_only_chosen(lifecycle.request_exit(), &|| quits.set(quits.get() + 1));
    });
    assert_eq!(quits.get(), 0);
    assert_eq!(
        *lines.0.lock().expect("the lines"),
        ["defect: Exit was refused under a modal box in a GUI that shows none"]
    );
}

/// The full menu's allowed Exit raises `QuitRequested`, as the old app
/// takes it.
#[test]
fn exit_under_the_full_menu_raises_quit_requested() {
    let acts = Acts::default();
    exit_chosen(Lifecycle::new().request_exit(), &acts);
    assert_eq!(*acts.0.borrow(), ["QuitRequested"]);
}

/// The exit-only menu holds Exit alone; the full menu Settings, then
/// Exit.
#[test]
fn the_exit_only_menu_holds_exit_alone() {
    let choices = |items: Vec<ffi::MenuItem>| -> Vec<ffi::MenuChoice> {
        items.into_iter().map(|item| item.choice).collect()
    };
    assert_eq!(choices(exit_only_items()), [ffi::MenuChoice::Exit]);
    assert_eq!(
        choices(full_items()),
        [ffi::MenuChoice::Settings, ffi::MenuChoice::Exit]
    );
}

/// Once the loop has returned and dropped its channel, a show is
/// `Ended` and an end is `Gone` at once; while it holds its channel and
/// has not run, an end waits to its deadline.
#[test]
fn a_menu_handle_after_its_loop_has_gone_is_answered_at_once() {
    let (handle, menu_loop) = menu();
    let ending = handle.end();
    assert_eq!(ending.wait(Instant::now()), Ended::TimedOut);
    drop(menu_loop);
    assert_eq!(handle.show(Placement::Pointer), Posted::Ended);
    // A deadline already passed: only an end already known is `Gone`.
    assert_eq!(handle.end().wait(Instant::now()), Ended::Gone);
}
