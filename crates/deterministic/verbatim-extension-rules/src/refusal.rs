//! What a file is refused for, and the only way the parser can fail.

use std::fmt;

use crate::names::RuleKind;
use crate::support::{Needed, Supported};
use verbatim_rule_types::Origin;

/// What a refusal says of a name in the format that this Verbatim cannot act
/// on yet.
pub(crate) const NOT_YET: &str = "is not supported by this version of Verbatim yet";

/// A rule, as a refusal names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleName {
    /// By its id.
    Id(String),
    /// By its place among the file's rules of its kind, from 1, when it has
    /// no usable id.
    Number(RuleKind, usize),
}

/// One mistake, which refuses its whole file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The rule it is in, or `None` for a mistake of the file itself.
    pub rule: Option<RuleName>,
    /// The key it is at, such as `match.parent.role`; empty when the text
    /// is not TOML, whose reason is then a whole sentence.
    pub key: String,
    /// What is wrong, in words that follow the key.
    pub reason: String,
}

/// Something in a good file that its author should change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    /// The rule it is in.
    pub rule: Option<RuleName>,
    /// The key it is at.
    pub key: String,
    /// What to change, in words that follow the key.
    pub reason: String,
}

impl fmt::Display for RuleName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id(id) => write!(f, "rule \"{id}\""),
            Self::Number(kind, number) => write!(f, "{} number {number}", kind.rule()),
        }
    }
}

fn write_message(
    f: &mut fmt::Formatter<'_>,
    rule: Option<&RuleName>,
    key: &str,
    reason: &str,
) -> fmt::Result {
    if let Some(rule) = rule {
        write!(f, "{rule}: ")?;
    }
    if !key.is_empty() {
        write!(f, "{key}: ")?;
    }
    f.write_str(reason)
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_message(f, self.rule.as_ref(), &self.key, &self.reason)
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_message(f, self.rule.as_ref(), &self.key, &self.reason)
    }
}

/// Proof that a refusal was recorded: only [`Report::refuse`] makes one, so
/// a part of a file that could not be read always has its reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Refused(());

/// A part of a file, or the proof that it was refused.
pub(crate) type Parsed<T> = Result<T, Refused>;

/// Where the parser records mistakes.
#[derive(Debug)]
pub(crate) struct Report<'a> {
    pub(crate) origin: Origin,
    pub(crate) supported: &'a Supported,
    /// The rule being read.
    pub(crate) rule: Option<RuleName>,
    /// What that rule needs, each at its key, until the rule is read and its
    /// moments are known.
    pub(crate) needed: Vec<(String, Needed)>,
    /// The refusals of Verbatim's own that are Core's to judge, since they need
    /// something the listener lacks.
    pub(crate) left_to_core: Vec<RuleName>,
    pub(crate) refusals: Vec<Refusal>,
    pub(crate) warnings: Vec<Warning>,
}

impl<'a> Report<'a> {
    pub(crate) const fn new(origin: Origin, supported: &'a Supported) -> Self {
        Self {
            origin,
            supported,
            rule: None,
            needed: Vec::new(),
            left_to_core: Vec::new(),
            refusals: Vec::new(),
            warnings: Vec::new(),
        }
    }

    pub(crate) fn refuse(&mut self, key: &str, reason: impl Into<String>) -> Refused {
        let refusal = Refusal {
            rule: self.rule.clone(),
            key: key.to_owned(),
            reason: reason.into(),
        };
        if !self.refusals.contains(&refusal) {
            self.refusals.push(refusal);
        }
        Refused(())
    }

    /// Refuses a word that is in none of the lists. In the developer folder
    /// no manifest says which Verbatim the file needs, so the message does.
    pub(crate) fn unknown(&mut self, key: &str, reason: &str) -> Refused {
        let newer = match self.origin {
            Origin::DeveloperFolder => "; a newer Verbatim may know it",
            Origin::BuiltIn | Origin::Installed => "",
        };
        self.refuse(key, format!("{reason}{newer}"))
    }

    pub(crate) fn warn(&mut self, key: &str, reason: String) {
        self.warnings.push(Warning {
            rule: self.rule.clone(),
            key: key.to_owned(),
            reason,
        });
    }
}
