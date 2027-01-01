//! What each of a log's threads ended with, in words, for the tests of a real
//! run: the lines that end its loop or its root, and its panics
//! (`books/dev/src/explanation/design/replay.md`, "Spans").

use std::collections::BTreeMap;

use crate::ids::ThreadNo;
use crate::line::{Kind, Origin, PanicCatch};
use crate::load::Log;

/// Each named thread's `halt`, `over`, `panic` and `stopped` lines in `log`,
/// in order, by the thread's name: none for one whose log ends in a turn. A
/// thread that Windows made has no name and is left out.
#[must_use]
pub fn closes(log: &Log) -> BTreeMap<String, Vec<String>> {
    let mut names: BTreeMap<ThreadNo, String> = BTreeMap::new();
    let mut closes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in &log.lines {
        let Origin::Thread(thread) = line.line.th else {
            continue;
        };
        let kind = &line.line.kind;
        if let Kind::Thread(start) = kind {
            if let Some(name) = &start.name {
                names.insert(thread, name.clone());
                closes.entry(name.clone()).or_default();
            }
            continue;
        }
        let words = if let Kind::Halt(halt) = kind {
            format!("{halt:?}")
        } else if let Kind::Over(over) = kind {
            format!("{over:?}")
        } else if let Kind::Stopped(stopped) = kind {
            format!("{:?}", stopped.why)
        } else if let Kind::Panic(panic) = kind {
            match &panic.catch {
                PanicCatch::Caught { edge } => format!("a panic caught by {edge}"),
                PanicCatch::Uncaught => "a panic".to_owned(),
            }
        } else {
            continue;
        };
        if let Some(name) = names.get(&thread) {
            closes.entry(name.clone()).or_default().push(words);
        }
    }
    closes
}
