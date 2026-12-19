//! What a scenario reads of a control, a caret or the machine, without a key.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::SwitcherItem;

use super::ScenarioRun;

impl ScenarioRun {
    /// Has the agent focus the foreground window's element whose UI
    /// Automation identifier is `automation_id`, injecting no input, once
    /// every utterance heard so far has been asserted; returns how many
    /// children it has, read through UI Automation, independently of
    /// Verbatim.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    ///
    /// # Panics
    ///
    /// Panics if an utterance no assertion matched is waiting.
    pub fn focus_by_automation_id(&mut self, automation_id: &str) -> io::Result<u32> {
        self.speech
            .require_all_asserted(&format!("before focusing {automation_id:?}"));
        if self.is_nvda_run() {
            self.timeline
                .push_action("focus an element by its automation id", automation_id);
        }
        self.agent.focus_by_automation_id(automation_id)
    }

    /// The name of the foreground window's element whose UI Automation
    /// identifier is `automation_id`, read by the agent through UI
    /// Automation independently of Verbatim, without focusing it.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn name_by_automation_id(&mut self, automation_id: &str) -> io::Result<String> {
        self.agent.name_by_automation_id(automation_id)
    }

    /// Of the first element the focused element controls (its UI
    /// Automation `ControllerFor` relation), the set size its first child
    /// reports (`SizeOfSet`) and the names of its first `names` children, read by the agent independently of
    /// Verbatim.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn controlled_items(&mut self, names: u32) -> io::Result<(u32, Vec<String>)> {
        self.agent.controlled_items(names)
    }

    /// Whether the lock key `key` (such as `scrolllock`) is on, read by the
    /// agent independently of Verbatim.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn key_toggled(&mut self, key: &str) -> io::Result<bool> {
        self.agent.key_toggled(key)
    }

    /// Turns the lock key `key` (such as `capslock`) on or off, as `on`
    /// says, for a teardown restoring the state a scenario found: its state
    /// is read through the agent, and when it differs the key is pressed
    /// once through the agent. Called once Verbatim has quit, so nothing
    /// swallows the press; no speech is checked, since there is none.
    ///
    /// # Errors
    ///
    /// Returns an error if a request fails.
    pub fn restore_key_toggled(&mut self, key: &str, on: bool) -> io::Result<()> {
        if self.agent.key_toggled(key)? != on {
            self.agent.send_keys(&[key.to_owned()])?;
        }
        Ok(())
    }

    /// Whether Windows' screen reader flag is set, read by the agent
    /// independently of Verbatim.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn screen_reader_flag(&mut self) -> io::Result<bool> {
        self.agent.screen_reader_flag()
    }

    /// The local time, without seconds, and the local date, in the long
    /// format, each in the user's locale formats, read by the agent
    /// independently of Verbatim; when the next minute is due within
    /// `turn_within`, read once it has turned.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn local_clock(&mut self, turn_within: Duration) -> io::Result<(String, String)> {
        self.agent.local_clock(turn_within)
    }

    /// The screen position of the character on `line` at `column`, both
    /// from zero, of the focused Win32 edit control, read by the agent as
    /// the control gives it.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn edit_character_position(&mut self, line: u32, column: u32) -> io::Result<(i32, i32)> {
        self.agent.edit_character_position(line, column)
    }

    /// The screen position of the character on `line` at `column`, both
    /// from zero, of the focused UI Automation element's text, read by the
    /// agent.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn uia_character_position(&mut self, line: u32, column: u32) -> io::Result<(i32, i32)> {
        self.agent.uia_character_position(line, column)
    }

    /// Every item of the open Alt+Tab switcher's list, read by the agent,
    /// in the list's order: each one's name, its row, column and position,
    /// each from one, and the list's size, once UI Automation's focus
    /// events show an item of the list with the focus, waited for up to
    /// `timeout`: the switcher's window is in front before its list exists.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or no item of the list has the
    /// focus within `timeout`.
    pub fn switcher_items(&mut self, timeout: Duration) -> io::Result<Vec<SwitcherItem>> {
        self.agent.switcher_items(timeout)
    }

    /// Waits up to `timeout` for the focused terminal to show `line` as its
    /// last line with anything on it, read by the agent from the terminal's
    /// own UI Automation text, its visible rows, at each change the
    /// terminal reports: evidence about the terminal that does not go
    /// through Verbatim.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, or, naming the last line
    /// shown, if `line` is not shown within `timeout`.
    pub fn wait_for_last_shown_line(&mut self, line: &str, timeout: Duration) -> io::Result<()> {
        let (met, last, element) = self.agent.wait_for_last_shown_line(line, timeout)?;
        if met {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "the terminal did not show {line:?} as its last line within {timeout:?}; \
                 its last line was {last:?}; the text: {}",
                element.as_deref().unwrap_or("not read")
            )))
        }
    }
}
