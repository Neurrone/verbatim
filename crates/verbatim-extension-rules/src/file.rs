//! Reads a `module.toml` ("A rule's parts" in the design).

use std::collections::BTreeSet;

use toml::de::DeTable;
use toml::{Table, Value};
use verbatim_model::Backend;
use verbatim_model::class::NonEmptyString;

use crate::action::{self, Action, EventWord, Subject, backend, is_change};
use crate::event::Event;
use crate::matcher::{MatchParser, by_one_of_identifying, word};
use crate::moment::Moment;
use crate::names::{Behaviour, Fact, MsaaKind, Property, Relative, UiaKind, Vocabulary, near};
use crate::raw::{
    identifies, is_findable, key_path, misplaced, names_directly, refuse_misplaced, shown,
};
use crate::refusal::{NOT_YET, Parsed, Refusal, Refused, Report, RuleName, Warning};
use crate::rule::{
    About, Backends, Changes, ClassStep, EventAction, EventRule, EventRuleFact, FocusAction,
    LevelChange, OneOrMore, RenameFact, Rule, RuleFact, TextChange, TextSource, WindowFact,
    WindowRule,
};
use crate::sections::{Section, inside_matches};
use crate::values::{OneOf, TextTest, tests};

/// Whose file it is, which decides what it may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// One of Verbatim's own.
    BuiltIn,
    /// A package's, whose manifest says which Verbatim it needs.
    Installed,
    /// The developer folder's, which has no manifest.
    DeveloperFolder,
}

/// What the Verbatim that loads a file can act on yet. A rule that names
/// another behaviour or kind of event is refused by that name, so that it
/// never seems to work. `kind = "any"` names no kind, so it loads and also
/// covers those that never come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Supported {
    /// The behaviours Core has.
    pub behaviours: BTreeSet<Behaviour>,
    /// The events it hears.
    pub events: BTreeSet<Event>,
}

/// A good `module.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// The programs it is for.
    pub applications: Applications,
    /// Its rules, the later of two that conflict winning.
    pub rules: Vec<Rule>,
    /// What its author should change though it works.
    pub warnings: Vec<Warning>,
}

/// The programs a module is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applications {
    /// Every one.
    Any,
    /// These.
    Programs {
        /// Their names.
        names: OneOrMore<ProgramName>,
        /// Whether Verbatim stays silent in them.
        sleep_mode: bool,
    },
}

/// A program's name without `.exe` or `.bin`, in lower case, since letters'
/// case does not count.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProgramName(NonEmptyString);

impl ProgramName {
    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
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
    let module = match text.parse::<Table>() {
        Ok(table) => module(&mut report, &table, &inside_matches(text)),
        Err(first) => {
            // Reading on after a mistake finds the others.
            let (_, errors) = DeTable::parse_recoverable(text);
            for error in &errors {
                report.refuse("", not_toml(text, error));
            }
            Err(report.refuse("", not_toml(text, &first)))
        }
    };
    match module {
        Ok((applications, rules)) if report.refusals.is_empty() => Ok(Module {
            applications,
            rules,
            warnings: report.warnings,
        }),
        Ok(_) | Err(Refused { .. }) => Err(report.refusals),
    }
}

/// What is wrong with a text that is not TOML, and where: the library's own
/// message is a drawing of several lines.
fn not_toml(text: &str, error: &toml::de::Error) -> String {
    let message = error.message().replace('\n', " ");
    let Some(span) = error.span() else {
        return format!("the file is not valid TOML: {message}");
    };
    let before = text.get(..span.start).unwrap_or(text);
    let line = before.matches('\n').count().saturating_add(1);
    let of_line = before.rsplit('\n').next().unwrap_or_default();
    let of_line = of_line.trim_start_matches('\u{feff}');
    let column = of_line.chars().count().saturating_add(1);
    let word = text.get(span).unwrap_or_default();
    // It takes a bare word for the start of the value it looks most like.
    let is_bare = [
        "string values must be quoted",
        "invalid float",
        "invalid boolean",
    ]
    .iter()
    .any(|start| message.starts_with(start));
    let what = if is_bare && word.is_empty() {
        "a value is missing here".to_owned()
    } else if is_bare && matches!(word.to_lowercase().as_str(), "true" | "false") {
        format!("`{word}` must be written `{}`", word.to_lowercase())
    } else if is_bare {
        format!("`{word}` is not a value; a text must stand in straight quotes, \"like this\"")
    } else if message.starts_with("missing escaped value") {
        r"the `\` before it must be written `\\`".to_owned()
    } else {
        message
    };
    format!("line {line}, column {column} is not valid TOML: {what}")
}

fn module(
    report: &mut Report,
    table: &Table,
    sections: &[Section],
) -> Parsed<(Applications, Vec<Rule>)> {
    for key in table.keys() {
        if LATER_KEYS.contains(&key.as_str()) {
            report.refuse(key, NOT_YET);
        } else if !matches!(key.as_str(), "applications" | "sleep-mode" | "rules") {
            let known = ["applications", "sleep-mode", "rules"].map(str::to_owned);
            let reason = format!("is not a key of `module.toml`{}", near(key, &known));
            report.unknown(key, &reason);
        }
    }
    let applications = applications(report, table);
    let is_any = table.get("applications").and_then(Value::as_str) == Some("any");
    let rules = rules(report, table.get("rules"), is_any, sections);
    report.rule = None;
    Ok((applications?, rules?))
}

fn applications(report: &mut Report, table: &Table) -> Parsed<Applications> {
    let key = "applications";
    let sleep_mode = match table.get("sleep-mode") {
        None => Ok(false),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| report.refuse("sleep-mode", "must be true or false")),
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
        programs.parse(|name| program(name).map_err(|reason| report.refuse(key, reason)))?;
    Ok(Applications::Programs {
        names,
        sleep_mode: sleep_mode?,
    })
}

/// One program's name, or why it is none.
fn program(value: &Value) -> Result<ProgramName, String> {
    let name = value.as_str().map(str::to_lowercase);
    let name = name
        .and_then(NonEmptyString::new)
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
    Ok(ProgramName(name))
}

fn rules(
    report: &mut Report,
    value: Option<&Value>,
    is_any: bool,
    sections: &[Section],
) -> Parsed<Vec<Rule>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let tables: Option<Vec<&Table>> = value
        .as_array()
        .and_then(|list| list.iter().map(Value::as_table).collect());
    let Some(tables) = tables else {
        let reason = "must be written as `[[rules]]` tables";
        return Err(report.refuse("rules", reason));
    };
    let mut seen = BTreeSet::new();
    let mut rules = Vec::new();
    for (number, table) in (1_usize..).zip(tables) {
        let id = table.get("id").and_then(Value::as_str).unwrap_or_default();
        let id = NonEmptyString::new(id.to_owned());
        report.rule = Some(match &id {
            Some(id) => RuleName::Id(id.as_str().to_owned()),
            None => RuleName::Number(number),
        });
        let id = match id {
            Some(id) if seen.insert(id.clone()) => Ok(id),
            Some(_) => Err(report.refuse("id", "is used by an earlier rule of this file")),
            None if table.contains_key("id") => {
                Err(report.refuse("id", "must be a text that is not empty"))
            }
            None => Err(not_written(report, table, "id")),
        };
        for section in sections.iter().filter(|section| section.rule == number) {
            section_in_match(report, &section.parts);
        }
        let about = RuleParser { report, is_any }.about(table);
        rules.push(id.and_then(|id| Ok(Rule { id, about: about? })));
    }
    rules.into_iter().collect()
}

/// Refuses a section inside a match, with the form that takes no other line.
fn section_in_match(report: &mut Report, parts: &[String]) {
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
            "write `{} = [{{ ... }}, {{ ... }}]` below `[rules.match]`, each entry on its own line",
            list.join(".")
        )
    } else {
        format!("write its lines below `[rules.match]`, as in `{within}.role = ...`")
    };
    let reason = format!("is a section, which takes every line after it; {instead}");
    report.refuse(&path, reason);
}

/// Refuses a rule without `key`, by the place TOML put the line in if it is
/// in the rule's match or action.
fn not_written(report: &mut Report, rule: &Table, key: &str) -> Refused {
    match misplaced(rule, key) {
        Some(path) => refuse_misplaced(report, &path, key),
        None => report.refuse(key, "is not written"),
    }
}

/// Reads one rule below its id.
struct RuleParser<'a> {
    report: &'a mut Report,
    /// Whether the module is for every application.
    is_any: bool,
}

impl RuleParser<'_> {
    fn about(&mut self, table: &Table) -> Parsed<About> {
        for key in table.keys() {
            if !matches!(key.as_str(), "id" | "match" | "action" | "backend") {
                self.unknown_key(key);
            }
        }
        let backends = self.backends(table);
        let (subject, action) = if let Some(value) = table.get("action") {
            action::parse(self.report, value, backends, table.get("match"))
        } else {
            let refused = not_written(self.report, table, "action");
            (Err(refused), Err(refused))
        };
        let is_on_window = matches!(subject, Ok(Subject::ReadWith | Subject::ReadClassAs { .. }));
        if is_on_window && table.contains_key("backend") {
            let reason = "cannot stand in a rule on a window, such as `read-with` or \
                          `read-class-as`";
            self.report.refuse("backend", reason);
        }
        let Some(value) = table.get("match") else {
            return Err(self.report.refuse("match", "is not written"));
        };
        let events = match (subject, value.as_table()) {
            (Ok(Subject::Event(word)), Some(matched)) => Some(self.events(word, matched, backends)),
            _ => None,
        };
        if subject == Ok(Subject::Event(EventWord::UseInnerWindow)) {
            self.inner_window(backends);
        }
        let moments = match (subject, &events) {
            (Ok(Subject::ReadWith | Subject::ReadClassAs { .. }), _) => {
                vec![Moment::BackendChosen]
            }
            (Ok(Subject::Control), _) => backends.map_or_default(Moment::of_control),
            (Ok(Subject::Event(word)), Some(events)) => {
                let each = events.known.iter();
                each.map(|event| Moment::latest(word, *event)).collect()
            }
            (Ok(Subject::Event(_)) | Err(Refused { .. }), _) => Vec::new(),
        };
        let mut parser = MatchParser {
            report: self.report,
            subject,
            backends,
            moments,
            kinds: events.as_ref().map_or(Ok(()), |events| {
                events.all.as_ref().map(|_| ()).map_err(|e| *e)
            }),
            names_raw_class: false,
            names_unwrapped_class: false,
        };
        let about = match action {
            Err(refused) => {
                // Read for its own mistakes.
                let _ = parser.top::<EventRuleFact>(value);
                Err(refused)
            }
            Ok(Action::ReadWith(backend)) => parser
                .whole::<WindowFact>(value)
                .map(|when| About::Window(WindowRule::ReadWith { backend, when })),
            Ok(Action::TakePart(part)) => {
                let when = parser.whole::<OneOrMore<TextTest>>(value);
                if !parser.names_raw_class {
                    let reason = "must name `raw-window-class`, whose part it takes";
                    parser.report.refuse("match", reason);
                }
                when.map(|when| About::Window(WindowRule::TakePart { part, when }))
            }
            Ok(Action::Rename(class)) => {
                let when = parser.whole::<RenameFact>(value);
                let step = match (parser.names_raw_class, parser.names_unwrapped_class) {
                    (true, false) => Ok(ClassStep::Raw),
                    (false, true) => Ok(ClassStep::Unwrapped),
                    (true, true) | (false, false) => {
                        let reason = "must name either `raw-window-class` or \
                                      `unwrapped-window-class`, which says when the class is \
                                      renamed";
                        Err(parser.report.refuse("match", reason))
                    }
                };
                when.and_then(|when| {
                    Ok(About::Window(WindowRule::Rename {
                        class,
                        step: step?,
                        when,
                    }))
                })
            }
            Ok(Action::Control(changes)) => {
                let when = parser.whole::<RuleFact>(value);
                self.copy_is_identified(&changes, value);
                when.and_then(|when| {
                    Ok(About::Control {
                        backends: backends?,
                        when,
                        changes,
                    })
                })
            }
            Ok(Action::Event(word)) => {
                let when = parser.top::<EventRuleFact>(value);
                match events {
                    None => when.map(|_| ()).and_then(|()| Err(self.no_kind())),
                    Some(events) => when.and_then(|when| {
                        Ok(About::Event(EventRule {
                            action: self.event_action(word, events.all?)?,
                            when,
                        }))
                    }),
                }
            }
        };
        if self.is_any && !names_directly(value, is_findable) {
            let reason = "in an any-application file must directly name a class, framework, \
                          automation id or activity";
            self.report.refuse("match", reason);
        }
        about
    }

    fn unknown_key(&mut self, key: &str) {
        let is_of_match = Fact::named(key).is_some()
            || Relative::named(key).is_some()
            || matches!(
                key,
                "missing" | "blank" | "current-focus" | "any-of" | "all-of" | "not"
            );
        let hint = if is_of_match {
            "; it must stand below `[rules.match]`".to_owned()
        } else if EventWord::named(key).is_some() {
            format!("; write `action = \"{key}\"`")
        } else if is_change(key) {
            "; it must stand below `[rules.action]`".to_owned()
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
                Some(path) => Err(refuse_misplaced(self.report, &path, "backend")),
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
            self.report.refuse("action", reason);
        }
    }

    /// Refuses a copy from another control, which is read on demand, unless
    /// the match says which controls the rule is about.
    fn copy_is_identified(&mut self, changes: &Changes, matched: &Value) {
        let is_from_near = changes
            .texts
            .values()
            .any(|change| matches!(change, TextChange::Set(TextSource::Of(..), _)))
            || matches!(changes.level, Some(LevelChange::From(TextSource::Of(..))));
        if is_from_near && !names_directly(matched, identifies) {
            let reason = format!(
                "copies a text from another control, so the match must directly say which \
                 controls the rule is about, {}",
                by_one_of_identifying()
            );
            self.report.refuse("action.set", reason);
        }
    }

    fn no_kind(&mut self) -> Refused {
        let reason = "is not written; \"any\" covers every kind";
        self.report.refuse("match.kind", reason)
    }

    fn event_action(&mut self, word: EventWord, events: OneOrMore<Event>) -> Parsed<EventAction> {
        let focus = |parser: &mut Self, action| {
            // Every other kind has been refused.
            OneOrMore::new(events.iter().filter_map(|event| event.focus()))
                .map(|events| EventAction::Focus(action, events))
                .ok_or_else(|| parser.no_kind())
        };
        match word {
            EventWord::Silent => focus(self, FocusAction::Silent),
            EventWord::SilentInSpeech => focus(self, FocusAction::SilentInSpeech),
            EventWord::TrustFocus => focus(self, FocusAction::TrustFocus),
            EventWord::AllowRepeat => focus(self, FocusAction::AllowRepeat),
            EventWord::UseInnerWindow => Ok(EventAction::UseInnerWindow),
            EventWord::Refuse => Ok(EventAction::Refuse(events)),
            EventWord::Accept => Ok(EventAction::Accept(events)),
        }
    }

    /// The events of a rule on an event, from the `kind` at the top of its
    /// match.
    fn events(&mut self, word: EventWord, matched: &Table, backends: Parsed<Backends>) -> Events {
        let path = "match.kind";
        let Some(value) = matched.get("kind") else {
            return Events {
                known: Vec::new(),
                all: Err(self.no_kind()),
            };
        };
        let kinds: Vec<KindWord> =
            match tests::<OneOf<KindWord>>(self.report, Fact::Kind, value, path) {
                Ok(kinds) => kinds.into_first().0.iter().copied().collect(),
                Err(refused) => {
                    return Events {
                        known: Vec::new(),
                        all: Err(refused),
                    };
                }
            };
        let mut all = Ok(());
        let mut known: Vec<Event> = Vec::new();
        for kind in kinds {
            if let Err(refused) = self.is_allowed(word, kind) {
                all = Err(refused);
                continue;
            }
            let Ok(backends) = backends else { continue };
            let sent: Vec<Vec<Event>> = backends
                .each()
                .iter()
                .map(|backend| kind.sent_by(*backend))
                .collect();
            if sent.iter().any(Vec::is_empty) {
                all = Err(self.never_sent(kind, backends));
                continue;
            }
            for event in sent.into_iter().flatten() {
                if kind != KindWord::Any && !self.report.supported.events.contains(&event) {
                    all = Err(self.report.refuse(path, format!("{event} {NOT_YET}")));
                }
                if !known.contains(&event) {
                    known.push(event);
                }
            }
        }
        if let Err(refused) = self.names_a_property_of_each(matched, &known) {
            all = Err(refused);
        }
        let all = backends
            .and(all)
            .and_then(|()| OneOrMore::new(known.iter().copied()).ok_or_else(|| self.no_kind()));
        Events { known, all }
    }

    /// Whether the action may be written for this kind.
    fn is_allowed(&mut self, word: EventWord, kind: KindWord) -> Parsed<()> {
        let is_focus = |kind: KindWord| match kind {
            KindWord::Any => false,
            KindWord::One(name) => {
                Event::named(Backend::Msaa, name).is_some_and(|event| event.focus().is_some())
            }
        };
        let (allowed, is_allowed) = match word {
            EventWord::Refuse | EventWord::Accept => return Ok(()),
            EventWord::UseInnerWindow => ("focus", kind == KindWord::One("focus")),
            EventWord::Silent
            | EventWord::SilentInSpeech
            | EventWord::TrustFocus
            | EventWord::AllowRepeat => ("focus, foreground, menu-start", is_focus(kind)),
        };
        if is_allowed {
            return Ok(());
        }
        let reason = format!(
            "`{}` is only for {allowed}, not \"{}\"{}",
            word.name(),
            kind.name(),
            if matches!(word, EventWord::Silent | EventWord::SilentInSpeech) {
                "; to leave out any other event, write `action = \"refuse\"`"
            } else {
                ""
            }
        );
        Err(self.report.refuse("match.kind", reason))
    }

    /// Refuses a kind that one of the rule's backends never sends.
    fn never_sent(&mut self, kind: KindWord, backends: Backends) -> Refused {
        let mut sends = Backends::Both.each().iter().copied();
        let sender = sends.find(|backend| !kind.sent_by(*backend).is_empty());
        let only = sender.map_or_else(String::new, |sender| {
            format!("; only with \"{}\"", word(sender))
        });
        let with = match backends {
            Backends::Only(backend) => format!("with `backend = \"{}\"`", word(backend)),
            Backends::Both => "by both backends, which a rule with no `backend` covers".to_owned(),
        };
        let reason = format!("\"{}\" is never sent {with}{only}", kind.name());
        self.report.refuse("match.kind", reason)
    }

    /// Refuses a change of which the properties at the top of the match
    /// name none, since it would never match.
    fn names_a_property_of_each(&mut self, matched: &Table, events: &[Event]) -> Parsed<()> {
        let Some(value) = matched.get("property") else {
            return Ok(());
        };
        let list = value.as_table().and_then(|table| table.get("any-of"));
        let list = list.unwrap_or(value);
        let named: Vec<Property> = match list.as_array() {
            Some(list) => list.iter().collect(),
            None => vec![list],
        }
        .into_iter()
        .filter_map(|each| each.as_str().and_then(Property::named))
        .collect();
        let of = |event: &Event| match event {
            Event::Uia(kind) => kind.properties(),
            Event::Msaa(_) => &[],
        };
        let is_told = |event: &Event| of(event).iter().any(|each| named.contains(each));
        // Other mistakes have their own refusals.
        if events.iter().any(|event| of(event).is_empty()) || !events.iter().any(is_told) {
            return Ok(());
        }
        let mut result = Ok(());
        for event in events.iter().filter(|event| !is_told(event)) {
            let reason = format!(
                "names no property of \"{}\", so that kind would never match",
                event.name()
            );
            result = Err(self.report.refuse("match.property", reason));
        }
        result
    }
}

/// The events a rule covers.
struct Events {
    /// Those whose kinds were good, for the checks of the match.
    known: Vec<Event>,
    /// All of them, if every kind was.
    all: Parsed<OneOrMore<Event>>,
}

/// A `kind` as a rule names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KindWord {
    /// Every kind the rule's backends send.
    Any,
    /// One of this name, which one backend or both send.
    One(&'static str),
}

impl KindWord {
    const fn name(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::One(name) => name,
        }
    }

    /// The events it covers of those `backend` sends.
    fn sent_by(self, backend: Backend) -> Vec<Event> {
        match self {
            Self::Any => Event::sent_by(backend),
            Self::One(name) => Event::named(backend, name).into_iter().collect(),
        }
    }
}

impl Vocabulary for KindWord {
    fn named(name: &str) -> Option<Self> {
        if name == "any" {
            return Some(Self::Any);
        }
        let msaa = MsaaKind::named(name).map(MsaaKind::name);
        msaa.or_else(|| UiaKind::named(name).map(UiaKind::name))
            .map(Self::One)
    }

    fn names() -> Vec<String> {
        let mut names = MsaaKind::names();
        names.extend(UiaKind::names());
        names.push(Self::Any.name().to_owned());
        names
    }
}
