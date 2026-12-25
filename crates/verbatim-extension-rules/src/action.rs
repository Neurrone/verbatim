//! Reads a rule's action, and what it says the rule is about.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use toml::{Table, Value};
use verbatim_model::Backend;
use verbatim_model::class::NonEmptyString;

use crate::matcher::redirect_target;
use crate::names::{
    Behaviour, OneStep, Presentation, SpokenText, Text, Transform, Vocabulary, names, near,
};
use crate::planned::{RoleName, StateName};
use crate::raw::{refuse_misplaced, shown};
use crate::refusal::{NOT_YET, Parsed, Refused, Report};
use crate::rule::{
    Backends, Change, Changes, ClassPart, LevelChange, Redirect, TextChange, TextSource,
};

names! {
    /// The word of an action on an event.
    EventWord {
        Refuse = "refuse",
        Silent = "silent",
        SilentInSpeech = "silent-in-speech",
        Accept = "accept",
        TrustFocus = "trust-focus",
        AllowRepeat = "allow-repeat",
        UseInnerWindow = "use-inner-window",
    }

    /// The key of an action on a window.
    WindowWord {
        ReadWith = "read-with",
        ReadClassAs = "read-class-as",
    }

    /// The key of an action on a control.
    ControlWord {
        Set = "set",
        Transform = "transform",
        Clear = "clear",
        AddStates = "add-states",
        RemoveStates = "remove-states",
        AddBehaviours = "add-behaviours",
        RemoveBehaviours = "remove-behaviours",
        RedirectFocus = "redirect-focus",
    }

    /// What `set` can change.
    Settable {
        Role = "role",
        Name = "name",
        Value = "value",
        Description = "description",
        Presentation = "presentation",
        Level = "level",
        AnnouncedAsContainer = "announced-as-container",
    }

    /// What `clear` can empty.
    Cleared {
        Name = "name",
        Value = "value",
        Description = "description",
        Position = "position",
    }
}

/// What an action says its rule is about, known even when the action's
/// values are wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Subject {
    /// A window, by the interface that reads it.
    ReadWith,
    /// A window, by its class.
    ReadClassAs {
        /// Whether it gives a fixed name, not a part of the real one.
        is_fixed: bool,
    },
    /// An event.
    Event(EventWord),
    /// A control.
    Control,
}

/// An action whose values are good.
pub(crate) enum Action {
    ReadWith(Backend),
    Rename(NonEmptyString),
    TakePart(ClassPart),
    Event(EventWord),
    Control(Box<Changes>),
}

/// Reads an action: what the rule is about, and the action itself.
pub(crate) fn parse(
    report: &mut Report,
    value: &Value,
    backends: Parsed<Backends>,
) -> (Parsed<Subject>, Parsed<Action>) {
    if let Some(word) = value.as_str() {
        return one_word(report, word);
    }
    if value.is_array() {
        let reason = "is a list; a rule on an event has exactly one action";
        let refused = report.refuse("action", reason);
        return (Err(refused), Err(refused));
    }
    let Some(table) = value.as_table().filter(|table| !table.is_empty()) else {
        let reason = "must be one word or a table with a change";
        let refused = report.refuse("action", reason);
        return (Err(refused), Err(refused));
    };
    let mut wrong = Ok(());
    let subject = subject(report, table, &mut wrong);
    let read_with = table.get("read-with").map(|value| read_with(report, value));
    let class = table.get("read-class-as").map(|value| class(report, value));
    let changes = Changing::new(report, backends).parse(table);
    let action = match (subject, read_with, class) {
        (Err(refused), ..) => Err(refused),
        (Ok(Subject::Event(word)), ..) => Ok(Action::Event(word)),
        (Ok(Subject::ReadWith), Some(backend), _) => backend.map(Action::ReadWith),
        (Ok(Subject::ReadClassAs { .. }), _, Some(class)) => class,
        // The two that cannot be: the subject says that the key is there.
        (Ok(Subject::Control | Subject::ReadWith | Subject::ReadClassAs { .. }), ..) => {
            changes.map(|changes| Action::Control(Box::new(changes)))
        }
    };
    (subject, wrong.and(action))
}

fn one_word(report: &mut Report, word: &str) -> (Parsed<Subject>, Parsed<Action>) {
    if let Some(event) = EventWord::named(word) {
        return (Ok(Subject::Event(event)), Ok(Action::Event(event)));
    }
    let subject = match (WindowWord::named(word), ControlWord::named(word)) {
        (Some(WindowWord::ReadWith), _) => Subject::ReadWith,
        (Some(WindowWord::ReadClassAs), _) => Subject::ReadClassAs { is_fixed: true },
        (None, Some(_)) => Subject::Control,
        (None, None) => {
            let reason = format!(
                "\"{word}\" is not an action{}",
                near(word, &EventWord::names())
            );
            let refused = report.unknown("action", &reason);
            return (Err(refused), Err(refused));
        }
    };
    let reason = format!("\"{word}\" needs a value; write it below `[rules.action]`");
    let refused = report.refuse("action", reason);
    (Ok(subject), Err(refused))
}

/// What the keys of an action's table say the rule is about.
fn subject(report: &mut Report, table: &Table, wrong: &mut Parsed<()>) -> Parsed<Subject> {
    let mut on_window = Vec::new();
    let mut on_event = Vec::new();
    let mut on_control = Vec::new();
    for key in table.keys() {
        let path = format!("action.{key}");
        if let Some(word) = WindowWord::named(key) {
            on_window.push(word);
        } else if let Some(word) = EventWord::named(key) {
            on_event.push(word);
            let reason = format!("is one word; write `action = \"{key}\"` above `[rules.match]`");
            *wrong = Err(report.refuse(&path, reason));
        } else if let Some(word) = ControlWord::named(key) {
            on_control.push(word);
        } else if matches!(key.as_str(), "id" | "backend") {
            *wrong = Err(refuse_misplaced(report, &path, key));
        } else {
            let mut known = WindowWord::names();
            known.extend(EventWord::names());
            known.extend(ControlWord::names());
            let reason = format!("is not an action{}", near(key, &known));
            *wrong = Err(report.unknown(&path, &reason));
        }
    }
    let mut written: Vec<&str> = on_window.iter().map(|word| word.name()).collect();
    written.extend(on_event.iter().map(|word| word.name()));
    let subject = match (
        on_window.as_slice(),
        on_event.as_slice(),
        on_control.as_slice(),
    ) {
        ([], [], []) => return Err(wrong.err().unwrap_or_else(|| empty(report))),
        ([WindowWord::ReadWith], [], []) => Subject::ReadWith,
        ([WindowWord::ReadClassAs], [], []) => Subject::ReadClassAs {
            is_fixed: table.get("read-class-as").is_some_and(Value::is_str),
        },
        ([], [word], []) => Subject::Event(*word),
        ([], [], [_, ..]) => Subject::Control,
        (_, [], []) | ([], _, []) => {
            let reason = format!("has {}; exactly one is allowed", written.join(" and "));
            return Err(report.refuse("action", reason));
        }
        _ => {
            written.extend(on_control.iter().map(|word| word.name()));
            let reason = format!(
                "mixes actions on a window, an event and a control: {}",
                written.join(", ")
            );
            return Err(report.refuse("action", reason));
        }
    };
    Ok(subject)
}

fn read_with(report: &mut Report, value: &Value) -> Parsed<Backend> {
    backend(value).ok_or_else(|| {
        let reason = format!("{} is not \"uia\" or \"msaa\"", shown(value));
        report.unknown("action.read-with", &reason)
    })
}

/// The backend a rule file names so.
pub(crate) fn backend(value: &Value) -> Option<Backend> {
    match value.as_str() {
        Some("uia") => Some(Backend::Uia),
        Some("msaa") => Some(Backend::Msaa),
        Some(_) | None => None,
    }
}

fn class(report: &mut Report, value: &Value) -> Parsed<Action> {
    let path = "action.read-class-as";
    let Some(table) = value.as_table() else {
        let name = value.as_str().map(str::to_owned);
        return name
            .and_then(NonEmptyString::new)
            .map(Action::Rename)
            .ok_or_else(|| {
                let reason =
                    "must be a class name, or a part of one: { after = ..., before = ... }";
                report.refuse(path, reason)
            });
    };
    let mut wrong = Ok(());
    for key in table.keys() {
        if !matches!(key.as_str(), "after" | "before") {
            let reason = "is not a part of a name; there are `after` and `before`";
            let path = format!("{path}.{key}");
            wrong = Err(report.unknown(&path, reason));
        }
    }
    let mut mark = |key: &str| {
        let value = table.get(key)?;
        let text = value.as_str().map(str::to_owned);
        Some(text.and_then(NonEmptyString::new).ok_or_else(|| {
            let reason = "must be a text that is not empty";
            report.refuse(&format!("{path}.{key}"), reason)
        }))
    };
    let (after, before) = (mark("after").transpose(), mark("before").transpose());
    let marks = (after?, before?);
    wrong?;
    Ok(Action::TakePart(match marks {
        (Some(after), Some(before)) => ClassPart::Between { after, before },
        (Some(after), None) => ClassPart::After(after),
        (None, Some(before)) => ClassPart::Before(before),
        (None, None) => {
            let reason = "needs `after`, `before` or both";
            return Err(report.refuse(path, reason));
        }
    }))
}

/// Reads the changes to a control.
struct Changing<'a> {
    report: &'a mut Report,
    backends: Parsed<Backends>,
    changes: Changes,
    /// Each property, state or behaviour with the action that changes it.
    changed: BTreeMap<String, String>,
    result: Parsed<()>,
}

impl<'a> Changing<'a> {
    fn new(report: &'a mut Report, backends: Parsed<Backends>) -> Self {
        Self {
            report,
            backends,
            changes: Changes::none(),
            changed: BTreeMap::new(),
            result: Ok(()),
        }
    }

    fn parse(mut self, table: &Table) -> Parsed<Changes> {
        // In the order in which they work, so that a refusal names the
        // later of two.
        for word in ControlWord::ALL {
            let Some(value) = table.get(word.name()) else {
                continue;
            };
            let path = format!("action.{}", word.name());
            match word {
                ControlWord::Set => self.each_property(value, "set", Self::set),
                ControlWord::Transform => {
                    self.each_property(value, "transform", Self::transform);
                }
                ControlWord::Clear => {
                    for cleared in self.listed::<Cleared>(value, &path) {
                        self.clear(cleared);
                    }
                }
                ControlWord::AddStates => self.states(value, &path, Change::Add),
                ControlWord::RemoveStates => self.states(value, &path, Change::Remove),
                ControlWord::AddBehaviours => self.behaviours(value, &path, Change::Add),
                ControlWord::RemoveBehaviours => self.behaviours(value, &path, Change::Remove),
                ControlWord::RedirectFocus => self.redirect(value, &path),
            }
        }
        self.result.map(|()| self.changes)
    }

    fn refuse(&mut self, path: &str, reason: impl Into<String>) -> Refused {
        let refused = self.report.refuse(path, reason);
        self.result = Err(refused);
        refused
    }

    fn unknown(&mut self, path: &str, reason: &str) -> Refused {
        let refused = self.report.unknown(path, reason);
        self.result = Err(refused);
        refused
    }

    /// Notes that `by` changes `what`, refusing a second change to it.
    fn change(&mut self, what: String, by: &str) -> bool {
        if let Some(first) = self.changed.get(&what) {
            let reason = format!("changes {what}, which `{first}` already changes");
            self.refuse(&format!("action.{by}"), reason);
            return false;
        }
        self.changed.insert(what, by.to_owned());
        true
    }

    fn each_property(
        &mut self,
        value: &Value,
        word: &str,
        read: fn(&mut Self, &str, &Value, &str),
    ) {
        let Some(table) = value.as_table().filter(|table| !table.is_empty()) else {
            let reason = format!("names what it changes, as in `{word}.name = ...`");
            self.refuse(&format!("action.{word}"), reason);
            return;
        };
        for (what, value) in table {
            read(self, what, value, &format!("action.{word}.{what}"));
        }
    }

    fn unknown_property(&mut self, path: &str, known: &[String]) {
        let reason = format!("cannot be changed; there are {}", known.join(", "));
        self.unknown(path, &reason);
    }

    fn set(&mut self, what: &str, value: &Value, path: &str) {
        let Some(settable) = Settable::named(what) else {
            self.unknown_property(path, &Settable::names());
            return;
        };
        self.change(format!("`{what}`"), &format!("set.{what}"));
        match settable {
            Settable::Role => {
                self.changes.role = self.name::<RoleName>(value, path, "a role");
            }
            Settable::Presentation => {
                self.changes.presentation =
                    self.name::<Presentation>(value, path, "a presentation");
            }
            Settable::AnnouncedAsContainer => {
                self.changes.announced_as_container = value.as_bool();
                if value.as_bool().is_none() {
                    self.refuse(path, "must be true or false");
                }
            }
            Settable::Level => self.changes.level = self.level(value, path).ok(),
            Settable::Name => self.text(SpokenText::Name, value, path),
            Settable::Value => self.text(SpokenText::Value, value, path),
            Settable::Description => self.text(SpokenText::Description, value, path),
        }
    }

    fn text(&mut self, text: SpokenText, value: &Value, path: &str) {
        let source = match value.as_table() {
            Some(table) => self.copy(text, table, path),
            None => value
                .as_str()
                .map(str::to_owned)
                .and_then(NonEmptyString::new)
                .map(TextSource::Written)
                .ok_or_else(|| {
                    let reason = "must be a text or { from = \"a fact\" }; `clear` empties it";
                    self.refuse(path, reason)
                }),
        };
        if let Ok(source) = source {
            self.changes
                .texts
                .insert(text, TextChange::Set(source, None));
        }
    }

    fn copy(&mut self, text: SpokenText, table: &Table, path: &str) -> Parsed<TextSource> {
        if table.len() == 1 && table.contains_key("message") {
            let reason = format!("a text of the module's own, {{ message = ... }}, {NOT_YET}");
            return Err(self.refuse(path, reason));
        }
        let from = table.get("from");
        let is_known = table.keys().all(|key| key == "from" || key == "of");
        let (Some(from), true) = (from, is_known) else {
            let reason = "must be a value, { from = ... } or { from = ..., of = ... }";
            return Err(self.refuse(path, reason));
        };
        let from = self.source::<Text>(from, path)?;
        let of = match table.get("of") {
            None => None,
            Some(of) => Some(of.as_str().and_then(OneStep::named).ok_or_else(|| {
                let reason = format!(
                    "{} is not a control one step away; there are {}",
                    shown(of),
                    OneStep::names().join(", ")
                );
                self.unknown(path, &reason)
            })?),
        };
        if of.is_none() && from == Text::from(text) {
            let reason = "copies itself; it needs another fact, or `of`";
            return Err(self.refuse(path, reason));
        }
        if from.is_uia_only() && self.backends? != Backends::Only(Backend::Uia) {
            let reason = format!("\"{}\" is known only with `backend = \"uia\"`", from.name());
            return Err(self.refuse(path, reason));
        }
        Ok(match of {
            Some(step) => TextSource::Near(step, from),
            None => TextSource::Own(from),
        })
    }

    /// The text a copy takes.
    fn source<T: Vocabulary>(&mut self, from: &Value, path: &str) -> Parsed<T> {
        let word = from.as_str().unwrap_or_default();
        T::named(word).ok_or_else(|| {
            let reason = format!(
                "{} is not a text it can take{}",
                shown(from),
                near(word, &T::names())
            );
            self.unknown(path, &reason)
        })
    }

    fn level(&mut self, value: &Value, path: &str) -> Parsed<LevelChange> {
        names! {
            /// What a level can be copied from.
            LevelSource {
                Name = "name",
                Value = "value",
            }
        }
        let from = value.as_table().filter(|table| table.len() == 1);
        if let Some(from) = from.and_then(|table| table.get("from")) {
            return Ok(match self.source::<LevelSource>(from, path)? {
                LevelSource::Name => LevelChange::FromName,
                LevelSource::Value => LevelChange::FromValue,
            });
        }
        let level = value
            .as_integer()
            .and_then(|level| u64::try_from(level).ok());
        level
            .and_then(NonZeroU64::new)
            .map(LevelChange::To)
            .ok_or_else(|| {
                let reason = "must be a whole number from 1, or { from = \"value\" } or \
                              { from = \"name\" }";
                self.refuse(path, reason)
            })
    }

    fn transform(&mut self, what: &str, value: &Value, path: &str) {
        let Some(text) = SpokenText::named(what) else {
            self.unknown_property(path, &SpokenText::names());
            return;
        };
        let transform = self.name::<Transform>(value, path, "a transform");
        // On what `set` gave, which is read first.
        if let Some(TextChange::Set(_, then)) = self.changes.texts.get_mut(&text) {
            *then = transform;
            return;
        }
        let property = format!("`{what}`");
        let is_set = self.changed.contains_key(&property);
        if !is_set && self.change(property, &format!("transform.{what}")) {
            let change = transform.map(TextChange::Transform);
            self.changes
                .texts
                .extend(change.map(|change| (text, change)));
        }
    }

    fn clear(&mut self, cleared: Cleared) {
        if !self.change(format!("`{}`", cleared.name()), "clear") {
            return;
        }
        let text = match cleared {
            Cleared::Name => SpokenText::Name,
            Cleared::Value => SpokenText::Value,
            Cleared::Description => SpokenText::Description,
            Cleared::Position => {
                self.changes.clears_position = true;
                return;
            }
        };
        self.changes.texts.insert(text, TextChange::Clear);
    }

    fn states(&mut self, value: &Value, path: &str, change: Change) {
        for state in self.listed::<StateName>(value, path) {
            if self.change(format!("the state `{}`", state.name()), by(path)) {
                self.changes.states.insert(state, change);
            }
        }
    }

    fn behaviours(&mut self, value: &Value, path: &str, change: Change) {
        let behaviours = self.listed::<Behaviour>(value, path);
        let is_edit = |each: &&Behaviour| {
            matches!(
                each,
                Behaviour::EditableText | Behaviour::EditableTextWithoutSelectionEvents
            )
        };
        if change == Change::Add && behaviours.iter().filter(is_edit).count() > 1 {
            let reason = "adds both kinds of `editable-text`; a control has at most one";
            self.refuse(path, reason);
        }
        for behaviour in behaviours {
            let name = format!("`{}`", behaviour.name());
            if !self.report.supported.behaviours.contains(&behaviour) {
                self.refuse(path, format!("{name} {NOT_YET}"));
            }
            if self.change(format!("the behaviour {name}"), by(path)) {
                self.changes.behaviours.insert(behaviour, change);
            }
        }
    }

    fn redirect(&mut self, value: &Value, path: &str) {
        let Some(table) = value.as_table() else {
            let word = value.as_str().unwrap_or_default();
            match word {
                "active-child" => self.changes.redirect_focus = Some(Redirect::ActiveChild),
                "parent" => {
                    let reason = "\"parent\" is not a target; write { ancestor = { ... } } with \
                                  facts of the control meant, such as its role, and the nearest \
                                  ancestor that matches takes the focus";
                    self.refuse(path, reason);
                }
                _ => {
                    let reason = format!(
                        "{} is not \"active-child\" or {{ ancestor = {{ ... }} }}{}",
                        shown(value),
                        near(word, &["active-child".to_owned()])
                    );
                    self.unknown(path, &reason);
                }
            }
            return;
        };
        if table.is_empty() {
            self.refuse(path, "must be \"active-child\" or { ancestor = { ... } }");
        }
        for (key, value) in table {
            let path = format!("{path}.{key}");
            if key != "ancestor" {
                self.unknown(&path, "is not a target; there is `ancestor`");
                continue;
            }
            match redirect_target(self.report, self.backends, value, &path) {
                Ok(target) => {
                    self.changes.redirect_focus = Some(Redirect::Ancestor(Box::new(target)));
                }
                Err(refused) => self.result = Err(refused),
            }
        }
    }

    /// One name of a list, or `None` once it is refused.
    fn name<T: Vocabulary>(&mut self, value: &Value, path: &str, what: &str) -> Option<T> {
        let word = value.as_str().unwrap_or_default();
        let named = T::named(word);
        if named.is_none() {
            let reason = format!("{} is not {what}{}", shown(value), near(word, &T::names()));
            self.unknown(path, &reason);
        }
        named
    }

    /// One name or a list of them, each once.
    fn listed<T: Vocabulary>(&mut self, value: &Value, path: &str) -> Vec<T> {
        let values: Vec<&Value> = match value.as_array() {
            Some(list) => list.iter().collect(),
            None => vec![value],
        };
        if values.is_empty() {
            self.refuse(path, "is an empty list");
        }
        let mut found = Vec::new();
        for value in values {
            let Some(name) = self.name::<T>(value, path, "a name it takes") else {
                continue;
            };
            if found.contains(&name) {
                let reason = format!("names {} twice", shown(value));
                self.refuse(path, reason);
            } else {
                found.push(name);
            }
        }
        found
    }
}

/// The action's key of its path.
fn by(path: &str) -> &str {
    path.strip_prefix("action.").unwrap_or(path)
}

/// Refuses a table with none of the actions, whose keys are refused by name.
fn empty(report: &mut Report) -> Refused {
    report.refuse("action", "has no action")
}
