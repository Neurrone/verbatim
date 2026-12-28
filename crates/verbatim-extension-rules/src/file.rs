//! Reads a `module.toml`, its headings and the ids of its rules.

use std::collections::BTreeSet;

use toml::de::DeTable;
use toml::{Table, Value};
use verbatim_rule_types::{
    Applications, Behaviour, ControlRule, Event, EventRule, OneOrMore, Origin, ProgramName, Rule,
    RuleId, WindowRule,
};

use crate::action::Action;
use crate::early::early_refusal;
use crate::names::{Fact, RuleKind, near};
use crate::not_toml::refuse_not_toml;
use crate::raw::shown;
use crate::refusal::{NOT_YET, Parsed, Refusal, Refused, Report, RuleName, Warning};
use crate::rule_parser::{ReadRule, RuleParser, not_written, section_in_match};
use crate::sections::{Heading, headings};

/// What the Verbatim that loads a file can act on yet, of the default nothing.
/// A rule that needs more is refused by the name of what it needs, so that it
/// never seems to work. `kind = "any"` names no kind, so it loads though some
/// of what it covers never comes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Supported {
    /// What a rule may do. A kind of rule is supported once one of its actions
    /// is.
    pub actions: BTreeSet<Action>,
    /// The facts a match may name.
    pub facts: BTreeSet<Fact>,
    /// The behaviours Core has.
    pub behaviours: BTreeSet<Behaviour>,
    /// The events it hears.
    pub events: BTreeSet<Event>,
    /// Whether a rule may name a role or a state that the model lacks, which no
    /// control has: never but in a test of the format itself.
    pub planned_names: bool,
    /// Whether a module may silence Verbatim in its programs, `sleep-mode`.
    pub sleep_mode: bool,
}

/// A good `module.toml`, as its author wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// The programs it is for.
    pub applications: Applications,
    /// Its rules on windows, which do not go by order.
    pub window_rules: Vec<Rule<WindowRule>>,
    /// Its rules on events, which do not either.
    pub event_rules: Vec<Rule<EventRule>>,
    /// Its rules on controls, the later of two that conflict winning.
    pub control_rules: Vec<Rule<ControlRule>>,
    /// What its author should change though it works.
    pub warnings: Vec<Warning>,
}

impl Module {
    /// Its rules as Core holds them, those of `origin` that the listener judges
    /// apart from Core's own ([`early_refusal`]), and what its author should
    /// change.
    #[must_use]
    pub fn held(self, origin: Origin) -> (verbatim_rule_types::Module, Vec<Warning>) {
        let mut refusals = Vec::new();
        let mut event_rules = Vec::new();
        for written in self.event_rules {
            match early_refusal(&written.rule, origin) {
                Some(rule) => refusals.push(Rule {
                    id: written.id,
                    rule,
                }),
                None => event_rules.push(written),
            }
        }
        let held = verbatim_rule_types::Module {
            applications: self.applications,
            window_rules: self.window_rules,
            refusals,
            event_rules,
            control_rules: self.control_rules,
        };
        (held, self.warnings)
    }
}

/// The keys of the design that this version does not support yet.
const LATER_KEYS: &[&str] = &[
    "typing-echo",
    "browse-mode",
    "component",
    "reads",
    "hooks",
    "commands",
    "settings",
    "reads-settings",
];

/// Reads the text of a `module.toml`: every rule of it, or every mistake in
/// it.
///
/// # Errors
///
/// The refusals, never none of them, if anything in the file is wrong.
pub fn load(text: &str, origin: Origin, supported: &Supported) -> Result<Module, Vec<Refusal>> {
    let mut report = Report::new(origin, supported.clone());
    let headings = headings(text);
    let module = match text.parse::<Table>() {
        Ok(table) => module(&mut report, &table, &headings),
        Err(first) => {
            // Reading on after a mistake finds the others.
            let (read, errors) = DeTable::parse_recoverable(text);
            for error in &errors {
                refuse_not_toml(&mut report, text, &headings, read.get_ref(), error);
            }
            Err(refuse_not_toml(
                &mut report,
                text,
                &headings,
                read.get_ref(),
                &first,
            ))
        }
    };
    match module {
        Ok(module) if report.refusals.is_empty() => Ok(Module {
            warnings: report.warnings,
            ..module
        }),
        Ok(_) | Err(Refused { .. }) => Err(report.refusals),
    }
}

fn module(report: &mut Report, table: &Table, headings: &[Heading]) -> Parsed<Module> {
    for key in table.keys() {
        let mut known = vec!["applications".to_owned(), "sleep-mode".to_owned()];
        known.extend(RuleKind::ALL.iter().map(|kind| kind.name().to_owned()));
        if LATER_KEYS.contains(&key.as_str()) {
            report.refuse(key, NOT_YET);
        } else if !known.contains(key) {
            let reason = format!("is not a key of `module.toml`{}", near(key, &known));
            report.unknown(key, &reason);
        }
    }
    let applications = applications(report, table);
    let is_any = table.get("applications").and_then(Value::as_str) == Some("any");
    let mut rules = RulesParser {
        report,
        table,
        headings,
        is_any,
        ids: BTreeSet::new(),
    };
    let window_rules = rules.of_kind::<WindowRule>();
    let event_rules = rules.of_kind::<EventRule>();
    let control_rules = rules.of_kind::<ControlRule>();
    Ok(Module {
        applications: applications?,
        window_rules: window_rules?,
        event_rules: event_rules?,
        control_rules: control_rules?,
        warnings: Vec::new(),
    })
}

fn applications(report: &mut Report, table: &Table) -> Parsed<Applications> {
    let key = "applications";
    let sleep_mode = match table.get("sleep-mode") {
        None => Ok(false),
        Some(value) => match value.as_bool() {
            Some(true) if !report.supported.sleep_mode => Err(report.refuse("sleep-mode", NOT_YET)),
            Some(sleeps) => Ok(sleeps),
            None => Err(report.refuse("sleep-mode", "must be true or false")),
        },
    };
    let Some(value) = table.get(key) else {
        return Err(report.refuse(key, "is not written"));
    };
    if value.as_str() == Some("any") {
        if sleep_mode.is_ok() && table.contains_key("sleep-mode") {
            let reason = "cannot stand in a file for every application, which would leave \
                          Verbatim silent everywhere";
            return Err(report.refuse("sleep-mode", reason));
        }
        sleep_mode?;
        return Ok(Applications::Any);
    }
    let programs = value.as_array().and_then(OneOrMore::new);
    let Some(programs) = programs else {
        let reason = "must be \"any\" or a list of one or more program names";
        return Err(report.refuse(key, reason));
    };
    let names =
        programs.try_map(|name| program(name).map_err(|reason| report.refuse(key, reason)))?;
    Ok(Applications::Programs {
        names,
        sleep_mode: sleep_mode?,
    })
}

/// One program's name as an author must write it, or why it is not so. A program
/// can be named `any`, or `setup.exe` where its file is `setup.exe.tmp`, but a
/// file that names one so is taken for a mistake.
fn program(value: &Value) -> Result<ProgramName, String> {
    let name = value
        .as_str()
        .and_then(ProgramName::new)
        .ok_or_else(|| format!("{} is not a program name", shown(value)))?;
    let ending = name.as_str().rsplit_once('.').map(|(_, ending)| ending);
    if matches!(ending, Some("exe" | "bin")) {
        return Err(format!(
            "{} must be written without its ending",
            shown(value)
        ));
    }
    if name.as_str() == "any" {
        return Err("\"any\" must stand alone, not in a list".to_owned());
    }
    Ok(name)
}

/// What to write for rules that TOML does not take for a list of them.
pub(crate) fn needs_heading(kind: RuleKind, headings: &[Heading]) -> String {
    let mut below_none = headings
        .iter()
        .filter(|heading| heading.kind == Some(kind) && heading.rule == 0);
    if let Some(stray) = below_none.find_map(Heading::stray) {
        return stray;
    }
    let kind = kind.name();
    format!(
        "each rule begins with `[[{kind}]]`, in two pairs of brackets; write it above the rule's \
         `id`, its `[{kind}.match]` and its `[{kind}.action]`"
    )
}

/// Reads the rules of a file, one kind after another.
struct RulesParser<'a> {
    report: &'a mut Report,
    table: &'a Table,
    headings: &'a [Heading],
    is_any: bool,
    /// The ids so far, of every kind.
    ids: BTreeSet<RuleId>,
}

impl RulesParser<'_> {
    fn of_kind<R: ReadRule>(&mut self) -> Parsed<Vec<Rule<R>>> {
        let kind = R::KIND;
        let Some(value) = self.table.get(kind.name()) else {
            return Ok(Vec::new());
        };
        let tables: Option<Vec<&Table>> = value
            .as_array()
            .and_then(|list| list.iter().map(Value::as_table).collect());
        let Some(tables) = tables else {
            return Err(self
                .report
                .refuse(kind.name(), needs_heading(kind, self.headings)));
        };
        let mut rules = Vec::new();
        for (number, table) in (1_usize..).zip(tables) {
            let id = table.get("id").and_then(Value::as_str).unwrap_or_default();
            let id = RuleId::new(id.to_owned());
            self.report.rule = Some(match &id {
                Some(id) => RuleName::Id(id.as_str().to_owned()),
                None => RuleName::Number(kind, number),
            });
            let id = match id {
                Some(id) if self.ids.insert(id.clone()) => Ok(id),
                Some(_) => Err(self
                    .report
                    .refuse("id", "is used by another rule of this file")),
                None if table.contains_key("id") => {
                    Err(self.report.refuse("id", "must be a text that is not empty"))
                }
                None => Err(not_written(self.report, kind, table, "id")),
            };
            let of_rule = |heading: &&Heading| heading.kind == Some(kind) && heading.rule == number;
            for heading in self.headings.iter().filter(of_rule) {
                section_in_match(self.report, heading);
            }
            let rule = RuleParser {
                report: self.report,
                kind,
                is_any: self.is_any,
            }
            .rule::<R>(table);
            rules.push(id.and_then(|id| Ok(Rule { id, rule: rule? })));
        }
        self.report.rule = None;
        rules.into_iter().collect()
    }
}
