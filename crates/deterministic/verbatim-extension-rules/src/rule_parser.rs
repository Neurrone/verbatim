//! Reads one rule below its heading ("A rule's parts" in the design).

use toml::{Table, Value};
use verbatim_model::Backend;
use verbatim_rule_types::{
    Backends, Changes, ClassStep, ControlRule, Event, EventAction, EventRule, EventRuleFact,
    FocusAction, FocusKind, LevelChange, OneOrMore, Origin, RenameFact, RuleFact, TextChange,
    TextSource, TextTest, Vocabulary as _, WindowFact, WindowRule,
};

use crate::action::{
    self, EventAct, EventWord, OnEvent, Subject, WindowAction, backend, kind_with,
};
use crate::advice::{by_one_of_identifying, is_control, one_of_findable};
use crate::kinds::KindParser;
use crate::matcher::{MatchParser, is_of};
use crate::moment::{Judged, Moment, PlacedRule};
use crate::names::{Fact, RuleKind, near};
use crate::raw::{
    identifies, is_findable, key_path, misplaced, names_directly, refuse_misplaced, shown,
};
use crate::refusal::{Parsed, Refused, Report};
use crate::sections::Heading;
use crate::support::Needed;

/// The place of a section inside a match, and the form to write in its stead,
/// which takes no other line; `None` for any other section.
pub(crate) fn instead_of_section(heading: &Heading) -> Option<(String, String)> {
    let parts = heading.inside_match()?;
    let kind = heading.kind?.name();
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
        format!("write its lines below `[{kind}.match]`, each beginning with `{within}.`")
    };
    Some((path, instead))
}

/// Refuses a section inside a match.
pub(crate) fn section_in_match(report: &mut Report, heading: &Heading) {
    if let Some((path, instead)) = instead_of_section(heading) {
        let reason = format!("is a section, which takes every line after it; {instead}");
        report.refuse(&path, reason);
    }
}

/// Refuses a rule without `key`, by the place TOML put the line in if it is
/// in the rule's match or action.
pub(crate) fn not_written(report: &mut Report, kind: RuleKind, rule: &Table, key: &str) -> Refused {
    if let Some(path) = misplaced(rule, key) {
        return refuse_misplaced(report, kind, &path, key);
    }
    // Without a heading of its own, an action falls into the match.
    if key == "action" {
        for word in action::words() {
            if let Some(path) = misplaced(rule, &word) {
                return refuse_misplaced(report, kind, &path, &word);
            }
        }
    }
    report.refuse(key, "is not written")
}

/// Reads one rule below its id.
pub(crate) struct RuleParser<'a, 's> {
    pub(crate) report: &'a mut Report<'s>,
    pub(crate) kind: RuleKind,
    /// Whether the module is for every application.
    pub(crate) is_any: bool,
}

/// A kind of rule, as the parser reads it.
pub(crate) trait ReadRule: Judged + Sized {
    /// Its heading.
    const KIND: RuleKind;
    /// Reads one from a table whose keys and `id` are checked apart.
    fn read(parser: &mut RuleParser<'_, '_>, table: &Table) -> Parsed<Self>;
    /// The same once what it needs is known, by which one that could be judged in
    /// two places is given its own.
    fn placed(self, _report: &Report<'_>) -> Self {
        self
    }
}

impl ReadRule for WindowRule {
    const KIND: RuleKind = RuleKind::Window;

    fn read(parser: &mut RuleParser<'_, '_>, table: &Table) -> Parsed<Self> {
        if table.contains_key("backend") {
            let reason = "cannot stand in a window rule, which is judged before the window has one";
            parser.report.refuse("backend", reason);
        }
        let (does, action) = match parser.action(table) {
            Ok(value) => action::window(parser.report, value),
            Err(refused) => (Err(refused), Err(refused)),
        };
        let (value, _) = parser.matched(table)?;
        let subject = Subject::Window(does);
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

impl ReadRule for PlacedRule {
    const KIND: RuleKind = RuleKind::Event;

    fn read(parser: &mut RuleParser<'_, '_>, table: &Table) -> Parsed<Self> {
        let backends = parser.backends(table);
        let (does, action) = match parser.action(table) {
            Ok(value) => action::event(parser.report, value, table.get("match")),
            Err(refused) => (Err(refused), Err(refused)),
        };
        if does == Ok(OnEvent::Word(EventWord::UseInnerWindow)) {
            parser.inner_window(backends);
        }
        let (value, matched) = parser.matched(table)?;
        let events = KindParser {
            report: &mut *parser.report,
            does,
            backends,
        }
        .events(matched);
        let moments = does.map_or_else(
            |_| Vec::new(),
            |does| {
                // A foreground comes whichever backend reads the window, so a rule
                // for both names nothing of its object, which only MSAA's read has.
                let is_for_both = backends == Ok(Backends::Both);
                let latest = |event: &Event| {
                    let latest = Moment::latest(does, *event);
                    if is_for_both && latest == Moment::FocusRead(FocusKind::Foreground) {
                        Moment::Arrived(*event)
                    } else {
                        latest
                    }
                };
                events.known.iter().map(latest).collect()
            },
        );
        let kinds = events.all.as_ref().map(|_| ()).map_err(|refused| *refused);
        let when = parser
            .matches(Subject::Event(does), backends, moments, kinds)
            .top::<EventRuleFact>(value);
        if does == Ok(OnEvent::RedirectFocus) {
            let (path, does) = (
                "action.redirect-focus",
                "moves the focus to another control",
            );
            parser.is_identified(path, does, value, backends);
        }
        let action = event_action(parser.report, action?, events.all?)?;
        let rule = EventRule {
            action,
            when: when?,
        };
        Ok(Self::new(rule, parser.report.origin))
    }

    fn placed(self, report: &Report<'_>) -> Self {
        self.placed(report)
    }
}

impl ReadRule for ControlRule {
    const KIND: RuleKind = RuleKind::Control;

    fn read(parser: &mut RuleParser<'_, '_>, table: &Table) -> Parsed<Self> {
        let backends = parser.backends(table);
        let changes = parser
            .action(table)
            .and_then(|value| action::control(parser.report, value, backends, table.get("match")));
        let (value, _) = parser.matched(table)?;
        let each = backends.iter().flat_map(|backends| backends.each());
        let moments = each.map(|backend| Moment::ControlRead(*backend)).collect();
        let mut matches = parser.matches(Subject::Control, backends, moments, Ok(()));
        let when = matches.whole::<RuleFact>(value);
        if let Ok(changes) = &changes {
            parser.copy_is_identified(changes, value, backends);
        }
        Ok(Self {
            backends: backends?,
            when: when?,
            changes: changes?,
        })
    }
}

impl<'s> RuleParser<'_, 's> {
    /// Reads a rule of the kind `R`, whose heading this parser has.
    pub(crate) fn rule<R: ReadRule>(&mut self, table: &Table) -> Parsed<R> {
        for key in table.keys() {
            if !matches!(key.as_str(), "id" | "match" | "action" | "backend") {
                self.unknown_key(key);
            }
        }
        let rule = R::read(self, table);
        if self.is_any
            && let Some(matched) = table.get("match").filter(|matched| matched.is_table())
            && !names_directly(matched, is_findable)
        {
            let reason = format!(
                "in an any-application file must directly name {}",
                one_of_findable()
            );
            self.report.refuse("match", reason);
        }
        if !self.is_any {
            self.report.needs("match", Needed::Program);
        }
        let rule = rule.map(|rule| rule.placed(self.report));
        let moments = rule.as_ref().ok().map(Judged::moments);
        let moments = moments.map(|moments| self.report.heard(moments));
        self.report.refuse_unsupported(moments.as_deref());
        rule
    }

    /// The parser of its match.
    const fn matches(
        &mut self,
        subject: Subject,
        backends: Parsed<Backends>,
        moments: Vec<Moment>,
        kinds: Parsed<()>,
    ) -> MatchParser<'_, 's> {
        MatchParser {
            report: self.report,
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

    /// The match, and the table that it is.
    fn matched<'t>(&mut self, table: &'t Table) -> Parsed<(&'t Value, &'t Table)> {
        let Some(matched) = table.get("match") else {
            return Err(self.report.refuse("match", "is not written"));
        };
        let table = matched.as_table().map(|table| (matched, table));
        table.ok_or_else(|| {
            let reason = format!(
                "must be a table of facts: write `[{}.match]`, in single brackets, and the facts \
                 below it",
                self.kind.name()
            );
            self.report.refuse("match", reason)
        })
    }

    fn unknown_key(&mut self, key: &str) {
        let kind = self.kind.name();
        let is_of_match = Fact::named(key).is_some()
            || is_control(key)
            || matches!(key, "missing" | "blank" | "any-of" | "all-of" | "not");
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
        if backends.is_ok_and(|backends| backends != Backends::Only(Backend::Msaa)) {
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
    fn copy_is_identified(
        &mut self,
        changes: &Changes,
        matched: &Value,
        backends: Parsed<Backends>,
    ) {
        let is_from_near = changes
            .get()
            .texts
            .values()
            .any(|change| matches!(change, TextChange::Set(TextSource::Of(..), _)))
            || matches!(
                changes.get().level,
                Some(LevelChange::From(TextSource::Of(..)))
            );
        if is_from_near {
            let does = "copies a text from another control";
            self.is_identified("action.set", does, matched, backends);
        }
    }

    /// Refuses the action at `path`, which does what needs it, unless the
    /// match says which controls the rule is about.
    fn is_identified(
        &mut self,
        path: &str,
        does: &str,
        matched: &Value,
        backends: Parsed<Backends>,
    ) {
        if !names_directly(matched, identifies) {
            let reason = format!(
                "{does}, so the match must directly say which controls the rule is about, {}",
                by_one_of_identifying(|fact| is_of(fact.of(), backends))
            );
            self.report.refuse(path, reason);
        }
    }
}

/// The action on these events, all of which it may be written for.
fn event_action(
    report: &mut Report,
    act: EventAct,
    events: OneOrMore<Event>,
) -> Parsed<EventAction> {
    let mut focuses = || {
        // Every other kind has been refused.
        OneOrMore::new(events.iter().filter_map(|event| event.focus()))
            .ok_or_else(|| report.refuse("match.kind", "names no event that moves the focus"))
    };
    let word = match act {
        EventAct::RedirectFocus(to) => return Ok(EventAction::RedirectFocus(to, focuses()?)),
        EventAct::Word(word) => word,
    };
    let mut focus = |action| Ok(EventAction::Focus(action, focuses()?));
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
