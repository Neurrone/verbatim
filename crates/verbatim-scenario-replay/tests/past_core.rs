//! A recording that was stopped while Verbatim ran on: each reader's log ends
//! after Core's, and may hold Core's word that it let go of an object which the
//! replayed Core, stopped before it, still holds. That is no leak of the
//! reader's. The stop is made of a committed recording, Core's log cut before
//! such a word, its readers' where they were to end.

#![allow(clippy::expect_used, clippy::panic, clippy::wildcard_enum_match_arm)]

use std::collections::BTreeSet;
use std::path::Path;

use verbatim_recording::ids::{LogId, PipePlace};
use verbatim_recording::line::{Kind, Sent};
use verbatim_recording::load::{Folder, Log, Numbered};
use verbatim_scenario_replay::parts::split;
use verbatim_scenario_replay::replay;

/// Whether `log` is Core's.
const fn is_core(log: &Log) -> bool {
    matches!(log.id, LogId::Core { .. })
}

/// The objects that Core holds, as its message on `line` says, with the
/// message's place on its pipe; none for another line.
fn told(line: &Numbered) -> Option<(PipePlace, BTreeSet<String>)> {
    let Kind::Receive(receive) = &line.line.kind else {
        return None;
    };
    let message: serde_json::Value = serde_json::from_str(receive.item.text()).ok()?;
    let held = ["/Ask/held/ids", "/Cancel/held/ids", "/HeldView/ids"];
    let ids = held.iter().find_map(|at| message.pointer(at)?.as_array())?;
    Some((receive.at, ids.iter().map(ToString::to_string).collect()))
}

/// A reader's first message by which Core let go of an object that it held as of
/// the message before, with that one before it.
fn let_go(folder: &Folder) -> Option<(PipePlace, PipePlace)> {
    let mut readers = folder.logs.iter().filter(|log| !is_core(log));
    readers.find_map(|log| {
        let told: Vec<_> = log.lines.iter().filter_map(told).collect();
        let mut pairs = told.windows(2);
        pairs.find_map(|pair| match pair {
            [(before, held), (at, holds)] => (!held.is_subset(holds)).then_some((*before, *at)),
            _ => None,
        })
    })
}

/// `folder` with Core's log ended at the first and at the last of its turns
/// between its messages at `before` and `at`: in one of them Core lets go of what
/// the later no longer holds.
fn stopped_between(folder: &Folder, (before, at): (PipePlace, PipePlace)) -> Vec<Folder> {
    let core = folder.logs.iter().position(is_core).expect("Core's log");
    let lines = &folder.logs.get(core).expect("Core's log").lines;
    let sent = |at: PipePlace| {
        let sends = |line: &Numbered| matches!(&line.line.kind, Kind::Send(Sent::Pipe(sent)) if *sent == at);
        lines.iter().position(sends).expect("Core's send")
    };
    let (from, to) = (sent(before), sent(at));
    let takes = lines.iter().enumerate().take(to).skip(from);
    let turns = takes.filter(|(_, line)| matches!(line.line.kind, Kind::Take(_)));
    let turns: Vec<_> = turns.map(|(turn, _)| turn).collect();
    let ends = turns.first().into_iter().chain(turns.last());
    let ended = ends.map(|&turn| {
        let mut folder = folder.clone();
        let core = folder.logs.get_mut(core).expect("Core's log");
        core.lines.truncate(turn);
        folder
    });
    ended.collect()
}

/// `folder` with each reader's log ended before what ended the reader, as that of
/// one that runs on.
fn running(mut folder: Folder) -> Folder {
    for log in folder.logs.iter_mut().filter(|log| !is_core(log)) {
        let mut lines = log.lines.iter();
        let end = lines.position(|line| matches!(line.line.kind, Kind::Halt(_)));
        log.lines.truncate(end.unwrap_or(log.lines.len()));
    }
    folder
}

/// Stopped before Core let go of an object of a reader's, the recording replays
/// with no miss.
#[test]
fn a_reader_told_past_the_end_of_cores_log_leaks_nothing() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../verbatim-core-rewrite/src/features/editable_text/scenarios/text_box_keys")
        .join(verbatim_recording_db::DATABASE);
    let whole = running(verbatim_recording_db::load(&path).expect("the committed recording loads"));
    let word = let_go(&whole).expect("Core let go of an object");
    let stops = stopped_between(&whole, word);
    assert!(!stops.is_empty(), "no turn of Core's before it let go");
    for stopped in stops {
        for part in split(stopped).expect("it splits by its Cores").parts {
            let judge = replay(part).expect("it replays").judge;
            assert_eq!(judge.misses, Vec::<String>::new(), "before {word:?}");
        }
    }
}
