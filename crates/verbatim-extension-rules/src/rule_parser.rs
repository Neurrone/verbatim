//! Reads one rule below its heading ("A rule's parts" in the design).

use toml::{Table, Value};
use verbatim_model::Backend;
use verbatim_rule_types::{
    Backends, Changes, ClassStep, ControlRule, Event, EventAction, EventRule, EventRuleFact,
    FocusAction, LevelChange, OneOrMore, Relative, RenameFact, RuleFact, TextChange, TextSource,
    TextTest, Vocabulary as _, WindowFact, WindowRule,
};

use crate::action::{
    self, EventAct, EventWord, OnEvent, Subject, WindowAction, backend, kind_with,
};
use crate::file::Origin;
use crate::kinds::KindParser;
use crate::matcher::{MatchParser, by_one_of_identifying};
use crate::moment::Moment;
use crate::names::{Fact, RuleKind, near};
use crate::raw::{
    identifies, is_findable, key_path, misplaced, names_directly, refuse_misplaced, shown,
};
use crate::refusal::{Parsed, Refused, Report};
use crate::sections::Heading;

/// Refuses a section inside a match, with the form that takes no other line.
pub(crate) fn section_in_match(report: &mut Report, heading: &Heading) {
    let (Some(kind), Some(parts)) = (heading.kind, heading.inside_match()) else {
        return;
    };
    let kind = kind.name();
    let mut path = "match".to_owned();
    for part in parts {
        path = key_path(&path, part);
    }
    let within = path.strip_prefix("match.").unwrap_or(&path);
    let is_list = |part: &String| matches!(part.as_str(), "any-of" | "all-of");
    let instead = if parts.iter().any(is_list) {
        let list = parts.iter().position(is_list).unwrap_or_default();
        let list: Vec<&str> = parts
            .iter()
            .map(String::as_str)
            .take(list.saturating_add(1))
            .collect();
        format!(
            "write `{} = [{{ ... }}, {{ ... }}]` below `[{kind}.match]`, each entry on its own line",
            list.join(".")
        )
    } else {
        format!("write its lines below `[{kind}.match]`, as in `{within}.role = ...`")
    };
    let reason = format!("is a section, which takes every line after it; {instead}");
    report.refuse(&path, reason);
}

/// Refuses a rule without `key`, by the place TOML put the line in if it is
/// in the rule's match or action.
pub(crate) fn not_written(report: &mut Report, kind: RuleKind, rule: &Table, key: &str) -> Refused {
    match misplaced(rule, key) {
        Some(path) => refuse_misplaced(report, kind, &path, key),
        None => report.refuse(key, "is not written"),
    }
}

/// Reads one rule below its id.
pub(crate) struct RuleParser<'a> {
    pub(crate) report: &'a mut Report,
    pub(crate) kind: RuleKind,
    /// Whether the module is for every application.
    pub(crate) is_any: bool,
}

/// A kind of rule, as the parser reads it.
pub(crate) trait ReadRule: Sized {
    /// Its heading.
    const KIND: RuleKind;
    /// Reads one from a table whose keys and `id` are checked apart.
    fn read(parser: &mut RuleParser<'_>, table: &Table) -> Parsed<Self>;
}

impl ReadRule for WindowRule {
    const KIND: RuleKind = RuleKind::Window;

    fn read(parser: &mut RuleParser<'_>, table: &Table) -> Parsed<Self> {
        if table.contains_key("backend") {
            let reason = "cannot stand in a window rule, which is judged before the window has one";
            parser.report.refuse("backend", reason);
        }
        let (subject, action) = match parser.action(table) {
            Ok(value) => action::window(parser.report, value),
            Err(refused) => (Err(refused), Err(refused)),
        };
        let value = parser.matched(table)?;
        let mut matches = parser.matches(subject, Ok(Backends::Both), Vec::new(), Ok(()));
        match action {
            Err(refused) => {
                // Read for its own mistakes.
                let _ = matches.top::<EventRuleFact>(value);
                Err(refused)
            }
            Ok(WindowAction::ReadWith(backend)) => {
                let when = matches.whole::<WindowFact>(value)?;
                Ok(Self::ReadWith { backend, when })
            }
            Ok(WindowAction::TakePart(part)) => {
                let when = matches.whole::<OneOrMore<TextTest>>(value);
                if !matches.names_raw_class {
                    let reason = "must name `raw-window-class`, whose part it takes";
                    matches.report.refuse("match", reason);
                }
                Ok(Self::TakePart { part, when: when? })
            }
            Ok(WindowAction::Rename(class)) => {
                let when = matches.whole::<RenameFact>(value);
                let step = match (matches.names_raw_class, matches.names_unwrapped_class) {
                    (true, false) => Ok(ClassStep::Raw),
                    (false, true) => Ok(ClassStep::Unwrapped),
                    (true, true) | (false, false) => {
                        let reason = "must name either `raw-window-class` or \
                                      `unwrapped-window-class`, which says when the class is \
                                      renamed";
                        Err(matches.report.refuse("match", reason))
                    }
                };
                Ok(Self::Rename {
                    class,
                    when: when?,
                    step: step?,
                })
            }
        }
    }
}

impl ReadRule for EventRule {
    const KIND: RuleKind = RuleKind::Event;

    fn read(parser: &mut RuleParser<'_>, table: &Table) -> Parsed<Self> {
        let backends = parser.backends(table);
        let (does, action) = match parser.action(table) {
            Ok(value) => action::event(parser.report, value, table.get("match")),
            Err(refused) => (Err(refused), Err(refused)),
        };
        if does == Ok(OnEvent::Word(EventWord::UseInnerWindow)) {
            parser.inner_window(backends);
        }
        let value = parser.matched(table)?;
        let events = value.as_table().map(|matched| {
            let report = &mut *parser.report;
            KindParser {
                report,
                does,
                backends,
            }
            .events(matched)
        });
        let moments = match (does, &events) {
            (Ok(does), Some(events)) => {
                let each = events.known.iter();
                each.map(|event| Moment::latest(does, *event)).collect()
            }
            _ => Vec::new(),
        };
        let kinds = events.as_ref().map_or(Ok(()), |events| {
            events.all.as_ref().map(|_| ()).map_err(|refused| *refused)
        });
        let when = parser
            .matches(does.map(Subject::Event), backends, moments, kinds)
            .top::<EventRuleFact>(value);
        // What is no table has been refused as a match.
        let (Some(events), when) = (events, when?) else {
            return Err(parser.report.refuse("match", "must be a table of facts"));
        };
        let action = event_action(parser.report, action?, events.all?, backends?)?;
        Ok(Self { action, when })
    }
}

impl ReadRule for ControlRule {
    const KIND: RuleKind = RuleKind::Control;

    fn read(parser: &mut RuleParser<'_>, table: &Table) -> Parsed<Self> {
        let backends = parser.backends(table);
        let changes = parser
            .action(table)
            .and_then(|value| action::control(parser.report, value, backends, table.get("match")));
        let value = parser.matched(table)?;
        let mut matches = parser.matches(Ok(Subject::Control), backends, Vec::new(), Ok(()));
        let when = matches.whole::<RuleFact>(value);
        if let Ok(changes) = &changes {
            parser.copy_is_identified(changes, value);
        }
        Ok(Self {
            backends: backends?,
            when: when?,
            changes: changes?,
        })
    }
}

impl RuleParser<'_> {
    /// Reads a rule of the kind `R`, whose heading this parser has.
    pub(crate) fn rule<R: ReadRule>(&mut self, table: &Table) -> Parsed<R> {
        for key in table.keys() {
            if !matches!(key.as_str(), "id" | "match" | "action" | "backend") {
                self.unknown_key(key);
            }
        }
        let rule = R::read(self, table);
        if self.is_any
            && let Some(matched) = table.get("match")
            && !names_directly(matched, is_findable)
        {
            let reason = "in an any-application file must directly name a class, framework, \
                          automation id or activity";
            self.report.refuse("match", reason);
        }
        rule
    }

    /// The parser of its match.
    const fn matches(
        &mut self,
        subject: Parsed<Subject>,
        backends: Parsed<Backends>,
        moments: Vec<Moment>,
        kinds: Parsed<()>,
    ) -> MatchParser<'_> {
        MatchParser {
            report: self.report,
            kind: self.kind,
            subject,
            backends,
            moments,
            kinds,
            names_raw_class: false,
            names_unwrapped_class: false,
        }
    }

    fn action<'t>(&mut self, table: &'t Table) -> Parsed<&'t Value> {
        table
            .get("action")
            .ok_or_else(|| not_written(self.report, self.kind, table, "action"))
    }

    fn matched<'t>(&mut self, table: &'t Table) -> Parsed<&'t Value> {
        let matched = table.get("match");
        matched.ok_or_else(|| self.report.refuse("match", "is not written"))
    }

    fn unknown_key(&mut self, key: &str) {
        let kind = self.kind.name();
        let is_of_match = Fact::named(key).is_some()
            || Relative::named(key).is_some()
            || matches!(
                key,
                "missing" | "blank" | "current-focus" | "any-of" | "all-of" | "not"
            );
        let hint = if is_of_match {
            format!("; it must stand below `[{kind}.match]`")
        } else if EventWord::named(key).is_some() {
            format!("; it {}", action::is_a_word(key))
        } else if let Some(kind) = kind_with(key) {
            format!("; it must stand below `[{}.action]`", kind.name())
        } else {
            near(
                key,
                &["id", "match", "action", "backend"].map(str::to_owned),
            )
        };
        let reason = format!("is not a key of a rule{hint}");
        self.report.unknown(key, &reason);
    }

    fn backends(&mut self, table: &Table) -> Parsed<Backends> {
        match table.get("backend") {
            Some(value) => backend(value).map(Backends::Only).ok_or_else(|| {
                let reason = format!("{} is not \"uia\" or \"msaa\"", shown(value));
                self.report.unknown("backend", &reason)
            }),
            None => match misplaced(table, "backend") {
                Some(path) => Err(refuse_misplaced(self.report, self.kind, &path, "backend")),
                None => Ok(Backends::Both),
            },
        }
    }

    fn inner_window(&mut self, backends: Parsed<Backends>) {
        if matches!(backends, Ok(Backends::Both | Backends::Only(Backend::Uia))) {
            let reason = "`use-inner-window` needs `backend = \"msaa\"`";
            self.report.refuse("backend", reason);
        }
        if self.report.origin != Origin::BuiltIn {
            let reason = "`use-inner-window` is only for Verbatim's own rules";
            self.report.refuse("action.event", reason);
        }
    }

    /// Refuses a copy from another control, which is read on demand, unless
    /// the match says which controls the rule is about.
    fn copy_is_identified(&mut self, changes: &Changes, matched: &Value) {
        let is_from_near = changes
            .get()
            .texts
            .values()
            .any(|change| matches!(change, TextChange::Set(TextSource::Of(..), _)))
            || matches!(
                changes.get().level,
                Some(LevelChange::From(TextSource::Of(..)))
            );
        if is_from_near && !names_directly(matched, identifies) {
            let reason = format!(
                "copies a text from another control, so the match must directly say which \
                 controls the rule is about, {}",
                by_one_of_identifying()
            );
            self.report.refuse("action.set", reason);
        }
    }
}

/// The action on these events, all of which it may be written for.
fn event_action(
    report: &mut Report,
    act: EventAct,
    events: OneOrMore<Event>,
    backends: Backends,
) -> Parsed<EventAction> {
    let word = match act {
        EventAct::RedirectFocus(to) => return Ok(EventAction::RedirectFocus(to, backends)),
        EventAct::Word(word) => word,
    };
    let mut focus = |action| {
        // Every other kind has been refused.
        OneOrMore::new(events.iter().filter_map(|event| event.focus()))
            .map(|events| EventAction::Focus(action, events))
            .ok_or_else(|| report.refuse("match.kind", "names no event that moves the focus"))
    };
    match word {
        EventWord::Silent => focus(FocusAction::Silent),
        EventWord::SilentInSpeech => focus(FocusAction::SilentInSpeech),
        EventWord::TrustFocus => focus(FocusAction::TrustFocus),
        EventWord::AllowRepeat => focus(FocusAction::AllowRepeat),
        EventWord::UseInnerWindow => Ok(EventAction::UseInnerWindow),
        EventWord::Refuse => Ok(EventAction::Refuse(events)),
        EventWord::AllowAnySource => Ok(EventAction::AllowAnySource(events)),
    }
}
