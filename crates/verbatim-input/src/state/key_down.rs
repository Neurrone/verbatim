//! What the machine keeps of a key that is down, and the one place a key is
//! asked whether it is a Verbatim key.

use super::{DecisionConfig, DecisionMachine, KeyCode, KeyRole, LoneModifier, is_normal_modifier};

/// What the machine knows of a key it has seen go down and not come up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct KeyDown {
    /// A press of the key has reached the application, or is deferred to
    /// reach it, since it last went down or since its last held press,
    /// whose release Core sends with it. Its release is swallowed while
    /// this is false, so the application never sees a release without its
    /// press, and delivered once it is true, so a key one of whose presses
    /// reached the application is seen to come up.
    pub(super) reached: bool,
    /// Its part, taken as it went down and kept until it comes up.
    pub(super) part: Part,
}

/// Whether a key counts as a Verbatim key, or another modifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// A Verbatim key as it went down, whatever the rules say of it since.
    Verbatim {
        /// A press of it since it went down acted as the Verbatim modifier,
        /// so a later key-down forms a chord with it. A press handed to the
        /// operating system does not set it; a press acting as the
        /// modifier, an auto-repeat among them, sets it until the key
        /// comes up.
        acting: bool,
    },
    /// Shift, Control, Alt or a Windows key.
    Modifier,
    /// Any other key.
    Other,
}

impl Part {
    /// That of `key` as it goes down, by `config`.
    fn of((vk, extended): KeyCode, config: &DecisionConfig) -> Self {
        if config.is_verbatim_modifier(vk, extended) {
            Self::Verbatim { acting: false }
        } else if is_normal_modifier(vk) {
            Self::Modifier
        } else {
            Self::Other
        }
    }

    /// Whether it is a Verbatim key's.
    const fn is_verbatim(self) -> bool {
        matches!(self, Self::Verbatim { .. })
    }

    /// Whether a later key-down forms a chord with a key of this part.
    pub(super) const fn in_chords(self) -> bool {
        matches!(self, Self::Verbatim { acting: true } | Self::Modifier)
    }
}

/// A press of a key, as the key's part and the tap before it make it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Press {
    /// What the key acts as in it.
    pub(super) role: KeyRole,
    /// Whether it is handed to the operating system: a double tap's.
    pub(super) hands_to_os: bool,
    /// The key's record with it, but for whether it reaches the application,
    /// which is still to be decided.
    pub(super) down: KeyDown,
}

impl Press {
    /// Whether the key acts in it as a modifier, the Verbatim one or another.
    pub(super) fn is_modifier(&self) -> bool {
        self.role == KeyRole::Modifier || self.down.part == Part::Modifier
    }
}

impl DecisionMachine {
    /// The part of `key`: its record's while it is down, so that no change of the
    /// rules changes it, and otherwise that `config` gives it.
    fn part_of(&self, key: KeyCode, config: &DecisionConfig) -> Part {
        let down = self.keys_down.get(&key);
        down.map_or_else(|| Part::of(key, config), |down| down.part)
    }

    /// Whether `key` is a Verbatim key: every question of it is asked here.
    pub(super) fn is_verbatim_key(&self, key: KeyCode, config: &DecisionConfig) -> bool {
        self.part_of(key, config).is_verbatim()
    }

    /// What a press of `key` at `now` is, and where it leaves the
    /// lone-modifier lifecycle, which is advanced whatever the press turns out
    /// to mean, so that the record of lone taps is right even for keys Verbatim
    /// declines to name. The key's record is its caller's to put in place.
    ///
    /// A Verbatim key whose press belongs to the operating system is not acting
    /// as the modifier, so it is named and treated like any other key.
    pub(super) fn goes_down(&mut self, key: KeyCode, now: u64, config: &DecisionConfig) -> Press {
        let mut part = self.part_of(key, config);
        let lone = self.lone_modifier;
        let hands_to_os =
            lone.hands_press_to_os((key, part.is_verbatim()), now, config.multi_press_timeout);
        let role = KeyRole::of(key, part.is_verbatim() && !hands_to_os);
        self.lone_modifier = LoneModifier::after_press(key, hands_to_os, role);
        if let Part::Verbatim { acting } = &mut part {
            *acting |= role == KeyRole::Modifier;
        }
        let reached = self.keys_down.get(&key).is_some_and(|down| down.reached);
        Press {
            role,
            hands_to_os,
            down: KeyDown { reached, part },
        }
    }
}
