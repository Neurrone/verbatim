//! What a module of rules is once it is parsed.

use serde::{Deserialize, Serialize};

use crate::applications::Applications;
use crate::early::EarlyRefusal;
use crate::rule::{ControlRule, EventRule, Rule, WindowRule};

/// Whose file it is, which decides what it may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    /// One of Verbatim's own.
    BuiltIn,
    /// A package's, whose manifest says which Verbatim it needs.
    Installed,
    /// The developer folder's, which has no manifest.
    DeveloperFolder,
}

/// A module's rules as Core holds them: what its file says, without what its
/// author is told of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Module {
    /// The programs it is for.
    pub applications: Applications,
    /// Its rules on windows, which do not go by order.
    pub window_rules: Vec<Rule<WindowRule>>,
    /// Its refusals that the listener judges, before Core is told of an event.
    pub refusals: Vec<Rule<EarlyRefusal>>,
    /// Its other rules on events, which Core judges. A rule is judged whole in
    /// one place, so none is among both; neither goes by order.
    pub event_rules: Vec<Rule<EventRule>>,
    /// Its rules on controls, the later of two that conflict winning.
    pub control_rules: Vec<Rule<ControlRule>>,
}

impl Module {
    /// How many rules it has, of every kind.
    #[must_use]
    pub const fn rule_count(&self) -> usize {
        let on_events = self.refusals.len().saturating_add(self.event_rules.len());
        let on_others = self
            .window_rules
            .len()
            .saturating_add(self.control_rules.len());
        on_events.saturating_add(on_others)
    }
}
