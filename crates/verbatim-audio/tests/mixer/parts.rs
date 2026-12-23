//! The speech reducer's parts: played in order, dropped from the middle, cut,
//! held and lost, each room asked back given back once.

use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use verbatim_audio::{
    ClockReading, Lane, MixerBuilder, NotPushed, OutputGeneration, PartControl, PartLane, Played,
    RING, RoomNumber,
};
use verbatim_model::SpeechMark;

use crate::rig::{Bounded, ManualDevice, PCM, WAIT, listener, samples, trace, utterance};
use crate::sounds::{assert_frames, level, sound};

/// What was told, its times left out: they are the passes' own.
type Told = Played<()>;

/// The mixer with the source of parts, and one of sounds outside them.
struct Parts {
    device: ManualDevice,
    lane: PartLane,
    control: PartControl,
    told: Receiver<Told>,
    sounds: Lane,
    _mixer: Bounded,
}

fn part(number: u32) -> OutputGeneration {
    OutputGeneration(number)
}

fn untimed(played: Played) -> Told {
    match played {
        Played::Started {
            generation,
            at: _,
            clocked,
        } => Played::Started {
            generation,
            at: (),
            clocked,
        },
        Played::Heard { generation, at } => Played::Heard {
            generation,
            at: at.map(|_| ()),
        },
        Played::Mark {
            generation,
            mark,
            at: _,
        } => Played::Mark {
            generation,
            mark,
            at: (),
        },
        Played::Finished { generation, at: _ } => Played::Finished { generation, at: () },
        Played::Room(room) => Played::Room(room),
        Played::SoundEnded(sound) => Played::SoundEnded(sound),
        Played::Lost { through } => Played::Lost { through },
    }
}

fn started(number: u32) -> Told {
    Played::Started {
        generation: part(number),
        at: (),
        clocked: false,
    }
}

fn finished(number: u32) -> Told {
    Played::Finished {
        generation: part(number),
        at: (),
    }
}

fn room(number: u32) -> Told {
    Played::Room(RoomNumber(u64::from(number)))
}

fn parts() -> Parts {
    parts_on(ManualDevice {
        clockless: true,
        ..ManualDevice::default()
    })
}

fn parts_on(device: ManualDevice) -> Parts {
    let made = device.clone();
    let mut builder = MixerBuilder::new(Box::new(device.clone()), PCM, move || Box::new(made));
    let (tell, told) = mpsc::channel();
    let (lane, control) = builder
        .parts(Box::new(move |played| {
            let _ = tell.send(untimed(played));
        }))
        .expect("the source of parts");
    let (sound_listener, _) = listener();
    let source = builder.source(sound_listener).expect("a source");
    let sounds = builder.lane(source);
    Parts {
        device,
        lane,
        control,
        told,
        sounds,
        _mixer: Bounded::of(builder),
    }
}

impl Parts {
    /// Gives the part `number` whole, and asks the room of its number back.
    fn speak(&mut self, number: u32, frames: usize, value: i16) {
        self.lane.register(part(number)).unwrap();
        self.audio(number, frames, value);
        self.end(number);
    }

    fn audio(&mut self, number: u32, frames: usize, value: i16) {
        let samples = samples(frames, value);
        self.lane.frames(part(number), PCM, &samples).unwrap();
    }

    fn end(&mut self, number: u32) {
        self.lane.finish(part(number)).unwrap();
        self.lane.room(RoomNumber(u64::from(number))).unwrap();
    }

    /// Keeps the mixer from its next pass until the device is released, so
    /// that one pass takes all that is given meanwhile. Returns its waits so far.
    fn hold(&self) -> u64 {
        self.device.settle();
        self.device.hold();
        self.device.waits()
    }

    fn next(&self) -> Told {
        self.told
            .recv_timeout(WAIT)
            .expect("something is told of the parts")
    }

    /// Plays all that is given until `last` is told: everything told till then.
    fn play_until(&self, last: Told) -> Vec<Told> {
        let deadline = Instant::now() + WAIT;
        let mut told = Vec::new();
        loop {
            assert!(
                Instant::now() < deadline,
                "{last:?} is told; so far {told:?}"
            );
            self.device.play(10);
            while let Ok(next) = self.told.recv_timeout(Duration::from_millis(1)) {
                told.push(next);
                if next == last {
                    return told;
                }
            }
        }
    }

    fn nothing_more(&self) {
        self.device.settle();
        assert_eq!(self.told.try_recv(), Err(mpsc::TryRecvError::Empty));
    }

    fn stops(&self) -> u32 {
        self.device.state.0.lock().unwrap().stops
    }
}

/// `count` frames of `value` as the device is given them.
fn frames(count: usize, value: i16) -> Vec<f32> {
    vec![level(value); count]
}

/// A part's start, mark, end and rooms are told in the order they play, and a
/// room asked amid its audio comes back before its end.
#[test]
fn parts_play_in_order_and_each_room_comes_back_once_all_before_it_has_played() {
    let mut parts = parts();
    parts.lane.register(part(1)).unwrap();
    parts.audio(1, 15, 1_000);
    parts.lane.mark(part(1), SpeechMark(4)).unwrap();
    parts.lane.room(RoomNumber(9)).unwrap();
    parts.audio(1, 15, 1_000);
    parts.end(1);
    parts.speak(2, 12, 2_000);

    let told = parts.play_until(room(2));
    let mark = Played::Mark {
        generation: part(1),
        mark: SpeechMark(4),
        at: (),
    };
    let expected = [
        started(1),
        mark,
        room(9),
        finished(1),
        room(1),
        started(2),
        finished(2),
        room(2),
    ];
    assert_eq!(told, expected);
    let written = [frames(30, 1_000), frames(12, 2_000)].concat();
    assert_frames(&parts.device.written(), &written);
    parts.nothing_more();
}

/// A device with a clock tells when it passed a part's first frame.
#[test]
fn a_part_is_heard_once_the_devices_clock_has_passed_its_start() {
    let device = ManualDevice::default();
    *device.clock.lock().unwrap() = Some(ClockReading {
        frames: 5,
        age: Duration::ZERO,
    });
    let mut parts = parts_on(device);
    parts.speak(1, 30, 1_000);
    parts.device.wait_written(10, "the part starts");
    parts.device.play(5);
    let generation = part(1);
    let (at, clocked) = ((), true);
    assert_eq!(
        parts.next(),
        Played::Started {
            generation,
            at,
            clocked
        }
    );
    let at = Some(());
    assert_eq!(parts.next(), Played::Heard { generation, at });
}

/// What is dropped from the middle, not yet given to the device, goes with its
/// room given back at once; what plays in front is not touched, and what comes
/// after it follows that.
#[test]
fn a_range_dropped_from_the_middle_leaves_what_plays_in_front_untouched() {
    let mut parts = parts();
    parts.speak(1, 30, 1_000);
    parts.device.wait_written(10, "the first part starts");
    parts.speak(2, 20, 2_000);
    parts.lane.register(part(3)).unwrap();
    parts.audio(3, 20, 3_000);
    parts.lane.mark(part(3), SpeechMark(1)).unwrap();
    parts.device.settle();

    parts.control.dropped(&(part(2)..part(4)));
    parts.lane.room(RoomNumber(3)).unwrap();
    parts.speak(4, 10, 4_000);
    assert_eq!((parts.next(), parts.next()), (room(2), room(3)));

    let told = parts.play_until(room(4));
    let expected = [
        started(1),
        finished(1),
        room(1),
        started(4),
        finished(4),
        room(4),
    ];
    assert_eq!(told, expected);
    let written = [frames(30, 1_000), frames(10, 4_000)].concat();
    assert_frames(&parts.device.written(), &written);
}

/// The device's queue is taken back where it holds some of what is dropped,
/// and the part in front is given to it again from where it had played.
#[test]
fn a_dropped_part_the_device_holds_is_taken_back_from_it() {
    let mut parts = parts();
    let before = parts.hold();
    parts.speak(1, 5, 1_000);
    parts.speak(2, 20, 2_000);
    parts.device.release();
    parts
        .device
        .wait_written(10, "both parts are with the device");
    parts.device.settle();
    assert!(parts.device.waits() > before);
    let stops = parts.stops();

    parts.control.dropped(&(part(2)..part(3)));
    assert_eq!(parts.next(), room(2));
    parts.device.settle();
    assert_eq!(parts.stops(), stops + 1);
    let written = [frames(5, 1_000), frames(5, 2_000), frames(5, 1_000)].concat();
    assert_frames(&parts.device.written(), &written);
    assert_eq!(
        parts.play_until(room(1)),
        [started(1), finished(1), room(1)]
    );
}

/// A cut empties a full ring in one pass, whatever the source has room for,
/// and gives each room back once; what is said next plays.
#[test]
fn a_full_ring_that_is_cut_is_emptied_in_one_pass() {
    let mut parts = parts();
    let waits = parts.hold();
    parts.lane.register(part(1)).unwrap();
    let pairs = RING / 2 - 1;
    for number in 0..pairs {
        parts.audio(1, 10, 1_000);
        parts.lane.room(RoomNumber(u64::from(number))).unwrap();
    }
    parts.control.lowest(part(2));
    parts.device.release();
    let back: Vec<Told> = (0..pairs).map(|_| parts.next()).collect();
    assert_eq!(back, (0..pairs).map(room).collect::<Vec<_>>());
    parts.device.wait_failed(waits + 1);
    assert_eq!(parts.device.waits(), waits + 1, "one pass took it all");

    parts.speak(2, 10, 2_000);
    assert!(parts.play_until(finished(2)).contains(&started(2)));
    assert_frames(&parts.device.written(), &frames(10, 2_000));
}

/// A pause holds what plays, and one ended together with a stop lets nothing
/// of what was stopped be heard.
#[test]
fn a_pause_ended_with_a_stop_plays_nothing_of_what_it_held() {
    let mut parts = parts();
    parts.speak(1, 40, 1_000);
    parts.device.wait_written(10, "the part starts");
    parts.control.pause(true);
    parts.device.settle();
    let held = parts.device.written().len();
    parts.device.play(10);
    parts.device.settle();
    assert_eq!(parts.device.written().len(), held, "held where it is");

    parts.hold();
    parts.control.lowest(part(2));
    parts.control.pause(false);
    parts.speak(2, 10, 2_000);
    parts.device.release();
    parts.play_until(room(2));
    assert_frames(&parts.device.written()[held..], &frames(10, 2_000));
}

/// An open that fails loses every part given till then, and what comes later of
/// them, at one open; each room comes back, and the next part tries again.
#[test]
fn an_open_that_fails_loses_all_given_and_the_next_part_tries_again() {
    let device = ManualDevice {
        clockless: true,
        ..ManualDevice::held_opening()
    };
    device.refuse_opens(1);
    let mut parts = parts_on(device);
    parts.speak(1, 10, 1_000);
    parts
        .device
        .wait_opened(1, "a stream is opened for the part");
    // Given while the open runs, the last not whole.
    parts.speak(2, 10, 1_000);
    parts.lane.register(part(3)).unwrap();
    parts.audio(3, 10, 1_000);
    parts.device.let_open();
    let told = [parts.next(), parts.next(), parts.next()];
    let through = part(3);
    assert_eq!(told, [room(1), room(2), Played::Lost { through }]);

    parts.audio(3, 10, 1_000);
    parts.end(3);
    assert_eq!(parts.next(), room(3));
    parts.nothing_more();
    assert_eq!(parts.device.opens(), 1);

    parts.speak(4, 10, 4_000);
    assert_eq!(
        parts.play_until(room(4)),
        [started(4), finished(4), room(4)]
    );
    assert_eq!(parts.device.opens(), 2);
    assert_frames(&parts.device.written(), &frames(10, 4_000));
}

/// A stream that fails before it has played any of a part was that part's one
/// try: the part is lost, and the next opens once for itself.
#[test]
fn a_stream_that_fails_before_it_has_played_is_opened_once_for_each_part() {
    use std::sync::atomic::Ordering::SeqCst;
    let mut parts = parts();
    for id in 1..=3 {
        parts.device.fail_write.store(true, SeqCst);
        parts.speak(id, 10, 1_000);
        let through = part(id);
        let told = [parts.next(), parts.next()];
        assert_eq!(told, [room(id), Played::Lost { through }]);
        parts.nothing_more();
        assert_eq!(parts.device.opens(), id);
    }
    parts.speak(4, 10, 4_000);
    let told = parts.play_until(room(4));
    assert_eq!(told, [started(4), finished(4), room(4)]);
}

/// What is paused is kept through an open that fails for a sound, and plays
/// once resumed.
#[test]
fn paused_parts_are_kept_through_a_failed_open() {
    let mut parts = parts();
    parts.device.refuse_opens(1);
    parts.control.pause(true);
    parts.speak(1, 10, 1_000);
    parts.nothing_more();
    assert_eq!(parts.device.opens(), 0);
    let earcon = sound(5, 3_000);
    let played = parts
        .sounds
        .play_to_end(utterance(7), trace(7), &earcon, 1.0);
    played.unwrap();
    parts.device.wait_opened(1, "the sound tries an open");
    parts.nothing_more();

    parts.control.pause(false);
    assert_eq!(
        parts.play_until(room(1)),
        [started(1), finished(1), room(1)]
    );
    assert_eq!(parts.device.opens(), 2);
}

/// A stream that fails as it plays is followed by one more, on which the parts
/// go on from where they stopped, with nothing lost.
#[test]
fn parts_go_on_where_they_stopped_on_the_stream_after_one_that_failed() {
    let mut parts = parts();
    parts.speak(1, 30, 1_000);
    parts.device.wait_written(10, "the part starts");
    parts.device.play(4);
    assert_eq!(parts.next(), started(1));
    parts.device.settle();
    parts.device.between_passes(|_| {
        use std::sync::atomic::Ordering::SeqCst;
        parts.device.fail.store(true, SeqCst);
        parts.device.changed.store(true, SeqCst);
    });
    let told = parts.play_until(room(1));
    assert_eq!(told, [finished(1), room(1)]);
    assert_eq!(parts.device.opens(), 2);
}

/// A sound that plays, and one still to come, go with their part.
#[test]
fn a_dropped_parts_sounds_are_not_heard() {
    let mut parts = parts();
    parts.lane.register(part(1)).unwrap();
    for _ in 0..2 {
        let sound = sound(40, 1_000);
        parts.lane.sound(part(1), &sound, 1.0).unwrap();
        parts.audio(1, 20, 1_000);
    }
    parts.end(1);
    parts.device.wait_written(10, "the part starts");
    parts.device.settle();
    let cut = parts.device.written().len();
    parts.control.lowest(part(2));
    assert_eq!(parts.next(), room(1));
    parts.speak(2, 10, 2_000);
    parts.play_until(room(2));
    parts.device.play(10);
    parts.device.settle();
    assert_frames(&parts.device.written()[cut..], &frames(10, 2_000));
}

/// A room is not given back before all in front of it has played.
#[test]
fn a_room_waits_for_the_audio_before_it() {
    let mut parts = parts();
    parts.lane.register(part(1)).unwrap();
    parts.audio(1, 15, 1_000);
    parts.lane.room(RoomNumber(9)).unwrap();
    parts.end(1);
    parts.device.wait_written(10, "the part starts");
    parts.device.settle();
    parts.device.play(10);
    assert_eq!(parts.next(), started(1));
    parts.nothing_more();
    assert_eq!(parts.play_until(room(1)), [room(9), finished(1), room(1)]);
}

/// What stands live behind a dropped part moves up, its mark and its sound with
/// it: the audio thread may have taken it before it saw the range.
#[test]
fn what_stands_behind_a_dropped_part_moves_up_with_its_mark_and_sound() {
    let mut parts = parts();
    parts.speak(1, 20, 1_000);
    parts.device.wait_written(10, "the first part starts");
    parts.speak(2, 20, 2_000);
    parts.lane.register(part(3)).unwrap();
    parts.audio(3, 10, 3_000);
    parts.lane.mark(part(3), SpeechMark(1)).unwrap();
    parts.lane.sound(part(3), &sound(5, 500), 1.0).unwrap();
    parts.audio(3, 10, 3_000);
    parts.end(3);
    parts.device.settle();
    parts.control.dropped(&(part(2)..part(3)));
    assert_eq!(parts.next(), room(2));
    let mark = Played::Mark {
        generation: part(3),
        mark: SpeechMark(1),
        at: (),
    };
    let expected = [
        started(1),
        finished(1),
        room(1),
        started(3),
        mark,
        finished(3),
        room(3),
    ];
    assert_eq!(parts.play_until(room(3)), expected);
    let both = vec![level(3_000) + level(500); 5];
    let written = [frames(20, 1_000), frames(10, 3_000), both, frames(5, 3_000)].concat();
    assert_frames(&parts.device.written(), &written);
}

/// While paused, no pass follows by itself, so the one that sees a drop gives
/// back every room of it, though the part held fills the source and the
/// dropped one still stands in the ring.
#[test]
fn a_drop_while_paused_gives_every_room_back_at_once() {
    let mut parts = parts();
    parts.control.pause(true);
    parts.speak(1, 90, 1_000);
    parts.lane.register(part(2)).unwrap();
    parts.audio(2, 40, 2_000);
    parts.hold();
    parts.control.dropped(&(part(2)..part(3)));
    parts.lane.room(RoomNumber(2)).unwrap();
    parts.device.release();
    assert_eq!(parts.next(), room(2));
    parts.nothing_more();
}

/// The ring holds as many records as it says, and refuses the next without
/// waiting.
#[test]
fn a_full_ring_refuses_the_next_record() {
    let mut parts = parts();
    parts.hold();
    parts.lane.register(part(1)).unwrap();
    for _ in 1..RING {
        parts.lane.mark(part(1), SpeechMark(1)).unwrap();
    }
    let refused = parts.lane.mark(part(1), SpeechMark(1));
    assert_eq!(refused, Err(NotPushed::Full));
    parts.device.release();
}
