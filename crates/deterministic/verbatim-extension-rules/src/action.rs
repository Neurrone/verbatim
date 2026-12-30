//! Reads the action of each kind of rule.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use toml::{Table, Value};
use verbatim_model::Backend;
use verbatim_model::class::NonEmptyString;
use verbatim_rule_types::{
    Backends, Behaviour, Change, Changed, Changes, ClassPart, ControlPath, EventAction,
    FocusAction, LevelChange, NoSuchChange, Presentation, Relative, RoleName, SpokenText,
    StateName, Text, TextChange, TextSource, Transform, Vocabulary, names,
};

use crate::names::{Fact, FactOf, RuleKind, near};
use crate::path::{is_found, is_of_text, steps};
use crate::raw::{key_path, refuse_misplaced, shown};
use crate::refusal::{NOT_YET, Parsed, Refused, Report};
use crate::uses::Used;

names! {
    /// What an event rule's `event` says.
    EventWord {
        Refuse = "refuse",
        Silent = "silent",
        SilentInSpeech = "silent-in-speech",
        AllowAnySource = "allow-any-source",
        TrustFocus = "trust-focus",
        AllowRepeat = "allow-repeat",
        UseInnerWindow = "use-inner-window",
    }

    /// The key of a window rule's action.
    WindowKey {
        ReadWith = "read-with",
        ReadClassAs = "read-class-as",
    }

    /// The key of an event rule's action.
    EventKey {
        Event = "event",
        RedirectFocus = "redirect-focus",
    }

    /// The key of a control rule's action.
    ControlKey {
        Set = "set",
        Transform = "transform",
        Clear = "clear",
        AddStates = "add-states",
        RemoveStates = "remove-states",
        AddBehaviours = "add-behaviours",
        RemoveBehaviours = "remove-behaviours",
    }

    /// What `set` can change beside the spoken texts.
    Settable {
        Role = "role",
        Presentation = "presentation",
        Level = "level",
        AnnouncedAsContainer = "announced-as-container",
    }

    /// What `clear` can empty beside the spoken texts.
    Cleared {
        Position = "position",
    }
}

/// A spoken text or one of `T`'s: what `set` and `clear` take, so that every
/// spoken text can be set and cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextOr<T> {
    Text(SpokenText),
    Other(T),
}

impl<T: Vocabulary> Vocabulary for TextOr<T> {
    fn named(name: &str) -> Option<Self> {
        SpokenText::named(name)
            .map(Self::Text)
            .or_else(|| T::named(name).map(Self::Other))
    }

    fn names() -> Vec<String> {
        [SpokenText::names(), T::names()].concat()
    }

    fn is_planned(self) -> bool {
        match self {
            Self::Text(text) => text.is_planned(),
            Self::Other(other) => other.is_planned(),
        }
    }
}

/// What a rule is about, with what it does there, known even when its
/// action's values are wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Subject {
    Window(Parsed<OnWindow>),
    Event(Parsed<OnEvent>),
    Control,
}

impl Subject {
    /// The kind of its rule.
    pub(crate) const fn kind(self) -> RuleKind {
        match self {
            Self::Window(_) => RuleKind::Window,
            Self::Event(_) => RuleKind::Event,
            Self::Control => RuleKind::Control,
        }
    }

    /// Whether it is known what the rule does there.
    pub(crate) fn is_known(self) -> Parsed<()> {
        match self {
            Self::Window(does) => does.map(|_| ()),
            Self::Event(does) => does.map(|_| ()),
            Self::Control => Ok(()),
        }
    }
}

/// What an action does to a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OnWindow {
    /// It says which interface reads a window.
    ReadWith,
    /// It gives a window another class.
    ReadClassAs {
        /// Whether it gives a fixed name, not a part of the real one.
        is_fixed: bool,
    },
}

/// What an action does to an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OnEvent {
    /// What this word of `event` says.
    Word(EventWord),
    /// The focus goes to another control.
    RedirectFocus,
}

impl OnEvent {
    /// What `action` does, as a rule file writes it.
    #[must_use]
    pub const fn of(action: &EventAction) -> Self {
        Self::Word(match action {
            EventAction::Refuse(_) => EventWord::Refuse,
            EventAction::AllowAnySource(_) => EventWord::AllowAnySource,
            EventAction::Focus(FocusAction::Silent, _) => EventWord::Silent,
            EventAction::Focus(FocusAction::SilentInSpeech, _) => EventWord::SilentInSpeech,
            EventAction::Focus(FocusAction::TrustFocus, _) => EventWord::TrustFocus,
            EventAction::Focus(FocusAction::AllowRepeat, _) => EventWord::AllowRepeat,
            EventAction::UseInnerWindow => EventWord::UseInnerWindow,
            EventAction::RedirectFocus(..) => return Self::RedirectFocus,
        })
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Word(word) => word.name(),
            Self::RedirectFocus => EventKey::RedirectFocus.name(),
        }
    }
}

/// One thing a rule can do, by the word that says it in its action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action {
    /// To a window.
    Window(WindowKey),
    /// To an event.
    Event(OnEvent),
    /// To a control.
    Control(ControlKey),
}

impl Action {
    /// Everything the format has.
    pub fn all() -> impl Iterator<Item = Self> {
        let words = EventWord::ALL.iter().copied().map(OnEvent::Word);
        let window = WindowKey::ALL.iter().copied().map(Self::Window);
        let event = words.chain([OnEvent::RedirectFocus]).map(Self::Event);
        window
            .chain(event)
            .chain(ControlKey::ALL.iter().copied().map(Self::Control))
    }
}

/// A key of an action, as [`Keys`] reads it.
trait ActionKey: Vocabulary {
    /// What it does, or `None` where only its value says so.
    fn does(self) -> Option<Action>;
}

impl ActionKey for WindowKey {
    fn does(self) -> Option<Action> {
        Some(Action::Window(self))
    }
}

impl ActionKey for EventKey {
    fn does(self) -> Option<Action> {
        match self {
            Self::Event => None,
            Self::RedirectFocus => Some(Action::Event(OnEvent::RedirectFocus)),
        }
    }
}

impl ActionKey for ControlKey {
    fn does(self) -> Option<Action> {
        Some(Action::Control(self))
    }
}

/// A good action of a window rule.
pub(crate) enum WindowAction {
    ReadWith(Backend),
    Rename(NonEmptyString),
    TakePart(ClassPart),
}

/// A good action of an event rule.
pub(crate) enum EventAct {
    Word(EventWord),
    RedirectFocus(ControlPath),
}

/// The kind of rule whose action has this key.
pub(crate) fn kind_with(key: &str) -> Option<RuleKind> {
    if WindowKey::named(key).is_some() {
        Some(RuleKind::Window)
    } else if EventKey::named(key).is_some() {
        Some(RuleKind::Event)
    } else {
        ControlKey::named(key).map(|_| RuleKind::Control)
    }
}

/// Every word that only an action has: its keys, and what `event` says.
pub(crate) fn words() -> Vec<String> {
    let mut words = WindowKey::names();
    words.extend(EventKey::names());
    words.extend(ControlKey::names());
    words.extend(EventWord::names());
    words
}

/// Whether this is something `event` says.
pub(crate) fn is_event_word(word: &str) -> bool {
    EventWord::named(word).is_some()
}

/// A list this short is shown whole when no name of it is near.
const FEW_NAMES: usize = 5;

/// An action's table and its good keys.
struct Keys<'a, K> {
    table: &'a Table,
    good: Vec<K>,
    /// Whether every key was good.
    all: Parsed<()>,
}

/// Reads the keys of the action of a rule of this kind.
fn keys<'a, K: ActionKey>(
    report: &mut Report,
    kind: RuleKind,
    value: &'a Value,
) -> Parsed<Keys<'a, K>> {
    let Some(table) = value.as_table() else {
        let reason = format!(
            "must be a table: write `[{}.action]`, in single brackets, below the match, and what \
             the rule does below it",
            kind.name()
        );
        return Err(report.refuse("action", reason));
    };
    if table.is_empty() {
        return Err(report.refuse("action", "says nothing to do"));
    }
    let mut good = Vec::new();
    let mut all = Ok(());
    for key in table.keys() {
        let path = key_path("action", key);
        if let Some(word) = K::named(key) {
            good.push(word);
            if let Some(does) = word.does() {
                report.needs(&path, does);
            }
            continue;
        }
        all = Err(if let Some(other) = kind_with(key) {
            let reason = format!(
                "{} cannot use `{key}`, which is for {}, below `[[{}]]`",
                kind.a_rule(),
                other.a_rule(),
                other.name()
            );
            report.refuse(&path, reason)
        } else if matches!(key.as_str(), "id" | "backend") {
            refuse_misplaced(report, kind, &path, key)
        } else if EventWord::named(key).is_some() {
            report.refuse(&path, is_a_word(key))
        } else {
            let reason = format!("is not an action{}", near_or_all(key, &K::names()));
            report.unknown(&path, &reason)
        });
    }
    Ok(Keys { table, good, all })
}

/// What to write for an event's word that stands as a key.
pub(crate) fn is_a_word(word: &str) -> String {
    format!("is a word of `event`; write `event = \"{word}\"` below `[event-rules.action]`")
}

/// The suggestion for a name, or every name of a short list.
fn near_or_all(word: &str, known: &[String]) -> String {
    let hint = near(word, known);
    if hint.is_empty() && known.len() <= FEW_NAMES {
        format!("; there are {}", known.join(", "))
    } else {
        hint
    }
}

impl<K: ActionKey> Keys<'_, K> {
    /// The one key of an action that has only one.
    fn only(&self, report: &mut Report) -> Parsed<K> {
        match self.good.as_slice() {
            [key] => Ok(*key),
            [] => Err(self
                .all
                .err()
                .unwrap_or_else(|| report.refuse("action", "says nothing to do"))),
            [..] => {
                let written: Vec<&str> = self.table.keys().map(String::as_str).collect();
                let reason = format!("has {}; exactly one is allowed", written.join(" and "));
                Err(report.refuse("action", reason))
            }
        }
    }
}

/// Reads the action of a window rule.
pub(crate) fn window(
    report: &mut Report,
    value: &Value,
) -> (Parsed<OnWindow>, Parsed<WindowAction>) {
    let keys = match keys::<WindowKey>(report, RuleKind::Window, value) {
        Ok(keys) => keys,
        Err(refused) => return (Err(refused), Err(refused)),
    };
    let key = keys.only(report);
    let read_with = keys.table.get(WindowKey::ReadWith.name());
    let read_with = read_with.map(|value| read_with_backend(report, value));
    let class = keys.table.get(WindowKey::ReadClassAs.name());
    let is_fixed = class.is_some_and(Value::is_str);
    let class = class.map(|value| read_class(report, value));
    let subject = key.map(|key| match key {
        WindowKey::ReadWith => OnWindow::ReadWith,
        WindowKey::ReadClassAs => OnWindow::ReadClassAs { is_fixed },
    });
    let action = match (key, read_with, class) {
        (Err(refused), ..) => Err(refused),
        // An action has one of the two, since it has only one key.
        (Ok(_), Some(action), _) | (Ok(_), None, Some(action)) => action,
        (Ok(_), None, None) => Err(report.refuse("action", "says nothing to do")),
    };
    (subject, keys.all.and(action))
}

/// Reads the action of an event rule.
pub(crate) fn event(
    report: &mut Report,
    value: &Value,
    matched: Option<&Value>,
) -> (Parsed<OnEvent>, Parsed<EventAct>) {
    let keys = match keys::<EventKey>(report, RuleKind::Event, value) {
        Ok(keys) => keys,
        Err(refused) => return (Err(refused), Err(refused)),
    };
    let key = keys.only(report);
    let word = keys.table.get(EventKey::Event.name());
    let word = word.map(|value| event_word(report, value));
    let to = keys.table.get(EventKey::RedirectFocus.name());
    let to = to.map(|value| redirect(report, value, matched));
    let (subject, action) = match (key, word, to) {
        (Err(refused), ..) => (Err(refused), Err(refused)),
        (Ok(_), Some(word), _) => {
            if let Ok(word) = word {
                report.needs("action.event", OnEvent::Word(word));
            }
            (word.map(OnEvent::Word), word.map(EventAct::Word))
        }
        (Ok(_), None, Some(to)) => (Ok(OnEvent::RedirectFocus), to.map(EventAct::RedirectFocus)),
        (Ok(_), None, None) => {
            let refused = report.refuse("action", "says nothing to do");
            (Err(refused), Err(refused))
        }
    };
    (subject, keys.all.and(action))
}

/// Reads the action of a control rule.
pub(crate) fn control(
    report: &mut Report,
    value: &Value,
    backends: Parsed<Backends>,
    matched: Option<&Value>,
) -> Parsed<Changes> {
    let keys = keys::<ControlKey>(report, RuleKind::Control, value)?;
    let changed = Changing::new(report, backends, matched).parse(keys.table);
    let changed = keys.all.and(changed)?;
    Changes::new(changed).map_err(|why| {
        let path = match why {
            NoSuchChange::BothEditableTexts => "action.add-behaviours",
            NoSuchChange::Nothing | NoSuchChange::TextFromItself => "action",
        };
        report.refuse(path, why.to_string())
    })
}

fn event_word(report: &mut Report, value: &Value) -> Parsed<EventWord> {
    let path = "action.event";
    if value.is_array() {
        return Err(report.refuse(path, "is a list; an event rule does exactly one thing"));
    }
    let word = value.as_str().unwrap_or_default();
    if let Some(event) = EventWord::named(word) {
        return Ok(event);
    }
    if EventKey::named(word) == Some(EventKey::RedirectFocus) {
        let reason = "needs a control; write `redirect-focus = \"parent\"` or another path in \
                      place of `event`";
        return Err(report.refuse(path, reason));
    }
    let names = EventWord::names();
    let mut hint = near(word, &names);
    if hint.is_empty() {
        hint = format!("; there are {}", names.join(", "));
    }
    let reason = format!(
        "{} is not what a rule can do to an event{hint}",
        shown(value)
    );
    Err(report.unknown(path, &reason))
}

/// The path of the control a focus goes to.
fn redirect(report: &mut Report, value: &Value, matched: Option<&Value>) -> Parsed<ControlPath> {
    let path = "action.redirect-focus";
    let Some(written) = value.as_str() else {
        let named = value.as_table().and_then(|table| table.keys().next());
        let named = named.filter(|word| Relative::named(word).is_some());
        let named = named.map_or("ancestor", String::as_str);
        let reason = format!(
            "names one control in quotes, as in `redirect-focus = \"{named}\"`; its conditions \
             stand in the match, as in `{named}.role = \"menu\"`"
        );
        return Err(report.refuse(path, reason));
    };
    let words: Vec<&str> = written.split('.').collect();
    let control = control_at(report, &words, written, path, matched)?;
    control.ok_or_else(|| report.refuse(path, "names no control"))
}

/// The control these words name, `None` for the rule's own.
fn control_at(
    report: &mut Report,
    words: &[&str],
    written: &str,
    path: &str,
    matched: Option<&Value>,
) -> Parsed<Option<ControlPath>> {
    let control = steps(report, words, written, path)?;
    if let (Some(control), Some(matched)) = (&control, matched) {
        is_found(report, control, matched, path)?;
    }
    Ok(control)
}

fn read_with_backend(report: &mut Report, value: &Value) -> Parsed<WindowAction> {
    backend(value).map(WindowAction::ReadWith).ok_or_else(|| {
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

fn read_class(report: &mut Report, value: &Value) -> Parsed<WindowAction> {
    let path = "action.read-class-as";
    let Some(table) = value.as_table() else {
        let name = value.as_str().map(str::to_owned);
        return name
            .and_then(NonEmptyString::new)
            .map(WindowAction::Rename)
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
            let path = key_path(path, key);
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
    Ok(WindowAction::TakePart(match marks {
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
struct Changing<'a, 's> {
    report: &'a mut Report<'s>,
    backends: Parsed<Backends>,
    /// The rule's match, which finds the controls an action names.
    matched: Option<&'a Value>,
    changes: Changed,
    /// Each property, state or behaviour with the action that changes it.
    changed: BTreeMap<String, String>,
    result: Parsed<()>,
}

impl<'a, 's> Changing<'a, 's> {
    fn new(
        report: &'a mut Report<'s>,
        backends: Parsed<Backends>,
        matched: Option<&'a Value>,
    ) -> Self {
        Self {
            report,
            backends,
            matched,
            changes: Changed::default(),
            changed: BTreeMap::new(),
            result: Ok(()),
        }
    }

    fn parse(mut self, table: &Table) -> Parsed<Changed> {
        // In the order in which they work, so that a refusal names the
        // later of two.
        for word in ControlKey::ALL {
            let Some(value) = table.get(word.name()) else {
                continue;
            };
            let path = format!("action.{}", word.name());
            match word {
                ControlKey::Set => self.each_property(value, "set", Self::set),
                ControlKey::Transform => {
                    self.each_property(value, "transform", Self::transform);
                }
                ControlKey::Clear => {
                    for cleared in self.listed::<TextOr<Cleared>>(value, &path) {
                        self.clear(cleared);
                    }
                }
                ControlKey::AddStates => self.states(value, &path, Change::Add),
                ControlKey::RemoveStates => self.states(value, &path, Change::Remove),
                ControlKey::AddBehaviours => self.behaviours(value, &path, Change::Add),
                ControlKey::RemoveBehaviours => self.behaviours(value, &path, Change::Remove),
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
        let Some(settable) = TextOr::<Settable>::named(what) else {
            self.unknown_property(path, &TextOr::<Settable>::names());
            return;
        };
        self.change(format!("`{what}`"), &format!("set.{what}"));
        let settable = match settable {
            TextOr::Text(text) => return self.text(text, value, path),
            TextOr::Other(settable) => settable,
        };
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
        }
    }

    fn text(&mut self, text: SpokenText, value: &Value, path: &str) {
        let own = Text::from(text);
        let source = match (value.as_table(), value.as_str()) {
            (Some(table), _) if table.len() == 1 && table.contains_key("message") => {
                let reason = format!("a text of the module's own, {{ message = ... }}, {NOT_YET}");
                Err(self.refuse(path, reason))
            }
            (Some(table), _) => self.copy(table, Text::ALL, path).and_then(|source| {
                if source == TextSource::Own(own) {
                    let reason = "copies itself; it needs another text, or another control's, as \
                                  in { from = \"previous.name\" }";
                    return Err(self.refuse(path, reason));
                }
                Ok(source)
            }),
            (None, Some(written)) if is_of_text(written) && written.contains("current-focus") => {
                let reason = format!(
                    "would be spoken as \"{written}\", and no text can be copied from \
                     `current-focus`, which belongs to the event"
                );
                Err(self.refuse(path, reason))
            }
            (None, Some(written)) if is_of_text(written) => {
                let reason = format!(
                    "would be spoken as \"{written}\"; to copy that text, write \
                     {{ from = \"{written}\" }}"
                );
                Err(self.refuse(path, reason))
            }
            (None, written) => written
                .and_then(|written| NonEmptyString::new(written.to_owned()))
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

    /// A copy, `{ from = "previous.name" }`, whose path ends in one of
    /// `sources`.
    fn copy(&mut self, table: &Table, sources: &[Text], path: &str) -> Parsed<TextSource> {
        let from = table.get("from").and_then(Value::as_str);
        if let (Some(from), Some(of)) = (from, table.get("of").and_then(Value::as_str)) {
            let reason =
                format!("names the control and its text in one path: {{ from = \"{of}.{from}\" }}");
            return Err(self.refuse(path, reason));
        }
        let (Some(written), 1) = (from, table.len()) else {
            let reason = "must be a value or { from = ... }, a text or the path to one, as in \
                          { from = \"previous.name\" }";
            return Err(self.refuse(path, reason));
        };
        let mut words: Vec<&str> = written.split('.').collect();
        let last = words.pop().unwrap_or_default();
        let of = self.control(&words, written, path)?;
        let text = Text::named(last).filter(|text| sources.contains(text));
        let Some(text) = text else {
            let names: Vec<String> = sources.iter().map(|text| text.name().to_owned()).collect();
            let reason = if Relative::named(last).is_some() {
                format!(
                    "\"{written}\" ends in a control; add which text it takes, as in \"{written}.name\""
                )
            } else {
                format!(
                    "\"{written}\" is not a text it can take{}",
                    near(last, &names)
                )
            };
            return Err(self.unknown(path, &reason));
        };
        if Fact::Text(text).of() == FactOf::UiaControl
            && self.backends? != Backends::Only(Backend::Uia)
        {
            let reason = format!("\"{}\" is known only with `backend = \"uia\"`", text.name());
            return Err(self.refuse(path, reason));
        }
        self.report.needs(path, Used::Fact(Fact::Text(text)));
        Ok(match of {
            Some(of) => TextSource::Of(of, text),
            None => TextSource::Own(text),
        })
    }

    /// See [`control_at`].
    fn control(
        &mut self,
        words: &[&str],
        written: &str,
        path: &str,
    ) -> Parsed<Option<ControlPath>> {
        let found = control_at(self.report, words, written, path, self.matched);
        if let Err(refused) = found {
            self.result = Err(refused);
        }
        found
    }

    fn level(&mut self, value: &Value, path: &str) -> Parsed<LevelChange> {
        if let Some(table) = value.as_table() {
            let copied = self.copy(table, &[Text::Name, Text::Value], path);
            return copied.map(LevelChange::From);
        }
        let level = value
            .as_integer()
            .and_then(|level| u32::try_from(level).ok());
        level
            .and_then(NonZeroU32::new)
            .map(LevelChange::To)
            .ok_or_else(|| {
                let reason = "must be a whole number from 1 to 4294967295, or \
                              { from = \"value\" } or { from = \"name\" }";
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

    fn clear(&mut self, cleared: TextOr<Cleared>) {
        let name = match cleared {
            TextOr::Text(text) => text.name(),
            TextOr::Other(other) => other.name(),
        };
        if !self.change(format!("`{name}`"), "clear") {
            return;
        }
        match cleared {
            TextOr::Text(text) => {
                self.changes.texts.insert(text, TextChange::Clear);
            }
            TextOr::Other(Cleared::Position) => self.changes.clears_position = true,
        }
    }

    fn states(&mut self, value: &Value, path: &str, change: Change) {
        for state in self.listed::<StateName>(value, path) {
            if self.change(format!("the state `{}`", state.name()), by(path)) {
                self.changes.states.insert(state, change);
            }
        }
    }

    fn behaviours(&mut self, value: &Value, path: &str, change: Change) {
        for behaviour in self.listed::<Behaviour>(value, path) {
            let name = format!("`{}`", behaviour.name());
            if !self.report.supported.behaviours.contains(&behaviour) {
                self.refuse(path, format!("{name} {NOT_YET}"));
            }
            if self.change(format!("the behaviour {name}"), by(path)) {
                self.changes.behaviours.insert(behaviour, change);
            }
        }
    }

    /// One name of a list, or `None` once it is refused.
    fn name<T: Vocabulary>(&mut self, value: &Value, path: &str, what: &str) -> Option<T> {
        let word = value.as_str().unwrap_or_default();
        let named = T::named(word);
        if named.is_some_and(T::is_planned) && !self.report.supported.planned_names {
            self.refuse(path, format!("`{word}` {NOT_YET}"));
        }
        if named.is_none() {
            let hint = near_or_all(word, &T::names());
            let reason = format!("{} is not {what}{hint}", shown(value));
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
