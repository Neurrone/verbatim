//! The harness's helpers for the scenario files' fixtures
//! ([`crate::scenario_file`]): the terminal a `windows-terminal` fixture
//! opens ([`terminal`]) and the Windows Forms text box of a `text-box`
//! fixture ([`text_box`]).

use crate::scenario::ScenarioRun;

pub(crate) mod terminal;
pub(crate) mod text_box;

/// Waits for the desktop to take the foreground, as every scenario's start
/// leaves it.
pub(crate) fn desktop_in_front(scenario: &mut ScenarioRun) {
    scenario
        .wait_for_window_in_front(
            crate::scenario::DESKTOP_TITLE,
            crate::scenario::WINDOW_TIMEOUT,
        )
        .expect("the desktop takes the foreground");
}
