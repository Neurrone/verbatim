//! A key pressed as Verbatim quits, which waits behind the quit in Core's inbox, is
//! taken and dropped as Core leaves (ADR 0010, "Limits"), and that replays with no
//! miss; one that Core never took is a miss still. The run is a committed one that
//! quits by the menu's Exit, with a second Enter put in as Core stops the hook: its
//! press and its release, of the lines the first one has.

use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Line, Over, Sent, Take};
use verbatim_recording::load::{Folder, Log};
use verbatim_windows_calls::api::route::Route;

use crate::broken::{differs, instead, recording, reloaded};

/// Puts `new` into `lines` after the first `at`, and moves on what the later lines
/// name.
fn put(lines: &mut Vec<Line>, at: usize, new: Vec<Line>) {
    let before = u64::try_from(at).expect("a place");
    let by = u64::try_from(new.len()).expect("a count");
    for line in &mut *lines {
        let named = match &mut line.kind {
            Kind::Take(Take::Line(number)) => number,
            Kind::Returned(returned) => &mut returned.call,
            Kind::Ended(ended) => &mut ended.delivered,
            Kind::Released(released) => &mut released.0,
            _ => continue,
        };
        if named.get() > before {
            *named = named.checked_add(by).expect("a number");
        }
    }
    lines.splice(at..at, new);
}

/// The first of `lines`, from `from` on, that is `is`, with its place.
fn place(lines: &[Line], from: usize, is: impl Fn(&Line) -> bool) -> (usize, Line) {
    let mut from = lines.iter().enumerate().skip(from);
    let (at, line) = from.find(|(_, line)| is(line)).expect("the line");
    (at, line.clone())
}

/// `line`, of the run's last key, 5, as the next key's, at `at`.
fn next_key(line: &Line, at: u64) -> Line {
    let mut text = line.text().expect("its text");
    for name in ["seq", "key", "KeyPressed"] {
        text = text.replace(&format!(r#""{name}":5"#), &format!(r#""{name}":6"#));
    }
    let mut line: Line = serde_json::from_str(&text).expect("it reads back");
    line.t = at;
    line
}

/// The run, with a second Enter's press and release behind its quit, and what Core
/// took of it as it left: `taken` of its own `take`s; none while the run awaits its
/// recording.
fn pressed_at_exit(taken: impl Fn(Vec<Line>) -> Vec<Line>) -> Option<Folder> {
    recording("gui/scenarios/verbatim_menu_exit").map(|folder| pressed(folder, taken))
}

/// `folder` changed so ([`pressed_at_exit`]).
fn pressed(mut folder: Folder, taken: impl Fn(Vec<Line>) -> Vec<Line>) -> Folder {
    let core = |log: &&mut Log| matches!(log.id, LogId::Core { .. });
    let log = folder.logs.iter_mut().find(core).expect("Core's log");
    let mut lines: Vec<Line> = log.lines.iter().map(|line| line.line.clone()).collect();

    let stops = |line: &Line| {
        matches!(&line.kind, Kind::Send(Sent::Hand { route: Route::CoreToHook, item })
            if item.text() == r#""StopKeys""#)
    };
    let (stopped, stop) = place(&lines, 0, stops);
    let over = |line: &Line| matches!(line.kind, Kind::Over(Over::Exit));
    let (left, over) = place(&lines, stopped, over);
    let first = |line: &Line| line.th == over.th && matches!(line.kind, Kind::Take(_));
    let (first, take) = place(&lines, left, first);

    let fifth = |line: &&Line| {
        matches!(&line.kind, Kind::Key(key) if key.seq == Some(5))
            || matches!(line.kind, Kind::Take(Take::Key { seq: 5, .. }))
    };
    let at = (stop.t, take.t);
    let of_key: Vec<Line> = lines.iter().filter(fifth).cloned().collect();
    let on_core = |line: &&Line| line.th == stop.th;
    let (core, speech): (Vec<&Line>, Vec<&Line>) = of_key.iter().partition(on_core);
    let (records, takes): (Vec<&Line>, Vec<&Line>) = core
        .into_iter()
        .partition(|line| matches!(line.kind, Kind::Key(_)));
    assert_eq!((speech.len(), records.len(), takes.len()), (1, 2, 2));
    let at_time =
        |lines: Vec<&Line>, at| lines.into_iter().map(|line| next_key(line, at)).collect();

    // The later place first, so that the earlier one stays where it is.
    put(&mut lines, first, taken(at_time(takes, at.1)));
    let heard: Vec<Line> = at_time(speech, at.0);
    let written: Vec<Line> = at_time(records, at.0);
    put(
        &mut lines,
        stopped.saturating_add(1),
        heard.into_iter().chain(written).collect(),
    );
    *log = reloaded(log, lines);
    folder
}

/// A press and its release behind the quit, taken as Core leaves, are no miss.
#[test]
fn a_key_taken_as_core_leaves_replays_the_same() {
    let Some(folder) = pressed_at_exit(|takes| takes) else {
        return;
    };
    assert_eq!(differs(folder), None);
}

/// The same key with no `take` of its own is one Core lost, since it took its
/// readers' exits, posted later.
#[test]
fn a_key_lost_as_core_leaves_is_a_miss() {
    let Some(folder) = pressed_at_exit(|_| Vec::new()) else {
        return;
    };
    let why = differs(folder).expect("it is noticed");
    assert!(
        why.contains("key 6, kb:enter, which the hook gave Core, was never taken"),
        "{why}"
    );
}

/// Another key than the replayed hook gave is a miss, taken as Core leaves too.
#[test]
fn another_key_taken_as_core_leaves_is_a_miss() {
    let other = |mut takes: Vec<Line>| {
        let press = takes.first_mut().expect("the press");
        let text = press.text().expect("its text");
        let text = instead(&text, r#""vk":13"#, r#""vk":27"#).expect("its key");
        *press = serde_json::from_str(&text).expect("it reads back");
        takes
    };
    let Some(folder) = pressed_at_exit(other) else {
        return;
    };
    let why = differs(folder).expect("it is noticed");
    assert!(why.contains("key 6 reached Core otherwise"), "{why}");
}
