//! The server over recordings of real programs.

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
fn an_event_before_a_reads_calls_leaves_it_fresh() {
    let mut server = switching_windows(Some(78_884_873));
    let mut focused = |now| {
        let alpha = ElementId("7416.563885056.0".to_owned());
        let name = "HasKeyboardFocus".to_owned();
        server.property(SimTime(now), alpha, name, Access::Plain)
    };
    assert_eq!(focused(79_071_000), Ok(Value::Bool(true)));
    // Its one event since says that it is selected, which that read found.
    assert_eq!(focused(79_170_000), Ok(Value::Bool(true)));
}

/// Down Arrow moves the focus to the file `alpha`, whose read is dated by an
/// event before its focus event.
#[test]
fn the_focus_is_still_where_its_own_event_says_it_is() {
    let mut server = switching_windows(Some(78_885_510));
    let alpha = ElementId("7416.563885056.0".to_owned());
    assert_eq!(server.focused(SimTime(79_072_000)), Ok(alpha));
}

/// The window in front hides 43 ms before it is destroyed, and 2 ms before
/// another comes forward.
#[test]
fn a_hidden_window_exists_until_it_is_destroyed() {
    const FRONT: Hwnd = Hwnd(72_287_838);
    let mut server = switching_windows(Some(61_798_483));
    let front = server.foreground_window(SimTime(61_819_000));
    assert_eq!(front, Ok(Some(FRONT)));
    let mut visible = |now| {
        let window = server.window(SimTime(now), FRONT);
        window.map(|window| window.visible)
    };
    assert_eq!(visible(61_818_565), Ok(true));
    assert_eq!(visible(61_818_566), Ok(false));
    assert_eq!(server.is_window(SimTime(61_861_892), FRONT), Ok(true));
    assert_eq!(server.is_window(SimTime(61_861_893), FRONT), Ok(false));
}

/// Notepad moves its caret, which Windows tells, 10 ms before its own event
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
    assert_eq!(server.did(SimTime(32_051_054), right), Ok(()));
    let mut caret = |now| {
        let caret = server.caret(SimTime(now), ElementId("42.72877844".to_owned()));
        caret.map(|caret| caret.map(|caret| caret.at))
    };
    assert_eq!(caret(32_053_595), Ok(Some(0)));
    assert_eq!(caret(32_053_596), Ok(Some(1)));
}

/// A Down Arrow moves the caret of an edit control that then closes, so its
/// new selection was never read.
#[test]
fn a_selection_that_changed_since_its_read_is_stale() {
    const EM_GETSEL: (u32, u64) = (176, 0);
    const WM_GETTEXT: (u32, u64) = (13, 91);
    let ask = |server: &mut Server, now, (msg, wparam)| {
        let edit = Hwnd(96_732_510);
        let answer = server.message(SimTime(now), edit, msg, wparam, 0, None);
        answer.map(|answer| answer.answer)
    };
    let mut server = switching_windows(None);
    assert_eq!(ask(&mut server, 55_000_000, EM_GETSEL), Ok(0));
    assert_eq!(ask(&mut server, 55_000_000, WM_GETTEXT), Ok(90));

    let mut server = switching_windows(Some(61_794_244));
    let selection = ask(&mut server, 61_815_000, EM_GETSEL);
    assert_eq!(selection, Err(Refusal::Miss(Why::Stale)));
    let misses: Vec<_> = server.misses().iter().map(|miss| miss.step).collect();
    assert_eq!(misses, [Some(1)]);
    assert_eq!(ask(&mut server, 61_815_000, WM_GETTEXT), Ok(90));
}
