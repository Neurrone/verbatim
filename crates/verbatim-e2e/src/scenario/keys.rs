//! The keys and gestures a scenario sends, each a step of its own.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::ProcessState;
use verbatim_control::client::ok_or_error;
use verbatim_control::protocol::Request;

use super::{QUIT_TIMEOUT, Reader, Scenario, VerbatimRun, VerbatimState};
use crate::speech::Expected;

impl Scenario {
    /// Presses a keyboard gesture's keys through the agent, as
    /// [`Scenario::send_keys`] presses keys, once every utterance heard so
    /// far has been asserted: the Verbatim modifier as Insert, a Verbatim
    /// modifier by default and NVDA's, so `kb:verbatim+v` as `insert+v`,
    /// and `kb:numpad8` as `numpad8`
    /// ([`verbatim_control::send_keys::gesture_keys`]). The keyboard hook
    /// decides and numbers them as a person's keys, so the same gesture
    /// pressed twice within the multi-press timeout (500 ms) is a double
    /// press; in compare mode, whatever NVDA does with the keys is what
    /// the step records.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, or if the gesture is not a
    /// keyboard gesture.
    ///
    /// # Panics
    ///
    /// Panics if an utterance no assertion matched is waiting.
    pub fn send_gesture(&mut self, identifier: &str) -> io::Result<()> {
        self.speech
            .require_all_asserted(&format!("before the gesture {identifier}"));
        self.timeline.push_gesture(identifier);
        let keys =
            verbatim_control::send_keys::gesture_keys(identifier).map_err(io::Error::other)?;
        self.last_input = Some(self.agent.send_keys(&[keys])?);
        Ok(())
    }

    /// Injects real key strokes through the agent, which numbers each one,
    /// so Verbatim can say when it has handled it; each entry is a
    /// plus-joined combination such as `shift+tab`. Every utterance heard
    /// so far must have been asserted first.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    ///
    /// # Panics
    ///
    /// Panics if an utterance no assertion matched is waiting.
    pub fn send_keys(&mut self, keys: &[&str]) -> io::Result<()> {
        self.speech
            .require_all_asserted(&format!("before the keys {keys:?}"));
        self.timeline.push_keys(keys);
        let keys: Vec<String> = keys.iter().map(|key| (*key).to_owned()).collect();
        self.last_input = Some(self.agent.send_keys(&keys)?);
        Ok(())
    }

    /// [`Scenario::send_keys`] for a step whose speech is `expected`,
    /// which it then asserts ([`SpeechCollector::expect_sequence`](crate::speech::SpeechCollector::expect_sequence)): the
    /// step's leading optional utterances ([`crate::speech::optional`]) may
    /// match speech that arrived before the keys were sent, which the check
    /// before them leaves for the step
    /// ([`SpeechCollector::require_asserted_before`](crate::speech::SpeechCollector::require_asserted_before)), and match in
    /// sequence when it arrives after them.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    ///
    /// # Panics
    ///
    /// Panics if an utterance no assertion or leading optional utterance
    /// matched is waiting, or as [`SpeechCollector::expect_sequence`](crate::speech::SpeechCollector::expect_sequence) does.
    pub fn send_keys_expecting(&mut self, keys: &[&str], expected: &[Expected]) -> io::Result<()> {
        self.speech
            .require_asserted_before(&format!("before the keys {keys:?}"), expected);
        self.timeline.push_keys(keys);
        let owned: Vec<String> = keys.iter().map(|key| (*key).to_owned()).collect();
        self.last_input = Some(self.agent.send_keys(&owned)?);
        self.speech.expect_sequence(expected);
        Ok(())
    }

    /// Presses `key`, one key such as `control`, down through the agent's
    /// `PressKey` and holds it, numbered like a key stroke, so the keys sent
    /// next are pressed with it, as a person holds Control through a tab
    /// switcher; [`Scenario::release_key`] releases it. Every utterance
    /// heard so far must have been asserted first. A key still held when
    /// the body ends, passing or failing, is released then and fails the
    /// run ([`Scenario::release_held_keys`]); the agent also releases it if
    /// the connection ends first.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the key name
    /// is unknown or the key is already held.
    ///
    /// # Panics
    ///
    /// Panics if an utterance no assertion matched is waiting.
    pub fn hold_key(&mut self, key: &str) -> io::Result<()> {
        self.speech
            .require_all_asserted(&format!("before holding {key:?}"));
        self.timeline.push_keys(&[&format!("hold {key}")]);
        self.last_input = Some(self.agent.press_key(key)?);
        self.held.push(key.to_owned());
        Ok(())
    }

    /// Releases `key`, which [`Scenario::hold_key`] holds, numbered like a
    /// key stroke. Every utterance heard so far must have been asserted
    /// first.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the key is not
    /// held.
    ///
    /// # Panics
    ///
    /// Panics if an utterance no assertion matched is waiting.
    pub fn release_key(&mut self, key: &str) -> io::Result<()> {
        self.speech
            .require_all_asserted(&format!("before releasing {key:?}"));
        self.timeline.push_keys(&[&format!("release {key}")]);
        self.held.retain(|held| held != key);
        self.last_input = Some(self.agent.release_key(key)?);
        Ok(())
    }

    /// Releases every key the scenario still holds, the last pressed first,
    /// with no assertion: called as the body ends, passed or failed, and
    /// again by [`Scenario::clean_up`], so no modifier stays down. A key
    /// held at the body's end is a failure of the run, and each is
    /// returned as a problem, as is a release that fails.
    pub fn release_held_keys(&mut self) -> Vec<String> {
        let mut problems = Vec::new();
        for key in std::mem::take(&mut self.held).into_iter().rev() {
            match self.agent.release_key(&key) {
                Ok(_) => problems.push(format!(
                    "the scenario ended holding {key:?}, which was released"
                )),
                Err(error) => problems.push(format!(
                    "the scenario ended holding {key:?}, which could not be released: {error}"
                )),
            }
        }
        problems
    }

    /// Types `text` as real key presses through the agent's `TypeText`,
    /// each character mapped to its key and shift state in the foreground
    /// window's keyboard layout, and numbered like a key stroke. Every
    /// utterance heard so far must have been asserted first.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when a character
    /// cannot be typed, in which case nothing was typed.
    ///
    /// # Panics
    ///
    /// Panics if an utterance no assertion matched is waiting.
    pub fn type_text(&mut self, text: &str) -> io::Result<()> {
        self.speech
            .require_all_asserted(&format!("before typing {text:?}"));
        self.timeline.push_text(text);
        self.last_input = Some(self.agent.type_text(text)?);
        Ok(())
    }

    /// Asserts that nothing more was said: once Verbatim has handled the
    /// scenario's last injected input and is idle, every utterance it
    /// queued has been matched by an assertion
    /// ([`SpeechCollector::expect_nothing_more`](crate::speech::SpeechCollector::expect_nothing_more)). Every scenario ends with
    /// this.
    ///
    /// # Panics
    ///
    /// Panics if anything unasserted was said, or Verbatim does not become
    /// idle.
    pub fn expect_nothing_more(&mut self) {
        // Once Verbatim has exited by itself, its speech was taken to the
        // connection's end and asserted then.
        if !self.exited() {
            self.speech.expect_nothing_more(self.last_input);
        }
    }

    /// Whether Verbatim exited by itself at a step's keys
    /// ([`Scenario::send_keys_exiting`]), so that neither its focus nor
    /// its flight recorder can be dumped and it needs no quit.
    #[must_use]
    pub fn exited(&self) -> bool {
        matches!(
            self.reader,
            Reader::Verbatim(VerbatimRun {
                state: VerbatimState::Exited { .. },
                ..
            })
        )
    }

    /// [`Scenario::send_keys`] for a step that makes Verbatim exit, such as
    /// the Exit item of its menu: waits on its process handle for it to
    /// exit with code 0, then takes its speech to the connection's end,
    /// whose last utterance must be exactly `last`; what was said between
    /// the keys and it is not asserted (`books/dev/src/reference/testing.md`, "Exact
    /// assertions"). The run then asks Verbatim for nothing more and does
    /// not quit it ([`Scenario::quit_verbatim`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the keys cannot be sent, or Verbatim does not
    /// exit within the quit timeout or exits with another code.
    ///
    /// # Panics
    ///
    /// Panics if an utterance no assertion matched is waiting before the
    /// keys, the speech connection does not end, or `last` is not the last
    /// utterance.
    pub fn send_keys_exiting(&mut self, keys: &[&str], last: &str) -> io::Result<()> {
        let pid = self.pid("exit (send_keys_exiting)")?;
        self.send_keys(keys)?;
        let state = self.agent.wait_for_exit(pid, QUIT_TIMEOUT)?;
        // Gone, so nothing is left to quit; one still running is quit by
        // the run as usual.
        if let ProcessState::Exited { exit_code } = state
            && let Reader::Verbatim(run) = &mut self.reader
        {
            run.state = VerbatimState::Exited { exit_code };
        }
        match state {
            ProcessState::Exited { exit_code: Some(0) } => {}
            ProcessState::Exited { exit_code } => {
                return Err(io::Error::other(format!(
                    "Verbatim (pid {pid}) exited with {exit_code:?} after the keys {keys:?}"
                )));
            }
            ProcessState::Running => {
                return Err(io::Error::other(format!(
                    "Verbatim (pid {pid}) is still running {QUIT_TIMEOUT:?} after the keys {keys:?}"
                )));
            }
        }
        self.speech.expect_last_at_the_end(last);
        Ok(())
    }

    /// Every utterance not yet matched that was queued before Verbatim
    /// has handled the scenario's last input and is idle
    /// ([`SpeechCollector::take_until_idle`](crate::speech::SpeechCollector::take_until_idle)), for the caller to assert on.
    ///
    /// # Panics
    ///
    /// Panics if Verbatim does not become idle.
    pub fn take_until_idle(&mut self) -> Vec<crate::speech::Heard> {
        self.speech.take_until_idle(self.last_input)
    }

    /// For the measurement workloads, which assert no speech: everything
    /// Verbatim queued that no assertion matched, once it is idle after the
    /// scenario's last input, and every frame that has reached the speech
    /// connection since ([`SpeechCollector::take_all_queued`](crate::speech::SpeechCollector::take_all_queued)).
    ///
    /// # Panics
    ///
    /// Panics if Verbatim does not become idle.
    pub fn take_all_queued(&mut self) -> Vec<crate::speech::Heard> {
        self.speech.take_all_queued(self.last_input)
    }

    /// [`Scenario::take_all_queued`], letting Verbatim take up to `bound`
    /// to become idle.
    ///
    /// # Panics
    ///
    /// Panics if Verbatim does not become idle within `bound`.
    pub fn take_all_queued_within(&mut self, bound: Duration) -> Vec<crate::speech::Heard> {
        self.speech.take_all_queued_within(self.last_input, bound)
    }

    /// [`Scenario::send_keys`], one stroke every `interval_ms`, for a
    /// measurement workload's rate of key presses, such as auto-repeat's.
    /// Returns the first and last strokes' numbers.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    ///
    /// # Panics
    ///
    /// Panics if an utterance no assertion matched is waiting.
    pub fn send_keys_paced(&mut self, keys: &[&str], interval_ms: u32) -> io::Result<(u64, u64)> {
        self.speech
            .require_all_asserted(&format!("before the keys {keys:?}"));
        self.timeline.push_keys(keys);
        let keys: Vec<String> = keys.iter().map(|key| (*key).to_owned()).collect();
        let last = self.agent.send_keys_paced(&keys, interval_ms)?;
        self.last_input = Some(last);
        Ok((last + 1 - keys.len() as u64, last))
    }

    /// Holds `key` down with auto-repeat for a measurement workload
    /// ([`AgentClient::repeat_key`](crate::agent_client::AgentClient::repeat_key)):
    /// its press, `repeats` more presses, the first `delay_ms` after it and
    /// then `interval_ms` apart, and its release `interval_ms` after the
    /// last, noted on the timeline once sent. Returns the first press's and
    /// the release's numbers.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    ///
    /// # Panics
    ///
    /// Panics if an utterance no assertion matched is waiting.
    pub fn repeat_key(
        &mut self,
        key: &str,
        delay_ms: u32,
        interval_ms: u32,
        repeats: u32,
    ) -> io::Result<(u64, u64)> {
        self.speech
            .require_all_asserted(&format!("before holding {key:?} with auto-repeat"));
        self.timeline
            .push_keys(&[&format!("hold {key} with {repeats} repeats")]);
        let last = self.agent.repeat_key(key, delay_ms, interval_ms, repeats)?;
        self.timeline.push_keys(&[&format!("released {key}")]);
        self.last_input = Some(last);
        Ok((last - u64::from(repeats) - 1, last))
    }

    /// [`Scenario::type_text`], one character every `interval_ms`, for a
    /// measurement workload's typing rate. Returns the first and last
    /// characters' numbers.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    ///
    /// # Panics
    ///
    /// Panics if an utterance no assertion matched is waiting.
    pub fn type_text_paced(&mut self, text: &str, interval_ms: u32) -> io::Result<(u64, u64)> {
        self.speech
            .require_all_asserted(&format!("before typing {text:?}"));
        self.timeline.push_text(text);
        let last = self.agent.type_text_paced(text, interval_ms)?;
        self.last_input = Some(last);
        Ok((last + 1 - text.chars().count() as u64, last))
    }

    /// Injects `keys` through Verbatim's own control plane
    /// (`Request::SendKeys`), from inside `verbatim.exe`, so the time from
    /// its `SendInput` to its own hook seeing the key is what re-injecting
    /// a held key would cost. The keys carry no harness number, so the
    /// scenario's last input stays what it was.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    ///
    /// # Panics
    ///
    /// Panics if an utterance no assertion matched is waiting.
    pub fn send_keys_from_verbatim(&mut self, keys: &[&str]) -> io::Result<()> {
        self.speech
            .require_all_asserted(&format!("before Verbatim injects the keys {keys:?}"));
        self.timeline.push_keys(keys);
        let control = self.control_client("inject keys from (send_keys_from_verbatim)")?;
        ok_or_error(control.request(Request::SendKeys {
            keys: keys.iter().map(|key| (*key).to_owned()).collect(),
        })?)?;
        Ok(())
    }
}
