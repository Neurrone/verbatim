//! What the read of each fact of a control tells a rule, one that failed included
//! ("Missing, empty and unreadable" in `docs/design/extension-rules.md`). It is settled here
//! alone, so that a rule is told the same whether Core had read the fact already or a rule
//! asked for it. `E` is why a read failed, which no rule is told.

use std::borrow::Borrow;
use std::collections::BTreeMap;

use verbatim_model::property::Attributes;
use verbatim_model::{Role, StateSet};
use verbatim_protocol::peer::NodeApi;
use verbatim_rule_matcher::{Answer, Told};
use verbatim_rule_types::{ControlFlag, ControlType, FocusFlag, Pattern, Text};

use crate::control_behaviours::behaviours::UiaFacts;

/// The role: one that failed is unknown, as where there is none.
pub(super) fn role<E>(read: Result<Option<impl Borrow<Role>>, E>) -> Told {
    let role = read.ok().flatten().map(|role| *role.borrow());
    Told::Role(Answer::Is(role.unwrap_or(Role::Unknown)))
}

/// The states: there are none where they failed.
pub(super) fn states<E>(read: Result<Option<impl Borrow<StateSet>>, E>) -> Told {
    let states = read.ok().flatten().map(|states| *states.borrow());
    Told::States(Answer::Is(states.unwrap_or_default()))
}

/// A text of a control read through `api`: one that failed is empty in UI Automation, and
/// missing in any other.
pub(super) fn text<E>(
    api: NodeApi,
    text: Text,
    read: Result<Option<impl Borrow<String>>, E>,
) -> Told {
    let unread = || (api == NodeApi::Uia).then(String::new);
    let is = read.map_or_else(|_| unread(), |is| is.map(|is| is.borrow().clone()));
    Told::Text(text, Answer::Is(is))
}

/// The attributes, which only an MSAA object can have, so that `None` is told of any other:
/// one that has none, or whose read failed, has none.
pub(super) fn attributes<E>(
    api: NodeApi,
    read: Result<Option<impl Borrow<Attributes>>, E>,
) -> Option<Told> {
    match api {
        NodeApi::Uia | NodeApi::Window => None,
        NodeApi::Msaa | NodeApi::Ia2 => {
            let held = read.ok().flatten();
            let held = held.map_or_else(BTreeMap::new, |held| held.borrow().0.clone());
            Some(Told::Attributes(Answer::Is(held)))
        }
    }
}

/// Whether an element supports `pattern`, which one whose read failed does not.
pub(super) fn supports<E>(pattern: Pattern, read: Result<Option<impl Borrow<bool>>, E>) -> Told {
    Told::Supports(pattern, Answer::Is(is_so(read)))
}

/// Whether `flag` is so of the control, which it is not where its read failed.
pub(super) fn focus<E>(flag: FocusFlag, read: Result<Option<impl Borrow<bool>>, E>) -> Told {
    Told::Focus(flag, Answer::Is(is_so(read)))
}

fn is_so<E>(read: Result<Option<impl Borrow<bool>>, E>) -> bool {
    read.ok().flatten().is_some_and(|is| *is.borrow())
}

/// The control type, unreadable where it failed, there is none, or it is no known one.
pub(super) fn control_type<E>(read: Result<Option<impl Borrow<i32>>, E>) -> Told {
    let number = read.ok().flatten().map(|number| *number.borrow());
    let is = number.and_then(ControlType::numbered);
    Told::ControlType(is.map_or(Answer::Unreadable, Answer::Is))
}

/// Whether an element is its window's content, by the read of its own window.
pub(super) fn window_content<T, E>(window: Result<Option<T>, E>) -> Told {
    let is = UiaFacts::has_own_window(window);
    Told::Flag(ControlFlag::IsWindowContent, Answer::Is(is))
}
