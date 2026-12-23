//! The device, and what has not come back from the audio thread.

use super::*;

fn failed(id: u64) -> (u64, UtteranceEnding) {
    (id, no_device())
}

/// Nothing is handed on before the device first plays.
#[test]
fn speech_waits_for_the_device_to_open_first() {
    let mut bench = Bench::new();
    bench.apply(vec![wanted("espeak", &[])]);
    bench.up(1);
    assert_eq!(words(&bench.say(1, "one")), []);
    bench.device(DeviceState::Opening);
    let effects = bench.device(DeviceState::Playing(opened(1)));
    assert_eq!(words(&effects), said(0, "one"));
}

/// The device lost and back in the same format goes on where it stopped; in
/// another, what is held is handed on again from its last mark.
#[test]
fn a_device_back_in_another_format_has_speech_again_from_its_last_mark() {
    let mut bench = Bench::speaking();
    let pitch = SpeechItem::Pitch(30);
    let items = vec![pitch.clone(), text("one "), mark(0), text("two")];
    bench.say_items(1, None, items);
    bench.say(2, "three");
    bench.synthesized(1, 0);
    bench.started(0);
    bench.marked(0, 0);
    bench.item(ToSpeech::TogglePause);
    assert_eq!(bench.device(DeviceState::Opening), []);
    assert_eq!(bench.device(DeviceState::Playing(opened(1))), []);

    bench.device(DeviceState::Opening);
    let effects = bench.device(DeviceState::Playing(opened(2)));
    assert_eq!(controls(&effects), [lowest(2)], "the pause is kept");
    let again = vec![pitch, text("two")];
    assert_eq!(spoken(&effects), [(2, again)], "at the pitch in force");
    let register = Record::Register {
        generation: part(2),
        epoch: Epoch(2),
    };
    assert!(effects.contains(&Effect::Lane(register)));
    // Its start is told once.
    assert_eq!(bench.started(2), []);
    assert_eq!(bench.ends(), []);
}

/// "Downloads folder" is said with no device, then headphones go in.
#[test]
fn speech_with_no_device_is_lost() {
    let mut bench = Bench::speaking();
    bench.say(1, "playing");
    bench.synthesized(1, 0);
    bench.say(2, "waiting");
    bench.item(ToSpeech::TogglePause);
    let effects = bench.device(DeviceState::Absent);
    assert_eq!(controls(&effects), [lowest(2), Control::Pause(false)]);
    assert_eq!(std::mem::take(&mut bench.ended), [failed(1), failed(2)]);
    assert_eq!(
        to_core(&bench.say(3, "Downloads folder")),
        [ToCore::Ended(cores(3))]
    );
    assert_eq!(std::mem::take(&mut bench.ended), [failed(3)]);
    let effects = bench.device(DeviceState::Playing(opened(2)));
    assert_eq!(words(&effects), []);
    assert_eq!(words(&bench.say(4, "heard")), said(2, "heard"));
}

/// Only the silence a part starts with is left out, whichever message ends
/// it.
#[test]
fn a_parts_leading_silence_is_not_pushed() {
    let mut bench = Bench::speaking();
    bench.say(1, "one");
    let messages = vec![pcm(0, 60, 60), pcm(0, 60, 20), pcm(0, 60, 60), done(0)];
    let effects = bench.read(1, messages);
    let frames = effects.iter().filter_map(|effect| match effect {
        Effect::Lane(Record::Frames { message, skip, .. }) => Some((*message, *skip)),
        _ => None,
    });
    assert_eq!(frames.collect::<Vec<_>>(), [(1, 440), (2, 0)]);
}

/// The host is read on by what has come back, and a cut does not forget what
/// has not: the count goes on over it, and comes to nothing once the audio
/// thread has given everything back.
#[test]
fn what_has_not_come_back_is_counted_over_cuts() {
    let mut bench = Bench::speaking();
    let mut next = 0;
    let mut cuts = 0;
    // Key after key, the audio thread giving nothing back meanwhile: only
    // the records then hold the host back.
    loop {
        bench.say(cuts + 1, "one");
        let before = bench.reducer.state.unreturned.records();
        let messages: Vec<FromHost> = (0..12).map(|_| pcm(next, 60, 0)).collect();
        bench.read(1, messages);
        assert!(bench.reducer.state.unreturned.records() > before);
        cuts += 1;
        assert!(cuts < 40, "nothing holds the host back");
        bench.key(cuts);
        next += 1;
        if !bench.reading.contains(&HostNumber(1)) {
            break;
        }
        bench.read(1, vec![done(next - 1)]);
    }
    assert!(cuts > 5, "{cuts} cuts");
    let records = bench.reducer.state.unreturned.records();
    assert!(
        records <= RING && records + LARGEST_READ > RING,
        "{records}"
    );
    bench.all_back();
    assert_eq!(bench.reducer.state.unreturned.records(), 0);
    assert!(bench.reading.contains(&HostNumber(1)), "it is read on");
}

/// Nothing coming back of a device that plays is logged once.
#[test]
fn a_device_that_plays_nothing_is_logged_once() {
    let mut bench = Bench::speaking();
    bench.say(1, "one");
    // A host that stalls leaves its stretch open.
    bench.read(1, vec![pcm(0, 100, 0)]);
    let hung = Some(Time(bench.now.0 + 10 * SECOND));
    assert_eq!(bench.reducer.wake(), hung, "only the host is judged");
    bench.read(1, vec![done(0)]);
    // A pause is no stall, nor is the time before a resume.
    bench.item(ToSpeech::TogglePause);
    assert_eq!(bench.reducer.wake(), None);
    bench.later(60 * SECOND);
    bench.item(ToSpeech::TogglePause);
    assert_eq!(bench.reducer.wake(), Some(Time(bench.now.0 + 5 * SECOND)));
    let (effects, lines) = verbatim_test_log::logged(|| bench.timer());
    assert_eq!((effects, lines.len()), (vec![], 1));
    assert_eq!(bench.reducer.wake(), None, "once");
    bench.started(0);
    assert_eq!(bench.reducer.wake(), Some(Time(bench.now.0 + 5 * SECOND)));
    bench.all_back();
    assert_eq!(bench.reducer.wake(), None);
}
