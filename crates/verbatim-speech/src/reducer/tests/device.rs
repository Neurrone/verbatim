//! The device, and what has not come back from the audio thread.

use super::*;

fn failed(id: u64) -> (u64, UtteranceEnding) {
    (id, no_device())
}

/// The device lost for good: everything held ends, waiting or handed on, and a
/// pause with it, whether the first part held is the newest lost or before it.
/// What is said next is handed on, whatever became of the device.
#[test]
fn a_loss_ends_everything_held() {
    for through in [0, 1] {
        let mut bench = Bench::speaking();
        bench.say(1, "playing");
        bench.synthesized(1, 0);
        bench.say(2, "handed on");
        bench.say(3, "waiting");
        bench.started(0);
        bench.item(ToSpeech::TogglePause);
        let effects = bench.output_lost(through);
        assert_eq!(controls(&effects), [lowest(2), Control::Pause(false)]);
        assert_eq!(
            std::mem::take(&mut bench.ended),
            [failed(1), failed(2), failed(3)]
        );
        bench.synthesized(1, 1);
        assert_eq!(words(&bench.say(4, "heard")), said(2, "heard"));
    }
}

/// "Apples" is cut by a key as its open fails, and "Bananas" is said: the loss,
/// told after both, is of nothing held. So is one behind a drop.
#[test]
fn a_loss_of_what_was_let_go_of_ends_nothing() {
    let mut bench = Bench::speaking();
    assert_eq!(bench.output_lost(0), [], "nothing was held");
    bench.say(1, "Apples");
    bench.synthesized(1, 0);
    bench.key(1);
    bench.ended.clear();
    bench.say(2, "Bananas");
    assert_eq!(bench.output_lost(0), []);
    bench.synthesized(1, 1);
    bench.stale(&[2]);
    bench.ended.clear();
    bench.say(3, "Cherries");
    assert_eq!(bench.output_lost(1), []);
    assert_eq!(bench.ends(), []);
    // One above it was given to the audio thread while the open ran.
    bench.output_lost(2);
    assert_eq!(bench.ended, [failed(3)]);
}

/// Only the silence a part starts with is left out, whichever message ends
/// it.
#[test]
fn a_parts_leading_silence_is_not_pushed() {
    let mut bench = Bench::speaking();
    bench.say(1, "one");
    assert_eq!(pushed(&mut bench, 1, 0), [(1, 440), (2, 0)]);
}

/// With trimming off, all of a part's audio is pushed, by the host that was
/// started and by the one started after it was lost.
#[test]
fn a_synthesizer_started_without_trimming_keeps_its_silence_in_every_host() {
    let mut bench = Bench::new();
    bench.apply_trimming(vec![wanted("espeak", &[])], false);
    bench.up(1);
    bench.say(1, "one");
    let all = [(0, 0), (1, 0), (2, 0)];
    assert_eq!(pushed(&mut bench, 1, 0), all);
    let _ = bench.lost(1);
    bench.say(2, "two");
    bench.up(2);
    assert_eq!(pushed(&mut bench, 2, 1), all);
}

/// The messages of the part `of` that are pushed, each with the frames left out
/// of it, where `host` sends two that start with silence and one of silence
/// alone.
pub(super) fn pushed(bench: &mut Bench, host: u64, of: u32) -> Vec<(usize, u32)> {
    let messages = vec![pcm(of, 60, 60), pcm(of, 60, 20), pcm(of, 60, 60), done(of)];
    let effects = bench.read(host, messages);
    let frames = effects.iter().filter_map(|effect| match effect {
        Effect::Lane(Record::Frames { message, skip, .. }) => Some((*message, *skip)),
        _ => None,
    });
    frames.collect()
}

/// A read of marks alone, of the smallest a host can send, brings fewer records
/// than are kept free for one: a pipe to a host holds this many bytes
/// (`PIPE_BUFFER`, `crates/verbatim-core-shell/src/speech/children.rs`), and a frame starts
/// with a line of its length and an empty one.
#[test]
fn a_read_of_marks_alone_fits_what_is_kept_free() {
    use std::io;

    use crate::hosting;

    /// The bytes of the bodies put in it.
    struct Bodies(Vec<u8>);

    impl hosting::Framing for Bodies {
        fn body(
            &mut self,
            put_body: impl FnOnce(&mut Vec<u8>) -> io::Result<()>,
        ) -> io::Result<()> {
            put_body(&mut self.0)
        }
        fn body_and_raw(
            &mut self,
            put_body: impl FnOnce(&mut Vec<u8>) -> io::Result<()>,
            put_raw: impl FnOnce(&mut Vec<u8>) -> io::Result<()>,
        ) -> io::Result<()> {
            put_body(&mut self.0)?;
            put_raw(&mut self.0)
        }
    }

    const PIPE_BUFFER: usize = 4_096;
    let mark = hosting::FromHost::Mark(OutputGeneration(0), IndexMark::Speech(SpeechMark(0)));
    let mut bodies = Bodies(Vec::new());
    hosting::put_from_host(&mark, &mut bodies).unwrap();
    let frame = "Content-Length: 1\r\n\r\n".len() + bodies.0.len();
    let marks = u32::try_from(PIPE_BUFFER.div_ceil(frame)).unwrap();
    assert!(marks < LARGEST_READ, "{marks} marks in a read");
}

/// What is handed on is bounded by what has come back, which a cut does not
/// forget: with the audio thread giving nothing back, what is said waits, however
/// many keys come, and is said once it has.
#[test]
fn what_has_not_come_back_is_counted_over_cuts() {
    let mut bench = Bench::speaking();
    let mut parts = 0;
    let mut most = 0;
    for key in 1..=400 {
        let asked = words(&bench.say(key, "one"));
        if !asked.is_empty() {
            let messages: Vec<FromHost> = (0..6).map(|_| pcm(parts, 60, 0)).collect();
            bench.read(1, messages);
        }
        most = most.max(bench.reducer.state.unreturned.records());
        bench.key(key);
        if !asked.is_empty() {
            bench.read(1, vec![done(parts)]);
            parts += 1;
        }
    }
    assert!((5..40).contains(&parts), "{parts} parts");
    assert!(most + LARGEST_READ <= verbatim_audio::RING, "{most}");
    assert_eq!(words(&bench.say(401, "last")), []);
    // What waits for the device is what shows that it plays nothing.
    let (_, lines) = verbatim_test_log::logged(|| bench.timer());
    assert!(!lines.is_empty(), "the stall is logged");
    bench.all_back();
    assert!(bench.reducer.state.queue.is_empty(), "it is handed on");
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
    bench.started(0);
    // A pause is no stall, nor is the time before a resume.
    bench.item(ToSpeech::TogglePause);
    assert_eq!(bench.reducer.wake(), None);
    bench.later(60 * SECOND);
    bench.item(ToSpeech::TogglePause);
    assert_eq!(bench.reducer.wake(), Some(Time(bench.now.0 + 5 * SECOND)));
    let (effects, lines) = verbatim_test_log::logged(|| bench.timer());
    assert_eq!((effects, lines.len()), (vec![], 1));
    assert_eq!(bench.reducer.wake(), None, "once");
    bench.marked(0, 0);
    assert_eq!(bench.reducer.wake(), Some(Time(bench.now.0 + 5 * SECOND)));
    bench.all_back();
    assert_eq!(bench.reducer.wake(), None);
}

/// A sound alone in its part may play for longer than a device may give nothing
/// back: once it has begun, neither it nor a mark behind it is a stall. One that
/// does not begin is, and so are words behind one, which are mixed over it.
#[test]
fn a_long_sound_alone_is_no_stall_once_it_has_begun() {
    let due = |bench: &Bench| Some(Time(bench.now.0 + 5 * SECOND));
    let mut bench = Bench::speaking();
    bench.say_items(1, None, vec![SpeechItem::Sound(sound())]);
    assert_eq!(bench.reducer.wake(), due(&bench), "it has not begun");
    bench.started(0);
    assert_eq!(bench.reducer.wake(), None, "it plays");
    bench.say_items(2, None, vec![mark(0)]);
    assert_eq!(bench.reducer.wake(), None, "the mark waits for its end");
    bench.later(60 * SECOND);
    bench.say(3, "words");
    bench.synthesized(1, 2);
    assert_eq!(bench.reducer.wake(), due(&bench), "words begin over it");
    let (_, lines) = verbatim_test_log::logged(|| bench.timer());
    assert_eq!(lines.len(), 1);
}
