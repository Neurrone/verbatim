//! The tables of keys a recording holds, against those the replayed Core
//! makes. A recorded table is read as text, each gesture's use as a word, and
//! decides no key: it says what Core's commands were, so that one gained since
//! is a note where the recording never presses its key, and where it does, the
//! key's miss names both uses.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;
use verbatim_core_rewrite::commands;
use verbatim_input::TableGeneration;
use verbatim_recording::line::{Kind, Sent};
use verbatim_windows_calls::api::route::Route;

use crate::recording::Process;

/// A recorded table's gestures, each with its use, as its line names them.
pub type Uses = BTreeMap<String, String>;

/// A table's line, as its act writes it.
#[derive(Deserialize)]
struct Line {
    #[serde(rename = "HookTable")]
    table: Written,
}

#[derive(Deserialize)]
struct Written {
    generation: TableGeneration,
    gestures: Uses,
}

/// The table a hand-off of `content` gives the hook, if it gives one.
fn written(content: &str) -> Option<Written> {
    Some(serde_json::from_str::<Line>(content).ok()?.table)
}

/// The gestures of the table of `generation` that `process` recorded; none
/// where it recorded no such table.
pub(crate) fn recorded(process: &Process, generation: TableGeneration) -> Option<Uses> {
    process.lines.iter().find_map(|line| {
        let Kind::Send(Sent::Hand { route, .. }) = &line.kind else {
            return None;
        };
        let content = crate::recording::hand_of(&line.kind)?;
        let table = (*route == Route::CoreToHook).then(|| written(content))??;
        (table.generation == generation).then_some(table.gestures)
    })
}

/// How a table the replayed Core gave the hook differs from the recorded one of
/// its generation, by gesture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableDiffers {
    generation: TableGeneration,
    /// Each gesture that differs, with its use then and now.
    gestures: BTreeMap<String, (Option<String>, Option<String>)>,
}

impl fmt::Display for TableDiffers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "table {} of the hook's keys differs from the recorded one:",
            self.generation
        )?;
        for (at, (gesture, uses)) in self.gestures.iter().enumerate() {
            f.write_str(if at == 0 { " " } else { "; " })?;
            match uses {
                (None, Some(now)) => write!(f, "{gesture} added, {now}")?,
                (Some(then), None) => write!(f, "{gesture} removed, {then}")?,
                (then, now) => write!(f, "{gesture} changed, {then:?} to {now:?}")?,
            }
            for command in commands::run_by(gesture) {
                write!(f, ", for {command:?}")?;
            }
        }
        Ok(())
    }
}

/// What a hand-off to the hook other than its recorded one is.
pub(crate) enum Other {
    /// The same generation's table, of other gestures.
    Table(TableDiffers),
    /// A table where the other is none, or is of another generation.
    Unlike,
    /// Neither is a table.
    NoTable,
}

/// Compares the hand-offs to the hook `made` and `recorded`, which differ.
pub(crate) fn compared(made: &str, recorded: &str) -> Other {
    let (made, recorded) = match (written(made), written(recorded)) {
        (None, None) => return Other::NoTable,
        (Some(made), Some(recorded)) if made.generation == recorded.generation => (made, recorded),
        (Some(_), _) | (_, Some(_)) => return Other::Unlike,
    };
    let mut gestures = BTreeMap::new();
    for gesture in made.gestures.keys().chain(recorded.gestures.keys()) {
        let then = recorded.gestures.get(gesture).cloned();
        let now = made.gestures.get(gesture).cloned();
        if then != now {
            gestures.insert(gesture.clone(), (then, now));
        }
    }
    Other::Table(TableDiffers {
        generation: made.generation,
        gestures,
    })
}
