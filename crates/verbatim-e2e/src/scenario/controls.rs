//! What a scenario reads of a lock key or a terminal, without a key.

use std::io;
use std::time::Duration;

use super::ScenarioRun;

impl ScenarioRun {
    /// Whether the lock key `key` (such as `scrolllock`) is on, read by the
    /// agent independently of Verbatim.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn key_toggled(&mut self, key: &str) -> io::Result<bool> {
        self.agent.key_toggled(key)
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
