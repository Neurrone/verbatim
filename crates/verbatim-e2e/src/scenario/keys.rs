//! The keys a scenario sends, each a step of its own.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::KeysTo;

use super::{Reader, ScenarioRun, VerbatimRun, VerbatimState};

impl ScenarioRun {
    /// Injects real key strokes through the agent, where `to` is in front, which
    /// numbers each one,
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
    /// Panics if the speech connection has failed.
    pub fn send_keys(&mut self, keys: &[&str], to: KeysTo) -> io::Result<()> {
        self.speech.collect_arrived();
        self.timeline.push_keys(keys);
        let keys: Vec<String> = keys.iter().map(|key| (*key).to_owned()).collect();
        self.last_input = Some(self.agent.send_keys(&keys, to)?);
        Ok(())
    }

    /// Presses the keys of `combination`, such as `shift+tab`, down in their
    /// order, each where `to` is in front, until [`Self::release_keys`].
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails; those that went down are released as
    /// the run ends ([`Self::release_all`]).
    pub(crate) fn hold_keys(&mut self, combination: &str, to: KeysTo) -> io::Result<()> {
        self.timeline.push_keys(&[combination]);
        for key in combination.split('+') {
            self.last_input = Some(self.agent.press_key(key, to)?);
            self.keys_down.push(key.to_owned());
        }
        Ok(())
    }

    /// Releases what [`Self::hold_keys`] pressed, the last pressed first.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub(crate) fn release_keys(&mut self, combination: &str) -> io::Result<()> {
        for key in combination.rsplit('+') {
            self.last_input = Some(self.agent.release_key(key)?);
            self.keys_down.retain(|down| down != key);
        }
        Ok(())
    }

    /// Releases every key still down, the last pressed first: none after a run that
    /// did all its steps. Returns what could not be released, each a failure, which
    /// the agent then releases as the connection ends.
    pub(crate) fn release_all(&mut self) -> Vec<String> {
        let down = std::mem::take(&mut self.keys_down);
        let problem = |key: &String| {
            let released = self.agent.release_key(key).err();
            released.map(|error| format!("could not release {key}: {error}"))
        };
        down.iter().rev().filter_map(problem).collect()
    }

    /// Notes on the timeline that `text` is typed, each character by
    /// [`Self::type_character`], once the agent has said that all of it can be.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when a character
    /// cannot be typed in the foreground window's keyboard layout.
    ///
    /// # Panics
    ///
    /// Panics if the speech connection has failed.
    pub(crate) fn start_typing(&mut self, text: &str) -> io::Result<()> {
        self.agent.can_type(text)?;
        self.speech.collect_arrived();
        self.timeline.push_text(text);
        Ok(())
    }

    /// Types one character as real key presses through the agent's `TypeText`,
    /// where `to` is in front,
    /// mapped to its key and shift state in the foreground window's keyboard
    /// layout, and numbered like a key stroke.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    ///
    /// # Panics
    ///
    /// Panics if the speech connection has failed.
    pub(crate) fn type_character(&mut self, character: char, to: KeysTo) -> io::Result<()> {
        self.speech.collect_arrived();
        self.last_input = Some(
            self.agent
                .type_text(character.encode_utf8(&mut [0; 4]), to)?,
        );
        Ok(())
    }

    /// Asserts that nothing more was said: once Verbatim has handled the
    /// scenario's last injected input and is idle, every utterance it
    /// queued has been taken
    /// ([`SpeechCollector::expect_nothing_more`](crate::speech::SpeechCollector::expect_nothing_more)).
    /// Every scenario's steps end with this, unless Verbatim exited at one.
    ///
    /// # Panics
    ///
    /// Panics if anything not taken was said, or Verbatim does not become
    /// idle.
    pub(crate) fn expect_nothing_more(&mut self) {
        self.speech.expect_nothing_more(self.last_input);
    }

    /// Whether Verbatim exited at a step ([`ScenarioRun::reader_exit`]), so
    /// that neither its focus nor a dump can be asked of it and it needs no
    /// quit.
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

    /// Every utterance not yet taken that was queued before Verbatim
    /// has handled the scenario's last input and is idle
    /// ([`SpeechCollector::take_until_idle`](crate::speech::SpeechCollector::take_until_idle)), for the caller to judge.
    ///
    /// # Panics
    ///
    /// Panics if Verbatim does not become idle.
    pub fn take_until_idle(&mut self) -> Vec<crate::speech::Heard> {
        self.speech.take_until_idle(self.last_input)
    }

    /// Holds `key` down with auto-repeat
    /// ([`AgentClient::repeat_key`](crate::agent_client::AgentClient::repeat_key)):
    /// its press, `repeats` more presses, the first `delay` after it and
    /// then `interval` apart, and its release `interval` after the
    /// last, each press only where `to` is in front, noted on the timeline once
    /// sent. Returns the first press's and
    /// the release's numbers.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    ///
    /// # Panics
    ///
    /// Panics if the speech connection has failed.
    pub fn repeat_key(
        &mut self,
        key: &str,
        delay: Duration,
        interval: Duration,
        repeats: u32,
        to: KeysTo,
    ) -> io::Result<(u64, u64)> {
        self.speech.collect_arrived();
        self.timeline
            .push_keys(&[&format!("hold {key} with {repeats} repeats")]);
        let last = self.agent.repeat_key(key, delay, interval, repeats, to)?;
        self.timeline.push_keys(&[&format!("released {key}")]);
        self.last_input = Some(last);
        Ok((last - u64::from(repeats) - 1, last))
    }
}
