//! What a recording must not hold when it joins the corpus: a path into
//! somebody's profile folder, somebody's name, a password field's text,
//! clipboard text that the scenario neither typed nor shows, and text of the
//! desktop or the taskbar that it did not put there. It is refused,
//! never taken out, since the readers' speech over the world would no longer
//! be what was recorded.

use std::collections::BTreeSet;

use serde_json::Value as Json;

use crate::format::{
    ElementId, Event, EventKind, Hwnd, Line, Link, MessageLine, Property, Signal, Value, WorldTime,
};
use crate::shell::texts;
use crate::world::{LoadError, World, parse};

/// Accounts whose profile folder names nobody: Windows' own, the one that
/// worlds written by hand have, and the one on GitHub's runners.
const NOBODY: [&str; 5] = ["user", "public", "default", "all users", "runneradmin"];

/// A window style bit of an edit control that shows a password.
const ES_PASSWORD: u32 = 0x20;

/// The MSAA state of an object that shows a password.
const STATE_PROTECTED: i32 = 0x2000_0000;

/// Why a recording may not join the corpus: each finding with its line,
/// counted from 1. A finding never repeats the text it refuses. `people` are
/// the names that may stand nowhere in it.
///
/// # Errors
///
/// When it is not a recording in the current format.
pub fn private(world: &str, people: &[String]) -> Result<Vec<(usize, String)>, LoadError> {
    World::load(world)?;
    let lines = world.lines().enumerate();
    let lines: Vec<(usize, Line)> = lines
        .map(|(i, line)| Ok((i + 1, parse(i, line)?)))
        .collect::<Result<_, LoadError>>()?;
    let known = Known::of(&lines);
    let shell = texts(&lines);
    let mut persons: BTreeSet<usize> = BTreeSet::new();
    persons.extend(
        shell
            .iter()
            .filter(|text| !text.fixture)
            .map(|text| text.line),
    );
    let mut found = Vec::new();
    for (number, line) in &lines {
        let mut say = |what: &str| found.push((*number, what.to_owned()));
        let json = serde_json::to_value(line).unwrap_or(Json::Null);
        let account = |text: &str| profile_owner(text).is_some();
        if any_text(&json, &account) || bytes_of(line).any(|text| account(&text)) {
            say("a path into a profile folder");
        }
        let person = |text: &str| people.iter().any(|name| names(text, name));
        if any_text(&json, &person) || bytes_of(line).any(|text| person(&text)) {
            say("somebody's name");
        }
        if persons.contains(number) {
            say("text of the desktop or the taskbar that the scenario did not put there");
        }
        if known.shows_password(line) {
            say("a password field's text");
        }
        if let Line::Clipboard(clipboard) = line
            && let Link::Is(text) = &clipboard.text
            && !known.typed_by(clipboard.t, text)
        {
            say("clipboard text the scenario neither typed nor shows");
        }
    }
    Ok(found)
}

/// What the whole recording says of its password fields and its typing.
struct Known {
    elements: BTreeSet<ElementId>,
    windows: BTreeSet<Hwnd>,
    typed: Vec<(WorldTime, String)>,
}

impl Known {
    fn of(lines: &[(usize, Line)]) -> Self {
        let mut known = Self {
            elements: BTreeSet::new(),
            windows: BTreeSet::new(),
            typed: Vec::new(),
        };
        for (_, line) in lines {
            match line {
                Line::Element(element) if is_password(element.props.get("IsPassword")) => {
                    known.elements.insert(element.id.clone());
                }
                Line::Event(Event {
                    kind: EventKind::Uia { sender, cached, .. },
                    ..
                }) if is_password(cached.get("IsPassword")) => {
                    known.elements.insert(sender.clone());
                }
                Line::Window(window)
                    if window.style & ES_PASSWORD != 0
                        && window.class.to_lowercase().contains("edit") =>
                {
                    known.windows.insert(window.hwnd);
                }
                Line::Step(step) => known.typed.push((step.t, step.target.clone())),
                // A copy of what a document shows says nothing more.
                Line::Text(text) => known.typed.push((text.t0, text.content.clone())),
                _ => {}
            }
        }
        known
    }

    fn shows_password(&self, line: &Line) -> bool {
        match line {
            Line::Element(element) => {
                self.elements.contains(&element.id) && value_shown(&element.props)
            }
            Line::Text(text) => self.elements.contains(&text.element) && unmasked(&text.content),
            Line::Event(Event {
                kind:
                    EventKind::Uia {
                        signal,
                        sender,
                        cached,
                        ..
                    },
                ..
            }) => {
                let changed = matches!(signal, Signal::Property { name, value }
                    if is_value(name) && shown(value));
                self.elements.contains(sender) && (changed || value_shown(cached))
            }
            Line::Window(window) => self.windows.contains(&window.hwnd) && unmasked(&window.text),
            Line::Msaa(msaa) => {
                let protected = matches!(msaa.props.states, Value::I4(states)
                    if states & STATE_PROTECTED != 0);
                protected && shown(&msaa.props.value)
            }
            Line::Message(message) => {
                self.windows.contains(&message.hwnd) && bytes_of(line).any(|text| unmasked(&text))
            }
            _ => false,
        }
    }

    /// Whether every line of `text` was typed or shown before `t`.
    fn typed_by(&self, t: WorldTime, text: &str) -> bool {
        text.lines().all(|line| {
            let mut before = self.typed.iter().filter(|typed| typed.0 <= t);
            before.any(|typed| typed.1.contains(line))
        })
    }
}

fn is_password(property: Option<&Property>) -> bool {
    property.is_some_and(|property| property.plain == Value::Bool(true))
}

fn is_value(name: &str) -> bool {
    name == "ValueValue" || name == "LegacyIAccessibleValue"
}

fn value_shown(props: &std::collections::BTreeMap<String, Property>) -> bool {
    let mut values = props.iter().filter(|(name, _)| is_value(name));
    values.any(|(_, value)| shown(&value.plain) || shown(&value.ex))
}

fn shown(value: &Value) -> bool {
    matches!(value, Value::Text(text) if unmasked(text))
}

/// Whether `text` is more than the dots a password field shows.
fn unmasked(text: &str) -> bool {
    text.chars().any(|c| !matches!(c, '●' | '•' | '*' | '\0'))
}

/// The texts a window message's buffers may hold.
pub(crate) fn bytes_of(line: &Line) -> impl Iterator<Item = String> {
    let buffers = match line {
        Line::Message(MessageLine { sent, buffer, .. }) => [sent.as_ref(), buffer.as_ref()],
        _ => [None, None],
    };
    buffers.into_iter().flatten().flat_map(|bytes| {
        let pairs = bytes.as_chunks().0.iter();
        let wide: Vec<u16> = pairs.map(|pair| u16::from_le_bytes(*pair)).collect();
        [
            String::from_utf16_lossy(&wide),
            String::from_utf8_lossy(bytes).into_owned(),
        ]
    })
}

/// Whether any string in `json` is one that `is` says yes to.
fn any_text(json: &Json, is: &impl Fn(&str) -> bool) -> bool {
    match json {
        Json::String(text) => is(text),
        Json::Array(items) => items.iter().any(|item| any_text(item, is)),
        Json::Object(fields) => fields.values().any(|field| any_text(field, is)),
        _ => false,
    }
}

/// Whether `text` has `name` as words of its own, in any case.
pub(crate) fn names(text: &str, name: &str) -> bool {
    let (text, name) = (text.to_lowercase(), name.to_lowercase());
    let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut places = text.match_indices(&name);
    !name.is_empty()
        && places.any(|(at, _)| {
            let after = text[at + name.len()..].chars().next();
            !letter(text[..at].chars().next_back()) && !letter(after)
        })
}

/// The account whose profile folder `text` has a path into, unless it is
/// nobody's.
#[must_use]
pub fn profile_owner(text: &str) -> Option<&str> {
    let separator = |c: char| c == '\\' || c == '/';
    let mut parts = text.split(separator);
    parts.next();
    while let Some(part) = parts.next() {
        if !part.eq_ignore_ascii_case("users") {
            continue;
        }
        let rest = parts.next()?;
        let end = |c: char| {
            matches!(
                c,
                '"' | '\'' | '>' | '<' | '|' | ':' | '*' | '?' | '\r' | '\n'
            )
        };
        let name = rest.split(end).next().unwrap_or(rest);
        let nobody = NOBODY.iter().any(|one| name.eq_ignore_ascii_case(one));
        if !name.trim().is_empty() && !nobody {
            return Some(name);
        }
    }
    None
}
