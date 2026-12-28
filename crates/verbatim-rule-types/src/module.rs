//! What a module of rules is once it is parsed.

use serde::{Deserialize, Serialize};

use crate::applications::Applications;
use crate::rule::{ControlRule, EventRule, Rule, WindowRule};

/// A module's rules as Core holds them: what its file says, without what its
/// author is told of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Module {
    /// The programs it is for.
    pub applications: Applications,
    /// Its rules on windows, which do not go by order.
    pub window_rules: Vec<Rule<WindowRule>>,
    /// Its rules on events, which do not either.
    pub event_rules: Vec<Rule<EventRule>>,
    /// Its rules on controls, the later of two that conflict winning.
    pub control_rules: Vec<Rule<ControlRule>>,
}
