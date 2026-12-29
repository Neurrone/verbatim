//! What a reload of the rules of extensions came to, module by module
//! (`docs/design/extensions.md`, "Loading").

use serde::{Deserialize, Serialize};

/// Which modules a reload is of, each name as `Name` holds it: any text in a
/// request, a module's name once that is parsed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReloadOf<Name = String> {
    /// Every module.
    All,
    /// The one of this name, and no other, whatever else changed.
    Module(Name),
}

/// What a reload came to for one module.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleReload {
    /// The module, by its folder's name.
    pub module: String,
    /// What became of it.
    pub outcome: ReloadOutcome,
}

/// What became of a module at a reload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReloadOutcome {
    /// It runs as its file is now.
    Loaded {
        /// How many rules it holds.
        rule_count: u32,
        /// What its author should change though it works.
        warnings: Vec<RuleMessage>,
    },
    /// Its file has mistakes, or there is no such module.
    Refused {
        /// Every mistake.
        refusals: Vec<RuleMessage>,
        /// Whether the version before it goes on running.
        old_still_runs: bool,
    },
    /// Its folder is gone, so it runs no more.
    Removed,
}

/// Something said of a module's file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleMessage {
    /// The rule it is in, as the log names it, `None` for the file itself.
    #[serde(deserialize_with = "verbatim_model::required::present")]
    pub rule: Option<String>,
    /// The key it is at, empty when the text is not TOML.
    pub key: String,
    /// What is wrong, in words that follow the key.
    pub reason: String,
}
