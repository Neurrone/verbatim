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
use verbatim_config::Settings;
use verbatim_core_shell_logic::act::Saving;
use verbatim_recording::ids::{LogId, PipePlace};
use verbatim_recording::line::Over;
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
        let (keep, value) = match serde_json::from_str::<Saving<Value>>(text).ok()? {
            Saving::ForKeep { keep, settings } => (Some(keep), settings),
            Saving::Alone(settings) => (None, settings),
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
    use super::same;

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
