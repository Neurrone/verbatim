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
    // It raised another event after that read ended.
    assert_eq!(focused(79_170_000), Err(Refusal::Miss(Why::Stale)));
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
