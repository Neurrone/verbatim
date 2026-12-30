//! A key a scenario holds down from one step to a later one.

use super::{Action, Keys, Scenario, Start};

/// One key, never a combination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key(Keys);

impl Key {
    pub(super) fn parse(written: &str) -> Result<Self, String> {
        let keys = Keys::parse(written)?;
        if keys.count() == 1 {
            Ok(Self(keys))
        } else {
            Err(format!("{written:?} is not one key"))
        }
    }

    /// The key, as a combination of it alone.
    #[must_use]
    pub const fn alone(&self) -> &Keys {
        &self.0
    }
}

impl Scenario {
    /// Refuses a `key-down` that no later `key-up` of the same key follows, one of
    /// a key that is down, a press of one that is, a `type` while any is, and a `key-up` of one that is
    /// not; and one where a fixture's window may not be what the key goes to.
    pub(super) fn keys_down_come_up(&self) -> Result<(), String> {
        let mut down: Vec<&Key> = Vec::new();
        for step in &self.steps {
            for action in step.actions() {
                let is_down = |key: &str| down.iter().any(|held| held.0.0 == key);
                let why = match action {
                    Action::KeyDown(_)
                        if self.start == Start::InBody || self.fixtures.is_empty() =>
                    {
                        "a key is held down in a scenario that starts the reader before the body and opens a fixture"
                    }
                    Action::KeyDown(key) if is_down(&key.0.0) => "this key is down already",
                    Action::KeyDown(key) => {
                        down.push(key);
                        continue;
                    }
                    Action::KeyUp(key) if !is_down(&key.0.0) => "this key is not down",
                    Action::KeyUp(key) => {
                        down.retain(|held| *held != key);
                        continue;
                    }
                    Action::Press(keys)
                        if keys.iter().any(|keys| keys.0.split('+').any(is_down)) =>
                    {
                        "this presses a key that is down"
                    }
                    Action::Hold(keys, _) if is_down(&keys.0) => "this presses a key that is down",
                    // Each character would be a shortcut: L with Windows locks the desktop.
                    Action::Type(_) if !down.is_empty() => "this types while a key is down",
                    Action::Press(_)
                    | Action::Hold(..)
                    | Action::Type(_)
                    | Action::Front(_)
                    | Action::AwaitFront(_)
                    | Action::Close
                    | Action::Hang(_)
                    | Action::Recover(_)
                    | Action::StartReader
                    | Action::QuitReader
                    | Action::Fault(_)
                    | Action::Reload(_)
                    | Action::Unheard(_) => continue,
                };
                return Err(format!("{}: {why}", step.heading()));
            }
        }
        match down.first() {
            Some(key) => Err(format!("{} is down and never comes up", key.0.0)),
            None => Ok(()),
        }
    }
}
