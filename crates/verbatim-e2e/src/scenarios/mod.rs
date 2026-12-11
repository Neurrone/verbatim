//! The registered scenarios' actual setup, body, and teardown logic, one
//! module per scenario. [`crate::registry::SCENARIOS`] is what wires each of
//! these into a named, grouped [`crate::registry::ScenarioDef`]; the
//! `#[test]`s in `crates/verbatim-e2e/tests/e2e.rs` call
//! [`crate::registry::run_named`] with the matching name, rather than
//! calling into these modules directly.
//!
//! Every assertion is exact ([`crate::speech`]): every utterance, in order,
//! with nothing else in between, and each scenario's body is followed by
//! the registry's assertion that nothing more was said.

use std::io;

use crate::registry::ScenarioState;
use crate::scenario::{Scenario, harness_marker};

pub(crate) mod alt_tab_switcher;
pub(crate) mod background_progress_bar;
pub(crate) mod caret_keys;
pub(crate) mod controlled_list_selections;
pub(crate) mod crash_recovery;
pub(crate) mod demo_notepad_editing;
pub(crate) mod demo_review_cursor;
pub(crate) mod demo_say_all;
pub(crate) mod demo_settings_dialog_keys;
pub(crate) mod demo_terminal_session;
pub(crate) mod document_keys;
pub(crate) mod editing;
pub(crate) mod event_recorder;
pub(crate) mod explorer_folder_window;
pub(crate) mod foreground_progress_bar;
pub(crate) mod lock_key_announcements;
pub(crate) mod measure;
pub(crate) mod menu_and_settings_dialog;
pub(crate) mod menu_end_over_a_hung_window;
pub(crate) mod mockapp;
pub(crate) mod msaa_flood_then_focus;
pub(crate) mod notepad_say_all;
pub(crate) mod notepad_spelling_errors;
pub(crate) mod object_navigation_over_uia;
pub(crate) mod owned_dialog_across_processes;
pub(crate) mod password;
pub(crate) mod quick_link_menu;
pub(crate) mod quit_inside_a_file_dialog;
pub(crate) mod quit_inside_a_modal_dialog;
pub(crate) mod quit_inside_the_remove_theme_confirmation;
pub(crate) mod quit_inside_the_verbatim_menu;
pub(crate) mod rapid_tabbing_in_settings;
pub(crate) mod read_only_field_typing;
pub(crate) mod return_from_a_held_application;
pub(crate) mod review_cursor;
pub(crate) mod review_dead_object;
pub(crate) mod review_words;
pub(crate) mod second_application_and_verbatim_menu;
pub(crate) mod selection_keys;
pub(crate) mod settings_combo_box_expanded;
pub(crate) mod settings_dialog_keys;
pub(crate) mod settings_search_suggestions_reentered;
pub(crate) mod speak_time_and_date;
pub(crate) mod spelling_errors;
pub(crate) mod stale_focus_behind_a_caret_key;
pub(crate) mod switch_to_onecore;
pub(crate) mod system_information_tree;
pub(crate) mod table_cells;
pub(crate) mod terminal;
pub(crate) mod terminal_commands;
pub(crate) mod terminal_editing;
pub(crate) mod terminal_flood;
pub(crate) mod terminal_key_timing;
pub(crate) mod terminal_lists;
pub(crate) mod terminal_overflow;
pub(crate) mod terminal_pager;
pub(crate) mod terminal_progress;
pub(crate) mod terminal_review_grid;
pub(crate) mod terminal_screens;
pub(crate) mod terminal_settings_page;
pub(crate) mod terminal_status_bar;
pub(crate) mod terminal_typing;
pub(crate) mod terminal_windows;
pub(crate) mod text_box;
pub(crate) mod text_box_say_all;
pub(crate) mod theme_panel;
pub(crate) mod toast;
pub(crate) mod twin_item_at_a_deleted_items_ids;
pub(crate) mod typed_words;
pub(crate) mod verbatim_lifecycle;

/// What the scenario says about the desktop, which has the focus after the
/// harness minimized every window and once a dialog of Verbatim's closes:
/// the desktop's list and its focused item, which the harness reads
/// independently of Verbatim ([`Scenario::desktop_speech`]) once the
/// desktop, the window titled "Program Manager", is in the foreground. The
/// window's title is not spoken, as NVDA's captures of 2026-10-11 show for
/// both occasions. When a dialog of Verbatim's closes, Verbatim's own
/// window titled "Verbatim" can be in front for a moment first.
pub(crate) fn expect_desktop(scenario: &mut Scenario) {
    desktop_in_front(scenario);
    let desktop = scenario
        .desktop_speech()
        .expect("reads the desktop's focus");
    let desktop: Vec<&str> = desktop.iter().map(String::as_str).collect();
    scenario.speech().expect(&desktop);
}

/// Waits for the desktop to take the foreground, as every scenario's start
/// leaves it.
pub(crate) fn desktop_in_front(scenario: &mut Scenario) {
    scenario
        .wait_for_window_in_front(
            crate::scenario::DESKTOP_TITLE,
            crate::scenario::WINDOW_TIMEOUT,
        )
        .expect("the desktop takes the foreground");
}

/// No state: a setup for a scenario that needs nothing beyond Verbatim.
#[expect(
    clippy::unnecessary_wraps,
    reason = "must match ScenarioDef::setup's signature"
)]
pub(crate) fn no_setup(_scenario: &mut Scenario) -> io::Result<ScenarioState> {
    Ok(ScenarioState::None)
}

/// Nothing to restore: cleanup closes what the scenario opened.
pub(crate) fn no_teardown(_scenario: &mut Scenario, _state: ScenarioState) {}

/// How Verbatim speaks `character` on its own, as typed-character echo
/// says it: a letter or digit as itself, and the punctuation the
/// scenarios type by its name in the character table
/// (`crates/verbatim-i18n/i18n/en/verbatim.ftl`).
pub(crate) fn character_name(character: char) -> String {
    match character {
        ' ' => "space".to_owned(),
        '.' => "dot".to_owned(),
        ',' => "comma".to_owned(),
        '-' => "dash".to_owned(),
        '\\' => "backslash".to_owned(),
        other => other.to_string(),
    }
}

/// The window title Windows 11 Notepad shows for the harness document
/// `name`.
pub(crate) fn notepad_title(name: &str) -> String {
    format!("{}.txt - Notepad", harness_marker(name))
}

/// Asserts what Windows 11 Notepad says as the harness document `name`
/// comes to the foreground with its caret on `line`
/// ([`Scenario::bring_document_forward`]): the window, named with the
/// document, the text area, and the line at the caret.
pub(crate) fn expect_notepad_in_front(scenario: &mut Scenario, name: &str, line: &str) {
    let title = notepad_title(name);
    scenario
        .speech()
        .expect(&[&title, "Text editor document", line]);
}

/// Pastes the clipboard at the caret in Windows 11 Notepad with Control+V,
/// which says nothing, and waits until the harness document `name`'s title
/// marks unsaved changes: the evidence that the paste reached it.
pub(crate) fn paste_in_notepad(scenario: &mut Scenario, name: &str) {
    scenario.send_keys(&["control+v"]).expect("sends control+v");
    scenario
        .expect_unsaved(name, crate::scenario::WINDOW_TIMEOUT)
        .expect("the paste reaches the document");
}

/// Opens the Verbatim menu with Verbatim+V and asserts its announcement:
/// the popup, which the platform names "Context", with the menu role. The
/// frame that owns it takes the foreground unshown, as NVDA's does, and the
/// old app says nothing of it.
pub(crate) fn open_verbatim_menu(scenario: &mut Scenario) {
    scenario
        .send_gesture("kb:verbatim+v")
        .expect("sends the Verbatim+V gesture");
    scenario.speech().expect(&["Context menu"]);
}

/// Presses `keys` and asserts exactly `heard`.
pub(crate) fn press(scenario: &mut Scenario, keys: &str, heard: &[&str]) {
    scenario.send_keys(&[keys]).expect("sends the key");
    scenario.speech().expect(heard);
}

/// Presses `keys`, which says nothing; the next step's words show it.
pub(crate) fn press_silent(scenario: &mut Scenario, keys: &str) {
    scenario.send_keys(&[keys]).expect("sends the key");
}

/// Opens Verbatim's settings dialog from its menu and asserts that focus
/// settles on the selected category, "Speech".
pub(crate) fn open_speech_settings(scenario: &mut Scenario) {
    open_verbatim_menu(scenario);
    scenario.send_keys(&["downarrow"]).expect("sends downarrow");
    scenario.speech().expect(&["Settings... s"]);
    scenario.send_keys(&["enter"]).expect("sends enter");
    scenario.speech().expect(&[
        "Verbatim Settings: Speech dialog",
        "Categories: list Alt+c",
        "Speech 1 of 3",
    ]);
}

/// Opens `mockapp`, the scripted application staged beside Verbatim, as a
/// window titled with [`harness_marker`] of `name` holding one focused text
/// box whose one line is `line`, read over UI Automation, and waits for it
/// to take the foreground. It is the same on every machine. Returns its
/// process id.
///
/// # Errors
///
/// Returns an error if the fixture cannot be written, `mockapp` cannot be
/// started, or its window does not take the foreground.
pub(crate) fn open_text_box_app(
    scenario: &mut Scenario,
    name: &str,
    line: &str,
) -> io::Result<u32> {
    let title = harness_marker(name);
    let contents = format!(
        r#"{{
  "id": "root",
  "role": "window",
  "name": "{title}",
  "children": [
    {{
      "id": "text",
      "role": "editable_text",
      "name": "Text",
      "states": ["focusable", "focused"],
      "text": "{line}\n"
    }}
  ]
}}
"#
    );
    mockapp::open_without_input(scenario, name, &contents, "uia")
}

/// What [`open_text_box_app`]'s window says as it comes to the foreground:
/// the window, the text box, and its line.
pub(crate) fn expect_text_box_app(scenario: &mut Scenario, name: &str, line: &str) {
    let window = format!("{} window", harness_marker(name));
    scenario.speech().expect(&[&window, "Text edit", line]);
}

/// The process of the outpost watching the application `target`, as
/// Verbatim's status reports it, once it is ready.
pub(crate) fn outpost_of(scenario: &mut Scenario, target: u32) -> u32 {
    use verbatim_control::protocol::OutpostState;
    let status = scenario.status().expect("Verbatim answers Status");
    let outposts: Vec<_> = status
        .outposts
        .iter()
        .filter(|outpost| outpost.program.pid == verbatim_model::Pid(target))
        .collect();
    let [outpost] = outposts.as_slice() else {
        panic!("expected one outpost watching {target}, found {outposts:?}");
    };
    match outpost.state {
        OutpostState::Ready { outpost } => outpost.0,
        OutpostState::Starting { .. } | OutpostState::Restarting => {
            panic!("the outpost watching {target} is not ready: {outpost:?}")
        }
    }
}

/// Closes Verbatim's settings dialog with Escape and asserts that the
/// desktop, where the focus returns, is announced as NVDA announced it in
/// its capture of 2026-10-11: "Desktop list", then the focused icon, with
/// no "Program Manager".
pub(crate) fn close_settings_to_desktop(scenario: &mut Scenario) {
    scenario.send_keys(&["escape"]).expect("sends escape");
    expect_desktop(scenario);
}
