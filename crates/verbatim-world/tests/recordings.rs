//! The server over recordings of real programs.

// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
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
    clippy::unwrap_used
)]

use verbatim_world::format::{ElementId, Hwnd, Value};
use verbatim_world::{Access, Deed, Refusal, Server, SimTime, Why, World};

const SWITCHING_WINDOWS: &str = include_str!(
    "../../verbatim-core-rewrite/src/features/focus/scenarios/switching_windows/world-1.jsonl"
);

/// The recording, with Down Arrow passed to the application at `down`.
fn switching_windows(down: Option<u64>) -> Server {
    let mut server = Server::new(World::load(SWITCHING_WINDOWS).expect("the recording loads"));
    if let Some(down) = down {
        let pass = Deed::Pass {
            vk: 40,
            extended: true,
            released: false,
        };
        assert_eq!(server.did(SimTime(down), pass), Ok(()));
    }
    server
}

/// The file `alpha` gains the focus after the event that its read is dated
/// by came, and before that read's calls began.
#[test]
fn file_explorers_item_read_after_its_focus_event_is_fresh() {
    let mut server = switching_windows(Some(83_627_775));
    let mut focused = |now| {
        let alpha = ElementId("6316.431171456.0".to_owned());
        let name = "HasKeyboardFocus".to_owned();
        server.property(SimTime(now), alpha, name, Access::Plain)
    };
    assert_eq!(focused(83_871_500), Ok(Value::Bool(true)));
    // Its one event since says that it is selected, which that read found.
    assert_eq!(focused(83_950_000), Ok(Value::Bool(true)));
}

/// Down Arrow moves the focus to the file `alpha`, whose read is dated by an
/// event before its focus event.
#[test]
fn file_explorers_focus_is_on_the_item_its_own_event_names() {
    let mut server = switching_windows(Some(83_629_036));
    let alpha = ElementId("6316.431171456.0".to_owned());
    assert_eq!(server.focused(SimTime(83_871_500)), Ok(alpha));
}

/// File Explorer's item `alpha` has a newer read than the one that counts
/// as it raises an event, since that read spans a key this reader has still
/// to pass, and the event's sender still has its runtime id.
#[test]
fn an_events_sender_always_has_its_runtime_id() {
    const SELECTED: u64 = 83_934_306;
    let mut server = switching_windows(Some(83_627_775));
    let sender = ElementId("6316.431171456.0".to_owned());
    let id = server.runtime_id(SimTime(SELECTED), sender);
    assert_eq!(id, Ok(vec![6316, 431_171_456, 0]));
    assert_eq!(server.misses(), []);
}

/// The window in front hides 6 ms before it is destroyed, and 2 ms before
/// another comes forward.
#[test]
fn a_hidden_window_exists_until_it_is_destroyed() {
    const FRONT: Hwnd = Hwnd(2_032_598);
    let mut server = switching_windows(Some(66_263_675));
    let front = server.foreground_window(SimTime(66_265_400));
    assert_eq!(front, Ok(Some(FRONT)));
    let mut visible = |now| {
        let window = server.window(SimTime(now), FRONT);
        window.map(|window| window.visible)
    };
    assert_eq!(visible(66_276_710), Ok(true));
    assert_eq!(visible(66_276_711), Ok(false));
    assert_eq!(server.is_window(SimTime(66_282_936), FRONT), Ok(true));
    assert_eq!(server.is_window(SimTime(66_282_937), FRONT), Ok(false));
}

/// Notepad moves its caret, which Windows tells, 8 ms before its own event
/// says that the selection changed.
#[test]
fn a_caret_that_moved_is_found_once_its_event_tells_it() {
    let world = include_str!(
        "../../verbatim-core-rewrite/src/features/editable_text/scenarios/notepad_caret/world-1.jsonl"
    );
    let mut server = Server::new(World::load(world).expect("the recording loads"));
    let right = Deed::Pass {
        vk: 39,
        extended: true,
        released: false,
    };
    assert_eq!(server.did(SimTime(32_006_290), right), Ok(()));
    let mut caret = |now| {
        let caret = server.caret(SimTime(now), ElementId("42.56951434".to_owned()));
        caret.map(|caret| caret.map(|caret| caret.at))
    };
    assert_eq!(caret(32_008_020), Ok(Some(0)));
    assert_eq!(caret(32_008_021), Ok(Some(1)));
}

/// A Down Arrow moves the caret of an edit control that then closes, so its
/// new selection was never read.
#[test]
fn a_selection_that_changed_since_its_read_is_stale() {
    const EM_GETSEL: (u32, u64) = (176, 0);
    const WM_GETTEXT: (u32, u64) = (13, 91);
    let ask = |server: &mut Server, now, (msg, wparam)| {
        let edit = Hwnd(2_230_500);
        let answer = server.message(SimTime(now), edit, msg, wparam, 0, None);
        answer.map(|answer| answer.answer)
    };
    let mut server = switching_windows(None);
    assert_eq!(ask(&mut server, 55_000_000, EM_GETSEL), Ok(0));
    assert_eq!(ask(&mut server, 55_000_000, WM_GETTEXT), Ok(90));

    let mut server = switching_windows(Some(66_259_552));
    let selection = ask(&mut server, 66_273_000, EM_GETSEL);
    assert_eq!(selection, Err(Refusal::Miss(Why::Stale)));
    let misses: Vec<_> = server.misses().iter().map(|miss| miss.step).collect();
    assert_eq!(misses, [Some(1)]);
    assert_eq!(ask(&mut server, 66_273_000, WM_GETTEXT), Ok(90));
}

/// Notepad's document gains the focus as the setup opens it, and the
/// recorder reads it as focused 10 ms before UI Automation tells it the
/// focus event; that event is no news of the read, which stays current.
#[test]
fn a_focus_event_after_a_read_that_found_the_focus_leaves_it_fresh() {
    let world = include_str!(
        "../../verbatim-core-rewrite/src/features/editable_text/scenarios/notepad_caret/world-2.jsonl"
    );
    let mut server = Server::new(World::load(world).expect("the recording loads"));
    let document = ElementId("42.17039512".to_owned());
    let name = "HasKeyboardFocus".to_owned();
    let focused = server.property(SimTime(20_510_000), document, name, Access::Plain);
    assert_eq!(focused, Ok(Value::Bool(true)));
    assert_eq!(server.misses(), []);
}
