//! What a replay finds that differs from its recording: misses, which fail
//! the scenario; departures from the recorded order or content, which are
//! listed; and notes, each a table of keys other than the recorded one, a key or a
//! message that its receiver had not taken as its log ended, or where
//! the replay of a thread stopped at its last recorded line (`books/dev/src/explanation/design/replay.md`, "Where a thread's log ends").
//!
//! A thread's cursor (`world::cursor`) judges what the replay makes against the
//! thread's next line: a miss where that is another ([`Judge::wrong`]), and a
//! note where the thread's log ends ([`Judge::ends`]). Content that a line holds
//! otherwise is a departure ([`Judge::differs`]).

use std::fmt::{self, Display};

use serde::Deserialize as _;
use serde_json::Value;
use verbatim_core::Save;
use verbatim_model::synth::SynthId;
use verbatim_recording::ids::{LogId, PipePlace};
use verbatim_recording::line::Over;
use verbatim_settings::Settings;
use verbatim_windows_calls::api::{Asked, Call};

use crate::tables::TableDiffers;

/// Whether `made` and `recorded`, both a line's JSON content, say the same. The
/// replay writes its content by the type the live run wrote it by, so their texts
/// are the same almost always, and only where they are not is either parsed: as
/// JSON, the order of an object's keys is nothing, and `1` is not `1.0`.
#[must_use]
pub(crate) fn same(made: &str, recorded: &str) -> bool {
    let read = |text| serde_json::from_str::<serde_json::Value>(text).ok();
    made == recorded || read(made).is_some_and(|made| read(recorded) == Some(made))
}

/// Whether `made` and `recorded`, both a save's line, are for the same change of
/// the settings dialog's, or both for none, and hold the same settings: a setting the recording was made without
/// counts as its default, and one that only the recording has is another file.
#[must_use]
pub(crate) fn same_settings(made: &str, recorded: &str) -> bool {
    let read = |text| {
        let (keep, value) = match serde_json::from_str::<Save<Value>>(text).ok()? {
            Save::ForKeep { keep, settings } => (Some(keep), settings),
            Save::Alone(settings) => (None, settings),
        };
        let settings = Settings::deserialize(&value).ok()?;
        Some((value, (keep, settings)))
    };
    let parsed = || {
        let (made, settings) = read(made)?;
        let (recorded, then) = read(recorded)?;
        Some(settings == then && holds(&made, &recorded))
    };
    made == recorded || parsed() == Some(true)
}

/// Whether `made` has every key of `recorded`, each with its value.
fn holds(made: &Value, recorded: &Value) -> bool {
    match (made, recorded) {
        (Value::Object(made), Value::Object(recorded)) => recorded
            .iter()
            .all(|(key, recorded)| made.get(key).is_some_and(|made| holds(made, recorded))),
        _ => made == recorded,
    }
}

/// Whether `made` and `recorded`, each what Core tells the settings dialog or asks of
/// speech of its settings, say the same, but for settings, synthesizers and choices
/// that this build has and the recording was made without: each of those must be told
/// once, as this build has it of the recording's own settings file, which `by_file`
/// gives in the form of both ([`told_by_file`]) while the synthesizer in use is the one
/// that `made` is about. What the recording holds is read as plain
/// JSON, so that no later form of it is asked of it.
#[must_use]
pub(crate) fn same_but_for_added(
    made: &str,
    recorded: &str,
    by_file: impl FnOnce(Option<SynthId>) -> Option<Value>,
) -> bool {
    let read = |text| serde_json::from_str::<Value>(text).ok();
    let but_for_added = || {
        let (made, recorded) = (read(made)?, read(recorded)?);
        Some(added_by_file(
            &made,
            &recorded,
            by_file(about(&made)).as_ref(),
        ))
    };
    made == recorded || but_for_added() == Some(true)
}

/// The synthesizer that `made` is about: the one that speech is asked to run, or that the
/// dialog is told is in use. None for what is of no settings.
fn about(made: &Value) -> Option<SynthId> {
    let asked = made.pointer("/ApplySpeech/asked/first/synthesizer");
    let shown = || {
        let dialog = made.pointer("/Gui/Dialog")?;
        let told = dialog.get("Show").or_else(|| dialog.get("Answer"))?;
        let values = told.pointer("/shown/values")?.as_array()?;
        let in_use = |value: &&Value| {
            value.pointer("/0/name").and_then(Value::as_str) == Some("speech.synthesizer")
        };
        values.iter().find(in_use)?.get(1)
    };
    asked.or_else(shown)?.as_str().map(SynthId::new)
}

/// What Core tells the settings dialog and asks of speech by `file` alone, in the
/// form of each hand-off that holds settings, while the synthesizer in use is `in_use`,
/// none for the one `file` chooses.
pub(crate) fn told_by_file(file: &Settings, in_use: Option<SynthId>) -> Option<Value> {
    let (shown, asked) = verbatim_core::settings::told_by(file, in_use);
    let shown = serde_json::to_value(shown).ok()?;
    let asked = serde_json::to_value(asked).ok()?;
    Some(serde_json::json!({
        "Gui": { "Dialog": { "Show": { "shown": shown }, "Answer": { "shown": shown } } },
        "ApplySpeech": { "asked": asked },
    }))
}

/// Whether `made` holds all of `recorded`, each entry with its value and the
/// entries of a list in their order, and nothing else that is not as `by_file`,
/// the same place of what the file gives, has it.
fn added_by_file(made: &Value, recorded: &Value, by_file: Option<&Value>) -> bool {
    match (made, recorded) {
        (Value::Object(made), Value::Object(recorded)) => {
            let of_file = |key: &str| by_file.and_then(|file| file.get(key));
            made.keys()
                .filter(|key| recorded.contains_key(*key))
                .count()
                == recorded.len()
                && made.iter().all(|(key, made)| match recorded.get(key) {
                    Some(recorded) => added_by_file(made, recorded, of_file(key)),
                    None => of_file(key) == Some(made),
                })
        }
        (Value::Array(made), Value::Array(recorded)) => {
            let named = |entries: &[Value]| entries.iter().all(|entry| name(entry).is_some());
            if !(named(made) && named(recorded)) {
                let mut both = made.iter().zip(recorded).enumerate();
                return made.len() == recorded.len()
                    && both.all(|(place, (made, recorded))| {
                        added_by_file(made, recorded, by_file.and_then(|file| file.get(place)))
                    });
            }
            // An added one is told once: a second of its name, or one of a name that is
            // recorded, is none that this build adds.
            let once = |of: &Value| {
                let same = made.iter().filter(|entry| name(entry) == name(of));
                same.count() == 1
            };
            let mut recorded = recorded.iter().peekable();
            let held = made.iter().all(|made| {
                let mut of_file = by_file.and_then(Value::as_array).into_iter().flatten();
                let of_file = of_file.find(|entry| name(entry) == name(made));
                match recorded.next_if(|recorded| name(recorded) == name(made)) {
                    Some(recorded) => added_by_file(made, recorded, of_file),
                    None => of_file == Some(made) && once(made),
                }
            });
            held && recorded.next().is_none()
        }
        _ => made == recorded,
    }
}

/// What tells an entry of a list from the others: the setting of a pair, a
/// synthesizer's id, or the value of a choice.
fn name(entry: &Value) -> Option<&Value> {
    match entry {
        Value::Array(pair) => match pair.as_slice() {
            [name, _] => Some(name),
            _ => None,
        },
        Value::Object(entry) => entry.get("synthesizer").or_else(|| entry.get("value")),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => None,
    }
}

/// What the replay found so far, each one greppable line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Judge {
    /// Each call the recording does not answer, key decided otherwise, or
    /// callback with no registration: each fails the scenario.
    pub misses: Vec<String>,
    /// Each hand-off or message made otherwise than recorded.
    pub departures: Vec<String>,
    /// Each thing a thread's replay asked for or made past its last recorded
    /// line, where it stopped, each table of keys that differs from the recorded
    /// one, and each key and message that waited as its receiver's log ended.
    pub notes: Vec<Note>,
}

/// What a replay lists that fails nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// A thread's replay stopped where its log does.
    Stopped(StoppedAt),
    /// The table of keys Core gave the hook, in this log, differs from the
    /// recorded one of its generation, since Core's commands or how it makes
    /// the configuration are others than then: what differs, by field and by
    /// gesture. A key decided otherwise for it is a miss.
    Table(LogId, TableDiffers),
    /// This, a key or a message named, was given to the process of this log,
    /// which had not taken it as its log ended.
    Untaken(LogId, String),
}

impl Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stopped(stopped) => stopped.fmt(f),
            Self::Table(log, differs) => write!(f, "note {log}: {differs}"),
            Self::Untaken(log, what) => {
                write!(f, "note {log}: not taken as its log ended: {what}")
            }
        }
    }
}

/// That the replay of a thread stopped where its live run did: at its last
/// recorded line, or at the panic that ended its turn. It fails nothing: a
/// thread that ran to its loop's end has an `over` line there, which is no end
/// of its log.
#[derive(Clone, Debug, PartialEq)]
pub struct StoppedAt {
    /// The log that ends there.
    pub log: LogId,
    /// What the replay asked for or made next.
    pub lack: Lack,
}

impl Display for StoppedAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { log, lack, .. } = self;
        write!(
            f,
            "note {log}: a thread's replay stopped where its log does, before {lack}"
        )
    }
}

/// Something the replay made that its recording lacks.
#[derive(Clone, Debug, PartialEq)]
pub enum Lack {
    /// A call.
    Call(Call),
    /// The registration of a sink so asked for.
    Registration(Asked),
    /// The answer of a call.
    Answer(Call),
    /// A read of the clock.
    Clock,
    /// The step of a due that had come.
    Due(u64),
    /// A hand-off of this content.
    HandOff(serde_json::Value),
    /// A line of speech's, by what it says happened and its content.
    Speech(String, String),
    /// A message at this place on its pipe.
    Message(PipePlace),
    /// An utterance Core said, as its hand-off writes it.
    Said(serde_json::Value),
    /// A panic, by its message and where it was.
    Panic(Option<String>, Option<String>),
    /// The end of a loop, by whose it is.
    Over(&'static str, Over),
}

impl Display for Lack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Call(call) => write!(f, "{call:?}"),
            Self::Registration(asked) => write!(f, "a registration, {asked:?}"),
            Self::Answer(call) => write!(f, "the answer of {call:?}"),
            Self::Clock => f.write_str("a clock read"),
            Self::Due(due) => write!(f, "the step of a due at {due}"),
            Self::HandOff(content) => write!(f, "a hand-off, {content}"),
            Self::Speech(what, item) => write!(f, "speech's line {what:?}, {item}"),
            Self::Message(at) => write!(
                f,
                "a message at place {} on {}'s pipe",
                at.place, at.pipe.child
            ),
            Self::Said(content) => write!(f, "Core said {content}"),
            Self::Panic(message, location) => write!(
                f,
                "a panic, {}, at {}",
                message.as_deref().unwrap_or("with no text"),
                location.as_deref().unwrap_or("no known place")
            ),
            Self::Over(whose, over) => write!(f, "{whose} ended: {over:?}"),
        }
    }
}

impl Judge {
    /// Notes that a thread's replay of process `of` stopped where its live run
    /// did, before `lack`.
    pub fn ends(&mut self, of: &LogId, lack: Lack) {
        self.notes.push(Note::Stopped(StoppedAt { log: *of, lack }));
    }

    /// Notes that `what` had been given to process `of`, which had not taken it as
    /// its log ended.
    pub fn untaken(&mut self, of: &LogId, what: String) {
        self.notes.push(Note::Untaken(*of, what));
    }

    /// Lists `what`, which the replay of process `of` made otherwise than its
    /// recording holds it.
    pub fn differs(&mut self, of: &LogId, what: impl Display) {
        self.departures.push(format!("departure {of}: {what}"));
    }

    /// Lists `what`, which the recording of `of` lacks, no recording of a sound
    /// process holds, or the replay cannot follow.
    pub fn wrong(&mut self, of: &LogId, what: impl Display) {
        self.misses.push(format!("miss {of}: {what}"));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use verbatim_model::synth::{SynthId, ids};
    use verbatim_settings::Settings;

    use super::{same, same_but_for_added, told_by_file};

    /// What Core tells of a settings file with a synthesizer's section and a value
    /// that is not the default.
    fn by_file(in_use: Option<SynthId>) -> Value {
        let speech = json!({
            "trim_leading_silence": false, "synth_settings": { "onecore": { "rate": 60 } },
        });
        let file = json!({ "speech": speech, "audio": { "sound_volume": 40 } });
        let file: Settings = serde_json::from_value(file).expect("a settings file");
        told_by_file(&file, in_use).expect("JSON")
    }

    /// Each place of what Core tells of its settings that a build may add to, as the
    /// path of its list or object and the name or the place of the entry.
    const ADDED: [(&str, &str); 5] = [
        ("/Gui/Dialog/Show/shown/values", "audio.sound_volume"),
        ("/Gui/Dialog/Answer/shown/values", "audio.sound_volume"),
        ("/Gui/Dialog/Show/shown/choices/0/1", "onecore"),
        ("/ApplySpeech/asked/fallbacks", "onecore"),
        ("/ApplySpeech/asked", "trim_leading_silence"),
    ];

    /// `told` with the entry `named` of `path` changed by `change`, which is given it
    /// and answers what takes its place, none for nothing.
    fn with(
        told: &Value,
        (path, named): (&str, &str),
        change: impl Fn(Value) -> Option<Value>,
    ) -> String {
        let mut told = told.clone();
        match told.pointer_mut(path).expect("a place") {
            Value::Array(entries) => {
                let is = |entry: &Value| {
                    let name = super::name(entry).expect("a name");
                    name == named || name["name"] == named
                };
                let place = entries.iter().position(is).expect("the entry");
                let entry = entries.remove(place);
                if let Some(entry) = change(entry) {
                    entries.insert(place, entry);
                }
            }
            Value::Object(entries) => {
                let entry = entries.remove(named).expect("the entry");
                if let Some(entry) = change(entry) {
                    entries.insert(named.to_owned(), entry);
                }
            }
            other => panic!("{other}"),
        }
        told.to_string()
    }

    /// `entry` with another value, whichever its form.
    fn otherwise(entry: Value) -> Value {
        match entry {
            Value::Bool(on) => json!(!on),
            Value::Array(pair) => json!([pair[0], 77]),
            Value::Object(mut entry) => {
                let last = entry
                    .keys()
                    .find(|key| ["settings", "label"].contains(&key.as_str()));
                let last = last.expect("what it holds").clone();
                entry.insert(last, json!("other"));
                Value::Object(entry)
            }
            other => panic!("{other}"),
        }
    }

    /// A setting, a choice or a synthesizer that the recording was made without is no
    /// difference where it is as the recording's settings file has it, though that is
    /// not its default; one of any other value is, and so is one the recording has
    /// that is made otherwise, or not at all.
    #[test]
    fn what_a_build_adds_is_the_same_where_the_file_gives_it() {
        let told = by_file(None);
        for place in ADDED {
            let (now, without) = (told.to_string(), with(&told, place, |_| None));
            let changed = with(&told, place, |entry| Some(otherwise(entry)));
            let same = |made: &str, recorded: &str| {
                same_but_for_added(made, recorded, |of| Some(by_file(of)))
            };
            assert!(same(&now, &without), "{place:?} added");
            assert!(
                !same(&changed, &without),
                "{place:?} added with another value"
            );
            assert!(!same(&changed, &now), "{place:?} changed");
            assert!(!same(&without, &now), "{place:?} no longer there");
            assert!(
                !same_but_for_added(&now, &without, |_| None),
                "{place:?} of no file"
            );
        }
    }

    /// An entry that this build adds is told once: one more of it, or of one that the
    /// recording has, is a difference, though the file gives its value.
    #[test]
    fn an_entry_told_twice_is_a_difference() {
        let told = by_file(None);
        for (path, named) in &ADDED[..4] {
            let mut twice = told.clone();
            let entries = twice.pointer_mut(path).and_then(Value::as_array_mut);
            let entries = entries.expect("a list");
            let is = |entry: &&Value| {
                let name = super::name(entry).expect("a name");
                name == named || name["name"] == *named
            };
            let entry = entries.iter().find(is).expect("the entry").clone();
            entries.push(entry);
            let without = with(&told, (path, named), |_| None);
            for recorded in [told.to_string(), without] {
                let same =
                    same_but_for_added(&twice.to_string(), &recorded, |of| Some(by_file(of)));
                assert!(!same, "{path} {named}");
            }
        }
    }

    /// A setting that is one synthesizer's own is added to what is told of that one, by
    /// the value the file gives it, and is a difference in what is told of another.
    #[test]
    fn a_synthesizers_own_setting_is_added_to_what_is_told_of_it() {
        let values = "/Gui/Dialog/Show/shown/values";
        let told = |of: &str| by_file(Some(SynthId::new(of)));
        let own = |of: &str| {
            let told = told(of);
            let values = told.pointer(values).and_then(Value::as_array);
            let of_it = |value: &&Value| {
                let named = value.pointer("/0/name").and_then(Value::as_str);
                named.is_some_and(|name| name.contains(of))
            };
            let own = values.expect("values").iter().find(of_it);
            own.expect("a setting of its own").clone()
        };
        let same =
            |made: &str, recorded: &str| same_but_for_added(made, recorded, |of| Some(by_file(of)));
        for (in_use, other) in [(ids::ESPEAK, ids::ONECORE), (ids::ONECORE, ids::ESPEAK)] {
            let mut told = told(in_use);
            let others = own(other);
            let entries = told.pointer_mut(values).and_then(Value::as_array_mut);
            entries
                .expect("values")
                .retain(|entry| entry[0] != others[0]);
            let named = own(in_use)[0]["name"].as_str().expect("a name").to_owned();
            let without = with(&told, (values, &named), |_| None);
            assert!(same(&told.to_string(), &without), "{named} added");
            let mut more = told.clone();
            let entries = more.pointer_mut(values).and_then(Value::as_array_mut);
            entries.expect("values").push(others);
            assert!(
                !same(&more.to_string(), &told.to_string()),
                "{in_use}: {other}'s"
            );
        }
    }

    /// The order that synthesizers are tried in is held, and so is every part of a
    /// message that is no setting.
    #[test]
    fn what_is_no_setting_is_compared_whole() {
        let asks = |fallbacks: &[&str], request: u32| {
            let wanted = |id| json!({ "synthesizer": id, "settings": [] });
            let fallbacks: Vec<Value> = fallbacks.iter().map(wanted).collect();
            json!({ "ApplySpeech": { "request": request, "asked": { "fallbacks": fallbacks } } })
                .to_string()
        };
        let same =
            |made: &str, recorded: &str| same_but_for_added(made, recorded, |of| Some(by_file(of)));
        assert!(same(&asks(&["a", "b"], 1), &asks(&["a", "b"], 1)));
        assert!(!same(&asks(&["b", "a"], 1), &asks(&["a", "b"], 1)));
        assert!(!same(&asks(&["a", "b"], 2), &asks(&["a", "b"], 1)));
        let problem = r#"{"Gui":{"Dialog":{"Answer":{"problems":["NotSaved"]}}}}"#;
        let none = r#"{"Gui":{"Dialog":{"Answer":{"problems":[]}}}}"#;
        assert!(!same(problem, none) && !same(none, problem));
    }

    /// Content whose text differs is compared as JSON: other spacing, another
    /// order of keys, an escape and another form of one number say the same, and
    /// another value, an integer for a float, another order of a list and a text
    /// that does not read do not.
    #[test]
    fn content_is_the_same_by_its_text_or_by_its_json() {
        let recorded = r#"{"a":[1,2.0],"b":"x"}"#;
        for made in [
            recorded,
            r#"{"b":"x","a":[1,2.0]}"#,
            r#"{ "a": [1, 2.0], "b": "\u0078" }"#,
            r#"{"a":[1,2e0],"b":"x"}"#,
        ] {
            assert!(same(made, recorded), "{made}");
        }
        for made in [
            r#"{"a":[1,2],"b":"x"}"#,
            r#"{"a":[1.0,2.0],"b":"x"}"#,
            r#"{"a":[2.0,1],"b":"x"}"#,
            r#"{"a":[1,2.0],"b":"X"}"#,
            r#"{"a":[1,2.0]}"#,
            "",
        ] {
            assert!(!same(made, recorded), "{made}");
        }
        assert!(!same("[1", "[2"), "neither reads");
    }
}
