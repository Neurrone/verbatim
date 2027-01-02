//! The replay of speech's thread over the recording of a real run of it, with
//! eSpeak NG's real host and the mixer, from its start and from a checkpoint in
//! the middle; and each way that recording can be broken, which the replay tells.

use serde_json::json;
use verbatim_input::KeySpeechEffect;
use verbatim_protocol::speech::SpeechAsk;
use verbatim_recording::line::{Checkpoint, Json, Kind, Part, PartName, Recorded, Sent, Take};
use verbatim_recording::load::{Log, Numbered};
use verbatim_recording::recorder::carrier::HookStamp;
use verbatim_recording::recorder::route::Route;
use verbatim_scenario_replay::judge::Judge;
use verbatim_scenario_replay::speech::{Alone, replay_alone};
use verbatim_settings::Rendering;
use verbatim_speech::reducer::HostNumber;
use verbatim_speech::thread;

use super::*;

/// The replay of `log`, from its last root part where `middle`.
fn again(log: Log, middle: bool) -> Alone {
    let root = |line: &Numbered| match &line.line.kind {
        Kind::Checkpoint(Checkpoint {
            part: Part::Speech { root, .. },
            ..
        }) => Some(*root),
        _ => None,
    };
    let from = log.lines.iter().rev().find_map(root);
    let from = middle.then(|| from.expect("a part of speech's"));
    replay_alone(log, from, SpeechReducer::new).expect("speech's thread wrote")
}

/// What each of `judge`'s misses and departures says.
fn told(judge: &Judge) -> Vec<&String> {
    judge.misses.iter().chain(&judge.departures).collect()
}

/// A run of speech that meets each kind of input but a refused launch: a host that
/// cannot start, three utterances that waited for one that can, speech to its end, a checkpoint while a long text is spoken,
/// a key's cut, what is said too late for it, a pause, stale speech, everything
/// stopped, a host that ends and is started again, and an exit with its sound.
fn run() -> Log {
    let memory = memory();
    let mut rig = Rig::start(memory.recorder, None);
    let by = Carrier::<carrier::Inbox>::of(memory.recorder);
    let mut id = CallerUtteranceId::FIRST;
    let mut next = || {
        let this = id;
        id = id.next();
        this
    };
    let long = "A sentence of a long text, which goes on. ".repeat(60);
    let ended = |rig: &mut Rig| {
        let told = rig.item();
        assert!(
            matches!(
                told,
                Item::Speech(FromSpeech::Answer(SpeechAnswer::Spoke(
                    SpeechProgress::Ended { .. }
                )))
            ),
            "{told:?}"
        );
    };
    let (_client, frames) = subscribed(&rig.pipe);
    let started = |of: CallerUtteranceId| loop {
        let frame = frames.recv_timeout(BOUND).expect("a start");
        if matches!(frame, Frame::SpeechStarted { utterance, .. } if utterance == of.id()) {
            return;
        }
    };
    let hook = |rig: &Rig, seq: u64, effect: KeySpeechEffect| {
        let posts = rig.speech.posts();
        let stamped = HookStamp.stamp(seq, 0, (effect, KeySeq::new(seq)));
        assert!(posts.send(stamped.into()).is_ok());
    };
    // Three wait together, one of them of several items, for the host to come.
    let mark = UtteranceSegment::new(SpeechMark(1));
    let marked = vec![
        UtteranceSegment::text("before"),
        mark,
        UtteranceSegment::text("after"),
    ];
    let handed = Handed::fixture(next(), marked, (KeySeq::new(1), trace(17)));
    let measured = None;
    let marked = FromCore::Say(Box::new(Say { handed, measured }));
    for waits in [marked, say(next(), "second"), say(next(), "third")] {
        rig.speech.hand(waits, &by);
    }
    rig.speech
        .hand(asking(request(1), &["absent", "espeak"]), &by);
    assert!(matches!(
        rig.item(),
        Item::Speech(FromSpeech::Answer(SpeechAnswer::SpeechApplied { .. }))
    ));
    // In any order, which is the replay's to hold.
    let (mut marks, mut ends) = (0, 0);
    while ends < 3 {
        match rig.item() {
            Item::Speech(FromSpeech::Answer(SpeechAnswer::Spoke(SpeechProgress::Mark {
                ..
            }))) => marks += 1,
            Item::Speech(FromSpeech::Answer(SpeechAnswer::Spoke(SpeechProgress::Ended {
                ..
            }))) => ends += 1,
            other => panic!("neither a mark nor an end: {other:?}"),
        }
    }
    assert_eq!(marks, 1);
    rig.speech.hand(say(next(), "hello"), &by);
    ended(&mut rig);

    let spoken = next();
    rig.speech.hand(say(spoken, &long), &by);
    started(spoken);
    let fresh = |id, text: &str| {
        let words = vec![UtteranceSegment::text(text)];
        let handed = Handed::fixture(id, words, (KeySeq::new(3), trace(18)));
        FromCore::Say(Box::new(Say {
            handed,
            measured: None,
        }))
    };
    // An end is told between Core's root part and speech's own.
    let root = memory.recorder.root_part(vec![PartName::Speech]);
    hook(&rig, 2, KeySpeechEffect::Cancel);
    ended(&mut rig);
    let spoken = next();
    rig.speech.hand(fresh(spoken, &long), &by);
    started(spoken);
    rig.speech.checkpoint(root.expect("a root part"));
    hook(&rig, 3, KeySpeechEffect::Cancel);
    ended(&mut rig);

    let mut paused = say(next(), "paused");
    if let FromCore::Say(said) = &mut paused {
        assert!(said.measured.take().is_some());
    }
    // A key's older than the one that cut ends it at once.
    rig.speech.hand(paused, &by);
    ended(&mut rig);
    let spoken = next();
    rig.speech.hand(fresh(spoken, &long), &by);
    started(spoken);
    hook(&rig, 4, KeySpeechEffect::TogglePause);
    hook(&rig, 5, KeySpeechEffect::TogglePause);
    let stale = next();
    rig.speech.hand(fresh(stale, "stale"), &by);
    rig.speech.hand(
        FromCore::Asked(SpeechAsk::DropStaleSpeech(vec![stale.id()])),
        &by,
    );
    ended(&mut rig);
    rig.speech
        .hand(FromCore::Asked(SpeechAsk::StopAllSpeech), &by);
    ended(&mut rig);
    let host = HostNumber(2);
    let why = "on purpose";
    rig.speech
        .host(HostItem::asked(ToHosts::EndChild { host, why }));
    rig.speech.hand(fresh(next(), "goodbye"), &by);
    ended(&mut rig);

    rig.speech.await_events();
    let sound = exits_by_sound(4_800)
        .event(Earcon::Exit, Rendering::fixture(), (None, TRACE), &by)
        .sound;
    rig.speech.play(&sound.expect("a sound"));
    assert!(rig.heard());
    memory.log().expect("the loader takes it")
}

/// Whether `line` hands on, on `route`, an item whose text holds `holds`.
fn sends(line: &Numbered, route: Route, holds: &str) -> bool {
    matches!(&line.line.kind, Kind::Send(Sent::Hand { route: on, item })
        if *on == route && item.text().contains(holds))
}

/// `line` with each `from` in its item's text made `to`.
fn altered(line: &mut Numbered, from: &str, to: &str) {
    let Kind::Send(Sent::Hand { item, .. }) = &mut line.line.kind else {
        panic!("no hand-off: {:?}", line.line.kind);
    };
    let text = item.text().replace(from, to);
    assert_ne!(text, item.text());
    *item = Json::parse(text.as_bytes()).expect("JSON");
}

/// Has the thread take the hand-off at `at` a minute later, and the recording end
/// with that turn, so that nothing but the turn's own time is changed.
fn take_late(lines: &mut Vec<Numbered>, at: usize) {
    let sent = lines[at].n;
    let taken = |line: &Numbered| match &line.line.kind {
        Kind::Take(Take::Line(of)) => Some(*of),
        _ => None,
    };
    let take = lines.iter().position(|line| taken(line) == Some(sent));
    let take = take.expect("its take");
    let mut later = lines.iter().skip(take + 1);
    let turn = later.position(|line| matches!(line.line.kind, Kind::Take(_)));
    lines.truncate(take + 1 + turn.expect("a later take"));
    for line in &mut lines[take..] {
        line.line.t += 60_000_000;
    }
}

/// Puts an `overdue` line that says `due` after the line at `at`.
fn say_overdue(lines: &mut Vec<Numbered>, at: usize, due: u64) {
    say_after(
        lines,
        at,
        Recorded::of(thread::OVERDUE, &json!({"due": due})),
    );
}

/// Puts the `speech` line `said` after the line at `at`.
fn say_after(lines: &mut Vec<Numbered>, at: usize, said: serde_json::Result<Recorded>) {
    let mut line = lines[at].clone();
    line.line.kind = Kind::Speech(said.expect("a line"));
    lines.insert(at + 1, line);
}

/// Audio the shell dropped is told for debugging: the replay, which plays none,
/// passes over the line.
fn dropped_audio_is_passed_over(mut log: Log) {
    let read: Is = |line| sends(line, Route::SpeechToAudio, "Frames");
    let at = log.lines.iter().position(read).expect("audio");
    let run = thread::DroppedAudio {
        utterance: None,
        why: "no such rate".to_owned(),
        pieces: 2,
        audio_us: Some(5),
    };
    say_after(
        &mut log.lines,
        at,
        Recorded::of(thread::AUDIO_DROPPED, &run),
    );
    assert_eq!(told(&again(log, false).judge), Vec::<&String>::new());
}

/// Which line a break is of.
type Is = fn(&Numbered) -> bool;

/// What a break does to the lines, at that line's place.
type Breaks = fn(&mut Vec<Numbered>, usize);

/// The replay makes again all that speech's thread made, from its start and from
/// the checkpoint in the middle; and each way the recording can be broken is told,
/// by what stands beside it here.
#[test]
fn a_run_of_speech_replays_and_each_way_to_break_it_is_told() {
    let log = run();
    let whole = again(log.clone(), false);
    assert_eq!(told(&whole.judge), Vec::<&String>::new());
    let middle = again(log.clone(), true);
    assert_eq!(told(&middle.judge), Vec::<&String>::new());
    let (later, turns) = (middle.turns, whole.turns);
    assert!(0 < later && later < turns, "{later} of {turns}");
    let kinds = [
        "Say",
        "ApplySpeech",
        "StopAllSpeech",
        "DropStaleSpeech",
        "Launched",
        "Exited",
        "Quitting",
        "Started",
        "Finished",
        "Room",
        "SoundEnded",
        "Read",
        "Lost",
    ];
    for kind in kinds {
        let given = [Route::ToSpeech, Route::SpeechInbox];
        let mut sent = given.into_iter().flat_map(|route| {
            let lines = log.lines.iter();
            lines.filter(move |line| sends(line, route, kind))
        });
        assert!(sent.next().is_some(), "the run has no {kind}");
    }

    dropped_audio_is_passed_over(log.clone());

    let removed: Breaks = |lines, at| drop(lines.remove(at));
    let twice: Breaks = |lines, at| lines.insert(at, lines[at].clone());
    let later: Breaks = |lines, at| lines[at].line.t += 1;
    let key: Is = |line| matches!(line.line.kind, Kind::Take(Take::Key { .. }));
    let speak: Is = |line| sends(line, Route::SpeechToHost, "Speak");
    let ends: Is = |line| matches!(&line.line.kind, Kind::Speech(said) if said.what == "end");
    let last: Is = |line| sends(line, Route::SpeechToShell, "Told");
    let launched: Is = |line| sends(line, Route::SpeechInbox, "Launched");
    let cases: [(&str, Is, Breaks, &str); 15] = [
        ("a key's take is removed", key, removed, "never used"),
        ("a key's time is changed", key, later, "\"cut\" differs"),
        (
            "an answer is altered",
            |line| sends(line, Route::SpeechInbox, "\"Done\""),
            |lines, at| altered(&mut lines[at], "\"Done\":", "\"Done\":9"),
            "a hand-off",
        ),
        (
            "what the audio thread did is altered",
            |line| sends(line, Route::SpeechInbox, "Finished"),
            |lines, at| altered(&mut lines[at], "\"at\":", "\"at\":1"),
            "differs",
        ),
        (
            "what Core said is altered",
            |line| sends(line, Route::ToSpeech, "hello"),
            |lines, at| {
                altered(
                    &mut lines[at],
                    "{\"Text\":\"hello\"}",
                    "{\"Text\":\"other\"}",
                );
            },
            "a hand-off on SpeechToHost differs",
        ),
        ("a piece is lost", speak, removed, "Speak"),
        ("a piece is given twice", speak, twice, "never used"),
        (
            "a piece is altered",
            |line| sends(line, Route::SpeechToHost, "hello"),
            |lines, at| altered(&mut lines[at], "hello", "other"),
            "a hand-off on SpeechToHost differs",
        ),
        (
            "a cut is not carried out",
            |line| sends(line, Route::SpeechToAudio, "Lowest"),
            removed,
            "Lowest",
        ),
        ("an end is told twice", ends, twice, "\"end\""),
        (
            "Core is told of an end twice",
            |line| sends(line, Route::SpeechToCore, "Ended"),
            twice,
            "Ended",
        ),
        // Its thread's `over` line shows that there was no more to come.
        ("its last word is not told", last, removed, "Over"),
        ("an end is not told", ends, removed, "\"end\""),
        (
            "speech's timer was due and is not recorded",
            launched,
            take_late,
            "overdue",
        ),
        (
            "an input is said to be overdue and is not",
            key,
            |lines, at| say_overdue(lines, at, 5),
            "overdue",
        ),
    ];
    for (what, is, breaks, tells) in cases {
        let mut log = log.clone();
        let at = log.lines.iter().position(is);
        let at = at.unwrap_or_else(|| panic!("{what}: no such line"));
        breaks(&mut log.lines, at);
        let judge = again(log, false).judge;
        let told = told(&judge);
        eprintln!("{what}: {:.300}", told.first().map_or("", |told| told));
        assert!(
            told.iter().any(|told| told.contains(tells)),
            "{what}: {told:?}"
        );
    }
}

/// From a checkpoint, the replay makes all that speech's thread told Core after
/// its own part and nothing it told before, even after Core's root part, which
/// Core therefore takes from the recording.
#[test]
fn what_speech_told_core_on_either_side_of_its_part_has_one_source() {
    let log = run();
    let part = |line: &Numbered| match &line.line.kind {
        Kind::Checkpoint(checkpoint) => Some(checkpoint.part.root().unwrap_or(line.n)),
        _ => None,
    };
    let mut parts = log.lines.iter().filter(|line| part(line).is_some());
    let (root, own) = (
        parts.next().expect("Core's"),
        parts.next().expect("its own"),
    );
    assert_eq!(part(own), Some(root.n));
    let ends = log.lines.iter().filter(|line| {
        matches!(&line.line.kind, Kind::Send(Sent::Hand { route, .. }) if *route == Route::SpeechToCore)
    });
    let (before, after): (Vec<_>, Vec<_>) = ends.map(|line| line.n).partition(|n| *n < own.n);
    assert!(before.iter().any(|n| *n > root.n), "{before:?}");
    assert_ne!(after, Vec::new());
    let whole: Vec<_> = before.iter().chain(&after).copied().collect();
    assert_eq!(again(log.clone(), false).told, whole);
    assert_eq!(again(log.clone(), true).told, after);

    for (at, is_told) in [(before.last(), false), (after.first(), true)] {
        let mut log = log.clone();
        let line = log.lines.iter_mut().find(|line| Some(&line.n) == at);
        altered(line.expect("a line"), "\"utterance\":", "\"utterance\":9");
        let judge = again(log, true).judge;
        assert_eq!(!told(&judge).is_empty(), is_told, "{judge:?}");
    }
}
