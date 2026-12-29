//! The names of roles and states in files: the variant's own name in kebab
//! case, so `Role::MenuItem` is `menu-item`. Theme files and the rules of
//! extensions both use them, so a variant is never renamed.

use crate::{Role, State};

impl Role {
    /// The role's name in files.
    #[must_use]
    pub fn name(self) -> String {
        kebab(&format!("{self:?}"))
    }

    /// The role a file names so, or `None` for a name that is no role's.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|role| role.name() == name)
    }
}

impl State {
    /// The state's name in files.
    #[must_use]
    pub fn name(self) -> String {
        kebab(&format!("{self:?}"))
    }

    /// The state a file names so, or `None` for a name that is no state's.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|state| state.name() == name)
    }
}

/// `MenuItem` as `menu-item`.
fn kebab(name: &str) -> String {
    let mut out = String::with_capacity(name.len().saturating_add(4));
    for (index, character) in name.chars().enumerate() {
        if character.is_uppercase() {
            if index > 0 {
                out.push('-');
            }
            out.extend(character.to_lowercase());
        } else {
            out.push(character);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_role_and_state_is_found_by_its_name() {
        for role in Role::ALL {
            assert_eq!(Role::named(&role.name()), Some(role));
        }
        for state in State::ALL {
            assert_eq!(State::named(&state.name()), Some(state));
        }
        assert_eq!(Role::IpAddress.name(), "ip-address");
        assert_eq!(Role::Heading.name(), "heading");
        assert_eq!(State::HalfPressed.name(), "half-pressed");
        assert_eq!(Role::named("Pane"), None);
        assert_eq!(State::named(""), None);
    }
}
