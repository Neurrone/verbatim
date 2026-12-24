//! What a file is refused for, and the only way the parser can fail.

use std::fmt;

use crate::file::Origin;
use crate::names::names;

names! {
    /// Which check a file failed, by a name that stays the same when the
    /// words of its message change.
    Check {
        Toml = "toml",
        UnknownFileKey = "unknown-file-key",
        NotYet = "not-yet",
        Applications = "applications",
        Declaration = "declaration",
        RulesForm = "rules-form",
        NoId = "no-id",
        SameId = "same-id",
        UnknownRuleKey = "unknown-rule-key",
        UnknownBackend = "unknown-backend",
        WindowBackend = "window-backend",
        NoMatch = "no-match",
        NoAction = "no-action",
        BelowMatch = "below-match",
        NotFindable = "not-findable",
        NoKind = "no-kind",
        KindPlace = "kind-place",
        ActionKind = "action-kind",
        InnerWindow = "inner-window",
        BuiltInOnly = "built-in-only",
        KindBackend = "kind-backend",
        PropertyKind = "property-kind",
        UnknownFact = "unknown-fact",
        UnknownValue = "unknown-value",
        MissingName = "missing-name",
        MatchNotTable = "match-not-table",
        EmptyMatch = "empty-match",
        PlainList = "plain-list",
        GroupNotList = "group-not-list",
        EmptyList = "empty-list",
        UnknownTest = "unknown-test",
        AllOfSingle = "all-of-single",
        TestType = "test-type",
        WrongType = "wrong-type",
        TextTest = "text-test",
        NeverMissing = "never-missing",
        FactAction = "fact-action",
        Costly = "costly",
        ContentByIds = "content-by-ids",
        TooDeep = "too-deep",
        FactInRelative = "fact-in-relative",
        FactNotShared = "fact-not-shared",
        FactBackend = "fact-backend",
        RelativeOfFocus = "relative-of-focus",
        PatternAtJoin = "pattern-at-join",
        UnwrappedClass = "unwrapped-class",
        PartNeedsRaw = "part-needs-raw",
        ClassOfItself = "class-of-itself",
        ClassStep = "class-step",
        UnknownAction = "unknown-action",
        SeveralActions = "several-actions",
        MixedActions = "mixed-actions",
        ActionForm = "action-form",
        ActionValue = "action-value",
        UnknownProperty = "unknown-property",
        CopySource = "copy-source",
        ChangedTwice = "changed-twice",
        TwoEditable = "two-editable",
    }
}

/// A rule, as a refusal names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleName {
    /// By its id.
    Id(String),
    /// By its place in the file, from 1, when it has no usable id.
    Number(usize),
}

/// One mistake, which refuses its whole file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The rule it is in, or `None` for a mistake of the file itself.
    pub rule: Option<RuleName>,
    /// The key it is at, such as `match.parent.role`; empty when the text
    /// is not TOML.
    pub key: String,
    /// The check that failed.
    pub check: Check,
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
            Self::Number(number) => write!(f, "rule number {number}"),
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
pub(crate) struct Report {
    pub(crate) origin: Origin,
    /// The rule being read.
    pub(crate) rule: Option<RuleName>,
    pub(crate) refusals: Vec<Refusal>,
    pub(crate) warnings: Vec<Warning>,
}

impl Report {
    pub(crate) const fn new(origin: Origin) -> Self {
        Self {
            origin,
            rule: None,
            refusals: Vec::new(),
            warnings: Vec::new(),
        }
    }

    pub(crate) fn refuse(&mut self, check: Check, key: &str, reason: impl Into<String>) -> Refused {
        let refusal = Refusal {
            rule: self.rule.clone(),
            key: key.to_owned(),
            check,
            reason: reason.into(),
        };
        if !self.refusals.contains(&refusal) {
            self.refusals.push(refusal);
        }
        Refused(())
    }

    /// Refuses a word that is in none of the lists. In the developer folder
    /// no manifest says which Verbatim the file needs, so the message does.
    pub(crate) fn unknown(&mut self, check: Check, key: &str, reason: &str) -> Refused {
        let newer = match self.origin {
            Origin::DeveloperFolder => "; a newer Verbatim may know it",
            Origin::BuiltIn | Origin::Installed => "",
        };
        self.refuse(check, key, format!("{reason}{newer}"))
    }

    pub(crate) fn warn(&mut self, key: &str, reason: String) {
        self.warnings.push(Warning {
            rule: self.rule.clone(),
            key: key.to_owned(),
            reason,
        });
    }
}
