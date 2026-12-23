//! A recording holds every input of the speech reducer: over the lines of a real
//! run of speech's thread, with eSpeak NG's real host and the mixer, a second
//! reducer is given each input its thread took, at its line's time, and writes
//! the lines the first did. A recording broken by hand is told.

use verbatim_recording::line::{Checkpoint, Json, Kind, Origin, Part, PartName, Sent, Take};
use verbatim_recording::recorder::HandOff as _;
use verbatim_recording::recorder::carrier::HookStamp;
use verbatim_recording::recorder::route::Route;
use verbatim_recording::threads::SPEECH;
use verbatim_speech::reducer::{Effect, Input, SpeechReducer};

use super::*;

/// A line of speech's thread, or one its takes name.
#[derive(Clone)]
struct At {
    n: u64,
    speechs: bool,
    t: u64,
    kind: Kind,
}

/// What a hand-off or an observation says, but an input's own line and what
/// speech's shell alone tells: a sound outside an utterance that was not
/// played.
fn output(kind: &Kind) -> Option<String> {
    match kind {
        Kind::Send(Sent::Hand { route, item }) if *route != Route::SpeechInbox => {
            Some(format!("{route:?} {}", item.text()))
        }
        Kind::Speech(speech) if !speech.item.text().contains("SoundUnplayed") => {
            Some(format!("{} {}", speech.what, speech.item.text()))
        }
        _ => None,
    }
}

/// Each line of `memory`, its speech thread's marked.
fn lines(memory: &Memory) -> Vec<At> {
    let log = memory.log().expect("the loader takes it");
    let threads = log.lines.iter().find_map(|line| match &line.line.kind {
        Kind::Thread(start) if start.name.as_deref() == Some(SPEECH) => Some(line.line.th),
        _ => None,
    });
    let speech: Origin = threads.expect("speech's thread wrote");
    assert_ne!(speech, Origin::Finalizer);
    let line = |line: &verbatim_recording::load::Numbered| At {
        n: line.n.get(),
        speechs: line.line.th == speech,
        t: line.line.t,
        kind: line.line.kind.clone(),
    };
    log.lines.iter().map(line).collect()
}

/// The input `take` is of, read back from what the log holds.
fn input(take: &Take, lines: &[At]) -> Result<Input, String> {
    let item = match take {
        Take::Timer { .. } => return Ok(Input::Timer),
        Take::Key { item, .. } | Take::Off { item } => item,
        Take::Line(sent) => {
            let sent = lines.iter().find(|line| line.n == sent.get());
            match sent.map(|line| &line.kind) {
                Some(Kind::Send(Sent::Hand { item, .. })) => item,
                other => return Err(format!("a take of {other:?}")),
            }
        }
    };
    let item = serde_json::from_str(item.text());
    item.map(Input::Item).map_err(|error| error.to_string())
}

/// Gives a reducer each input speech's thread took, from its last checkpoint
/// where `middle`, else from its start, and holds what it hands on against the
/// thread's lines: how many inputs it was given. The last input is left out,
/// since the log may end within its turn.
fn again(lines: &[At], middle: bool) -> Result<usize, String> {
    let part = |line: &At| match &line.kind {
        Kind::Checkpoint(Checkpoint {
            part: Part::Speech { state, .. },
            ..
        }) => Some(state.text().to_owned()),
        _ => None,
    };
    let from = lines.iter().rposition(|line| part(line).is_some());
    let (from, mut reducer) = match from.filter(|_| middle) {
        Some(from) => {
            let saved = part(&lines[from]).expect("a part");
            let reducer = SpeechReducer::restore(&saved).map_err(|error| error.to_string())?;
            (from, reducer)
        }
        None => (0, SpeechReducer::new()),
    };
    let own = lines[from..].iter().filter(|line| line.speechs);
    let mut turns = 0;
    let mut recorded = Vec::new();
    let mut open: Option<(Input, u64)> = None;
    for line in own {
        if let Kind::Take(take) = &line.kind {
            if let Some((input, t)) = open.take() {
                turns += 1;
                told(&mut reducer, input, t, &mut recorded)?;
            }
            open = Some((input(take, lines)?, line.t));
        } else {
            recorded.extend(output(&line.kind));
        }
    }
    Ok(turns)
}

/// Steps `reducer` with `input` at `t`: what it hands on, written as speech's
/// thread writes it, is what `recorded` holds, which it empties.
fn told(
    reducer: &mut SpeechReducer,
    input: Input,
    t: u64,
    recorded: &mut Vec<String>,
) -> Result<(), String> {
    let what = format!("{input:?}");
    let memory = memory();
    let (by, noted) = (
        Carrier::<carrier::Inbox>::of(memory.recorder),
        Noted::default(),
    );
    let to = Lines(Carrier::of(memory.recorder));
    for effect in reducer.step(input, Time(t)) {
        if let Some(carried) = effect.carried() {
            assert_ne!(carried.route(), Route::SpeechInbox);
            let _ = by.send(carried);
        }
        match effect {
            Effect::Core(told) => to.core(told, &by, &noted),
            Effect::Plane(told) => to.plane(told, &noted),
            Effect::Host(..)
            | Effect::ReadOn(_)
            | Effect::Hosts(_)
            | Effect::Lane(_)
            | Effect::Control(_)
            | Effect::Told(_) => {}
        }
    }
    let log = memory.log().map_err(|error| error.to_string())?;
    let replayed: Vec<String> = (log.lines.iter())
        .filter_map(|line| output(&line.line.kind))
        .collect();
    let recorded = std::mem::take(recorded);
    if replayed == recorded {
        Ok(())
    } else {
        Err(format!(
            "at {t}, given {what}, it hands on {replayed:#?}, and the recording holds {recorded:#?}"
        ))
    }
}

/// A run of speech that meets each kind of input but a refused launch: a host that
/// cannot start, speech to its end, a checkpoint while a long text is spoken,
/// a key's cut, what is said too late for it, a pause, stale speech, everything
/// stopped, a host that ends and is started again, and an exit with its sound.
fn run() -> Vec<At> {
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
            matches!(told, Item::Spoke(SpeechProgress::Ended { .. })),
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
    let hook = |rig: &Rig, seq: u64, item| {
        let posts = rig.speech.posts();
        let stamped = HookStamp.stamp(seq, 0, item);
        assert!(posts.send(stamped.into()).is_ok());
    };
    rig.speech
        .hand(asking(request(1), &["absent", "espeak"]), &by);
    assert!(matches!(rig.item(), Item::SpeechApplied { .. }));
    rig.speech.hand(say(next(), "hello"), &by);
    ended(&mut rig);

    let spoken = next();
    rig.speech.hand(say(spoken, &long), &by);
    started(spoken);
    let root = memory.recorder.root_part(vec![PartName::Speech]);
    rig.speech.checkpoint(root.expect("a root part"));
    hook(&rig, 2, ToSpeech::KeyPressed(KeySeq::new(2)));
    ended(&mut rig);

    let mut paused = say(next(), "paused");
    if let ToSpeech::Say(said) = &mut paused {
        assert!(said.measured.take().is_some());
    }
    // A key's older than the one that cut ends it at once.
    rig.speech.hand(paused, &by);
    ended(&mut rig);
    let fresh = |id, text: &str| {
        let words = vec![UtteranceSegment::text(text)];
        let handed = Renderer::builtin().say(id, words, (KeySeq::new(3), trace(18)));
        ToSpeech::Say(Box::new(Say {
            handed,
            measured: None,
        }))
    };
    let spoken = next();
    rig.speech.hand(fresh(spoken, &long), &by);
    started(spoken);
    hook(&rig, 3, ToSpeech::TogglePause);
    hook(&rig, 4, ToSpeech::TogglePause);
    let stale = next();
    rig.speech.hand(fresh(stale, "stale"), &by);
    rig.speech
        .hand(ToSpeech::DropStaleSpeech(vec![stale.id()]), &by);
    ended(&mut rig);
    rig.speech.hand(ToSpeech::StopAllSpeech, &by);
    ended(&mut rig);
    let host = HostNumber(2);
    let why = "on purpose";
    rig.speech
        .host(HostItem::asked(ToHosts::EndChild { host, why }));
    rig.speech.hand(fresh(next(), "goodbye"), &by);
    ended(&mut rig);

    rig.speech.await_events();
    let sound = exits_by_sound(4_800).event(Earcon::Exit, TRACE, &by).sound;
    rig.speech.play(&sound.expect("a sound"));
    assert!(rig.speech.heard(crate::tests::instant() + BOUND));
    lines(&memory)
}

/// Whether `line` hands on, on `route`, an item whose text holds `holds`.
fn sends(line: &At, route: Route, holds: &str) -> bool {
    matches!(&line.kind, Kind::Send(Sent::Hand { route: on, item })
        if *on == route && item.text().contains(holds))
}

/// `line` with each `from` in its item's text made `to`.
fn altered(line: &mut At, from: &str, to: &str) {
    let Kind::Send(Sent::Hand { item, .. }) = &mut line.kind else {
        panic!("no hand-off: {:?}", line.kind);
    };
    let text = item.text().replace(from, to);
    assert_ne!(text, item.text());
    *item = Json::parse(text.as_bytes()).expect("JSON");
}

/// Which line a break is of.
type Is = fn(&At) -> bool;

/// What a break does to the lines, at that line's place.
type Breaks = fn(&mut Vec<At>, usize);

/// A second reducer hands on what the first did, from the start and from the
/// checkpoint in the middle; and each way a recording can be broken is told.
#[test]
fn a_recording_holds_all_that_speech_took_and_handed_on() {
    let lines = run();
    let whole = again(&lines, false).unwrap_or_else(|differs| panic!("{differs}"));
    let middle = again(&lines, true).unwrap_or_else(|differs| panic!("{differs}"));
    assert!(0 < middle && middle < whole, "{middle} of {whole}");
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
            let lines = lines.iter();
            lines.filter(move |line| sends(line, route, kind))
        });
        assert!(sent.next().is_some(), "the run has no {kind}");
    }

    let removed: Breaks = |lines, at| drop(lines.remove(at));
    let twice: Breaks = |lines, at| lines.insert(at, lines[at].clone());
    let later: Breaks = |lines, at| lines[at].t += 1;
    let speak: Is = |line| sends(line, Route::SpeechToHost, "Speak");
    let ends: Is = |line| matches!(&line.kind, Kind::Speech(said) if said.what == "end");
    let cases: [(&str, Is, Breaks); 12] = [
        (
            "a key's take is removed",
            |line| matches!(line.kind, Kind::Take(Take::Key { .. })),
            removed,
        ),
        (
            "a key's time is changed",
            |line| matches!(line.kind, Kind::Take(Take::Key { .. })),
            later,
        ),
        (
            "an answer is altered",
            |line| sends(line, Route::SpeechInbox, "\"Done\""),
            |lines, at| altered(&mut lines[at], "\"Done\":", "\"Done\":9"),
        ),
        (
            "what the audio thread did is altered",
            |line| sends(line, Route::SpeechInbox, "Finished"),
            |lines, at| altered(&mut lines[at], "\"at\":", "\"at\":1"),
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
        ),
        ("a piece is lost", speak, removed),
        ("a piece is given twice", speak, twice),
        (
            "a piece is altered",
            |line| sends(line, Route::SpeechToHost, "hello"),
            |lines, at| altered(&mut lines[at], "hello", "other"),
        ),
        (
            "a cut is not carried out",
            |line| sends(line, Route::SpeechToAudio, "Lowest"),
            removed,
        ),
        ("an end is told twice", ends, twice),
        (
            "Core is told of an end twice",
            |line| sends(line, Route::SpeechToCore, "Ended"),
            twice,
        ),
        ("an end is not told", ends, removed),
    ];
    for (what, is, breaks) in cases {
        let mut lines = lines.clone();
        let at = lines.iter().position(is);
        breaks(
            &mut lines,
            at.unwrap_or_else(|| panic!("{what}: no such line")),
        );
        assert!(again(&lines, false).is_err(), "it is not told that {what}");
    }
}
