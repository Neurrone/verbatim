//! Where a `reload` step may be.

use super::{Action, Evidence, Reference, Scenario, Start};

impl Scenario {
    /// Refuses a `reload` that is not a step's first action, or that ends on
    /// what the agent reads though nothing after it sends input; in a scenario
    /// NVDA runs, which has no such rules; and in one that starts the reader in
    /// its body or opens nothing, since the focus read again once the rules
    /// change is to be a fixture's.
    pub(super) fn reloads_in_their_place(&self) -> Result<(), String> {
        let reloads = |action: &Action| matches!(action, Action::Reload(_));
        for step in &self.steps {
            let why = if step.then.iter().any(reloads) {
                "a reload is a step's first action"
            } else if !reloads(&step.action) {
                continue;
            } else if step.then.is_empty() && step.until != Evidence::Handled {
                "a reload sends no input, so it ends until handled unless more is done meanwhile"
            } else if self.reference == Reference::Nvda {
                "NVDA has none of Verbatim's rules, so a reload's scenario says reference none"
            } else if self.start == Start::InBody || self.fixtures.is_empty() {
                "a reload's scenario starts the reader before the body and opens a fixture, whose focus is read again"
            } else {
                continue;
            };
            return Err(format!("{}: {why}", step.heading()));
        }
        Ok(())
    }
}
