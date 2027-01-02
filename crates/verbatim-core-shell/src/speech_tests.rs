//! Speech as Core's thread holds it, and what it tells Core's inbox and the control
//! plane: with speech's own thread, the mixer and, where a test asks for one, eSpeak
//! NG's real host.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use verbatim_control::client::Client;
use verbatim_control::plane::{Answer, ControlPlane, CoreStatus, Forwarded};
use verbatim_control::protocol::{Asked, Frame, Read, ReplyPayload, Request};
use verbatim_core_live::link::{RootPort, Woke};
use verbatim_model::synth::{SettingId, SynthId, Unstarted};
use verbatim_model::{
    CallerUtteranceId, Earcon, KeySeq, SpeechMark, TraceId, UtteranceEnding, UtteranceSegment,
};
use verbatim_protocol::cause::{Began, Cause, SeenKey};
use verbatim_protocol::peer::Time;
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::speech::{SpeechAnswer, SpeechProgress};
use verbatim_recording::recorder::testing::{TestLines, by};
use verbatim_recording::recorder::{Carrier, Hands as _, Recorder, carrier, unrecorded};
use verbatim_settings::Rendering;
use verbatim_speech::Handed;
use verbatim_speech::reducer::{FromCore, Measured, Say, SpeechReducer};
use verbatim_speech_shell::testing::{LOUD, asking, exits_by_sound, lines, memory};
use verbatim_speech_shell::{Audio, SYNTH_HOST_EXE, SpeechStart};
use verbatim_test_temp::TempFolder;

use super::*;
use crate::shell::CoreInbox;

#[path = "speech/again_tests.rs"]
mod again;

/// How long a test waits for what it is owed before it fails.
const BOUND: Duration = Duration::from_secs(20);

/// Core's first utterance.
const CORES: UtteranceId = CallerUtteranceId::FIRST.id();

/// The trace Core numbers `number`.
fn trace(number: u64) -> TraceId {
    format!("core-1:{number}").parse().expect("a trace id")
}

/// Core's inbox and a control plane of the test's own, and speech on them.
struct Rig {
    speech: Speech,
    /// What speech tells by.
    told: Arc<ToOthers>,
    port: RootPort<ToCore>,
    /// What came by the last wait and is not taken yet.
    pipe: String,
    _plane: ControlPlane,
}

impl Rig {
    /// Speech that plays silently and records to `record`, its hosts run from
    /// where this build's executables are.
    fn start(recorder: &'static Recorder, record: Option<PathBuf>) -> Self {
        let built = crate::tests::folder_of(SYNTH_HOST_EXE);
        let port = RootPort::<ToCore>::new().expect("Core's port");
        let core = CoreInbox::new(port.inbox(), recorder);
        let pipe = crate::shell::test_pipe();
        let status = |forwarded| {
            let Forwarded::Asked(Asked::Read(Read::Status(reply))) = forwarded else {
                panic!("{forwarded:?}");
            };
            reply.answer(Answer::Status(CoreStatus {
                pid: verbatim_model::Pid::of::<1>(),
                version: String::new(),
                outposts: Vec::new(),
                ready: true,
            }));
        };
        let unhooked = crate::harness::Keyboard::Unhooked;
        let plane = ControlPlane::start(&pipe, unhooked, Box::new(status), unrecorded())
            .expect("the plane");
        let start = SpeechStart::new(
            &built,
            &verbatim_settings::PlayerConfig::default(),
            (Audio::Silent, record),
        );
        let inboxes = Inboxes {
            core: &core,
            plane: &plane.inbox(),
        };
        let told = Arc::new(ToOthers::new(inboxes));
        let around: Arc<dyn Around> = Arc::<ToOthers>::clone(&told);
        let speech = Speech::start(start, around, recorder).expect("speech");
        Self {
            speech,
            told,
            port,
            pipe,
            _plane: plane,
        }
    }

    /// Core's next item, what is asked of a host done on the way.
    fn item(&mut self) -> Item {
        loop {
            match self.next() {
                ToCore::Host(item) => self.speech.host(item),
                ToCore::EventEnded(ended) => self.speech.event_ended(ended),
                ToCore::Item(item) => return TestLines::take(unrecorded(), item),
                other @ (ToCore::Arrived(_)
                | ToCore::Hooked(_)
                | ToCore::KeyRecords
                | ToCore::IoFailed(_)
                | ToCore::PlaneFailed(_)) => {
                    panic!("no item: {other:?}")
                }
            }
        }
    }

    /// What came to Core's inbox next.
    fn next(&mut self) -> ToCore {
        match self.port.wait(Some(BOUND)).expect("a wait") {
            Woke::Item(item) => item,
            other @ (Woke::Io(_) | Woke::Due) => panic!("nothing came: {other:?}"),
        }
    }

    /// Waits for each event since [`Speech::await_events`] as Core's exit does,
    /// and then ends speech: whether each ended within the bound.
    fn heard(&mut self) -> bool {
        let until = crate::tests::instant() + BOUND;
        while self.speech.awaits_events() {
            let left = until.saturating_duration_since(crate::tests::instant());
            match self.port.wait(Some(left)).expect("a wait") {
                Woke::Item(ToCore::Host(item)) => self.speech.host(item),
                Woke::Item(ToCore::EventEnded(ended)) => self.speech.event_ended(ended),
                Woke::Item(ToCore::Item(item)) => drop(TestLines::take(unrecorded(), item)),
                Woke::Due if left.is_zero() => return false,
                Woke::Due => {}
                other @ (Woke::Item(_) | Woke::Io(_)) => panic!("{other:?}"),
            }
        }
        self.speech.end(until);
        true
    }

    /// Has the first of `synths` that can start run: which it is.
    fn apply(&mut self, synths: &[&str]) -> SynthId {
        self.speech.hand(asking(request(1), synths), &by());
        let told = self.item();
        let Item::Speech(FromSpeech::Answer(SpeechAnswer::SpeechApplied { running, .. })) = told
        else {
            panic!("no synthesizer runs: {told:?}");
        };
        running.synthesizer
    }
}

/// Core's utterance `id` of `text`, on the trace 17 and measured from a key.
fn say(id: CallerUtteranceId, text: &str) -> FromCore {
    let words = vec![UtteranceSegment::text(text)];
    let handed = Handed::fixture(id, words, (KeySeq::new(1), trace(17)));
    let cause = Cause::new(trace(17), Began::Key(Time(5_000_000)), Time(5_000_100));
    let ran = (Time(5_000_100), Time(5_000_100));
    let unsaid =
        verbatim_protocol::path::Unsaid::fixture(cause, ran, (0, 0, (0, 0, 0)), (0, 0), [0; 4]);
    let measured = Measured {
        path: unsaid.said(Time(5_000_200)),
        last_key: SeenKey::Pressed(Time(5_000_000)),
    };
    FromCore::Say(Box::new(Say {
        handed,
        measured: Some(measured),
    }))
}

/// A client subscribed to speech: each frame it then reads.
fn subscribed(pipe: &str) -> (Client, Receiver<Frame>) {
    let mut client = Client::connect_pipe_named(pipe).expect("a client");
    client
        .request(Request::SubscribeSpeech)
        .expect("subscribed");
    let asks = Client::connect_pipe_named(pipe).expect("another client");
    let (read, frames) = channel();
    std::thread::spawn(move || {
        while let Ok(frame) = client.next_frame() {
            if read.send(frame).is_err() {
                return;
            }
        }
    });
    (asks, frames)
}

/// The synthesizer Core asked for first cannot start, so the next runs, which
/// Core and the plane are told; what it says is told as it starts and ends, the
/// plane having the record of it before its end, and Core its end behind that;
/// and each is a line.
#[test]
fn a_synthesizer_that_starts_speaks_and_core_the_plane_and_the_recording_are_told() {
    let memory = memory();
    let mut rig = Rig::start(memory.recorder, None);
    let (mut client, frames) = subscribed(&rig.pipe);
    assert_eq!(rig.apply(&["absent", "espeak"]), SynthId::new("espeak"));
    let status = client.request(Request::Status).expect("an answer");
    let Frame::Reply {
        payload: ReplyPayload::Status(status),
        ..
    } = status
    else {
        panic!("a status reply: {status:?}");
    };
    assert_eq!(status.active_synth.as_deref(), Some("espeak"));

    rig.speech
        .hand(say(CallerUtteranceId::FIRST, "hello"), &by());
    let told = rig.item();
    let utterance = CallerUtteranceId::FIRST;
    let ended = SpeechAnswer::Spoke(SpeechProgress::Ended { utterance });
    assert!(
        matches!(&told, Item::Speech(FromSpeech::Answer(answer)) if *answer == ended),
        "{told:?}"
    );
    let started = frames.recv_timeout(BOUND).expect("its start");
    assert!(
        matches!(
            started,
            Frame::SpeechStarted {
                utterance: CORES,
                ..
            }
        ),
        "{started:?}"
    );
    let ended = Frame::SpeechEnded {
        utterance: CORES,
        ending: UtteranceEnding::Completed,
    };
    assert_eq!(frames.recv_timeout(BOUND), Ok(ended));
    let latency = client.request(Request::Latency { last_n: 10 });
    let Ok(Frame::Reply {
        payload: ReplyPayload::Latency(records),
        ..
    }) = latency
    else {
        panic!("a latency reply: {latency:?}");
    };
    let traces: Vec<TraceId> = records.iter().map(|record| record.trace_id).collect();
    assert_eq!(traces, [trace(17)]);

    let lines = lines(&memory);
    let whats: Vec<&str> = lines.iter().map(|(what, _)| what.as_str()).collect();
    let spoken = whats.iter().filter(|what| !what.starts_with("host_"));
    let spoken: Vec<_> = spoken.copied().collect();
    let expected = ["unstarted", "synthesizer", "latency", "start", "end"];
    assert_eq!(spoken, expected, "{lines:?}");
    let hosts: Vec<_> = (whats.iter().filter(|what| **what == "host_started")).collect();
    assert_eq!(hosts.len(), 2, "{lines:?}");
}

/// How many frames a test's sound has, at the mixer's rate.
const SOUND_FRAMES: usize = 14_400;

/// Core's exit waits until its sound has played to its end, the end of an
/// earlier one being no answer; it plays at the volume its line has; and that it
/// was played is a line and a frame.
#[test]
fn an_exit_waits_for_its_sounds_end_which_plays_at_its_lines_volume() {
    let folder = TempFolder::new("speech-exit-sound");
    let wav = folder.join("played.wav");
    let memory = memory();
    let mut rig = Rig::start(memory.recorder, Some(wav.clone()));
    let (_client, frames) = subscribed(&rig.pipe);
    let earlier =
        exits_by_sound(480).event(Earcon::Exit, Rendering::fixture(), (None, TRACE), &by());
    let mut renderer = exits_by_sound(SOUND_FRAMES);
    // Its own number, which the earlier one has not.
    let _ = renderer.event(Earcon::Exit, Rendering::fixture(), (None, TRACE), &by());
    let exit = renderer.event(Earcon::Exit, Rendering::fixture(), (None, TRACE), &by());
    let (earlier, exit) = (earlier.sound.expect("one"), exit.sound.expect("one"));
    let gain = f64::from(exit.cue().gain);
    assert!(gain < 0.9, "it is quieter than its file: {gain}");
    rig.speech.play(&earlier);
    rig.speech.await_events();
    rig.speech.play(&exit);
    assert!(rig.heard());

    let (closed, file) = channel();
    let closed: verbatim_audio::SoundClosed = Box::new(move |ending| {
        let _ = closed.send(ending.is_ok());
    });
    rig.speech.sound().stop(closed);
    assert_eq!(file.recv_timeout(BOUND), Ok(true));
    let mut read = hound::WavReader::open(&wav).expect("the file");
    let channels = usize::from(read.spec().channels);
    let played: Vec<f64> = match read.spec().sample_format {
        hound::SampleFormat::Float => read
            .samples::<f32>()
            .map(|sample| f64::from(sample.expect("a sample")))
            .collect(),
        hound::SampleFormat::Int => read
            .samples::<i16>()
            .map(|sample| f64::from(sample.expect("a sample")) / 32_768.0)
            .collect(),
    };
    let one: Vec<f64> = played.into_iter().step_by(channels).collect();
    let sounded = one.iter().filter(|sample| **sample != 0.0).count();
    assert!(sounded >= SOUND_FRAMES, "all of it was heard: {sounded}");
    let expected = f64::from(LOUD) / 32_768.0 * gain;
    let last = one.iter().rev().find(|sample| **sample != 0.0);
    let last = *last.expect("a sound");
    assert!((last - expected).abs() < 1e-3, "{last}, not {expected}");

    for _ in 0..2 {
        let frame = frames.recv_timeout(BOUND).expect("a frame");
        assert!(
            matches!(&frame, Frame::Sound { indication, .. } if indication == "exit"),
            "{frame:?}"
        );
    }
    let lines = lines(&memory);
    let sounds: Vec<_> = lines
        .iter()
        .map(|(what, item)| (what.as_str(), item["indication"].as_str()))
        .collect();
    assert_eq!(sounds, [("sound", Some("exit")); 2]);
}

/// What Core asks of the audio thread is carried out, and the answer about a device,
/// opened or not, is an item of Core's inbox by the request's number.
#[test]
fn what_is_asked_of_the_audio_thread_is_done_and_a_devices_answer_is_cores_item() {
    let mut rig = Rig::start(unrecorded(), None);
    let answered = |rig: &mut Rig| match rig.item() {
        Item::Posted(Posted::DeviceOpened { request, opened }) => (request.0.get(), opened),
        other => panic!("{other:?}"),
    };
    let (request, output) = (request(1), verbatim_model::OutputChoice::default());
    audio(&mut rig.speech, &ToAudio::OpenDevice { request, output });
    assert_eq!(answered(&mut rig), (1, true));
    for opened in [false, true] {
        rig.told
            .device_opened(verbatim_protocol::peer::fixtures::request(2), opened);
        assert_eq!(answered(&mut rig), (2, opened));
    }
    let awake = ToAudio::KeepAwake(verbatim_settings::AwakeSeconds::new(5));
    let ((), log) = verbatim_test_log::logged(|| audio(&mut rig.speech, &awake));
    assert!(log.is_empty(), "{log:?}");
}

/// What speech tells Core is an item of Core's inbox, and each start, ending, pause and
/// sound a frame of the control plane's, in order; what could not start, and a setting
/// refused, are the recording's alone.
#[test]
fn what_speech_tells_comes_to_cores_inbox_and_the_planes_frames() {
    let mut rig = Rig::start(unrecorded(), None);
    let (_client, frames) = subscribed(&rig.pipe);
    let (trace, at, utterance) = (trace(1), Time(5), CORES);
    let started = ToPlane::Started {
        utterance,
        trace,
        at,
    };
    rig.told.plane(started);
    let mark = FromSpeech::Answer(SpeechAnswer::Spoke(SpeechProgress::Mark {
        utterance: CallerUtteranceId::FIRST,
        mark: SpeechMark(3),
        reached: at,
    }));
    rig.told.core(by().send(mark.clone()));
    let item = rig.item();
    assert!(
        matches!(&item, Item::Speech(told) if *told == mark),
        "{item:?}"
    );
    let endings = [
        UtteranceEnding::Completed,
        UtteranceEnding::Cancelled,
        UtteranceEnding::Failed("why".to_owned()),
    ];
    for ending in endings.clone() {
        rig.told.plane(ToPlane::Ended {
            utterance,
            trace,
            ending,
            at,
        });
    }
    rig.told.plane(ToPlane::Unstarted(Unstarted {
        synthesizer: SynthId::new("espeak"),
        step: "launch".to_owned(),
        why: "why".to_owned(),
    }));
    rig.told.plane(ToPlane::SettingRefused {
        synthesizer: SynthId::new("espeak"),
        setting: SettingId::new("rate"),
        why: "why".to_owned(),
    });
    rig.told.sounded("start", ToldAt::now());
    rig.told.plane(ToPlane::Paused { paused: true, at });
    let next = || frames.recv_timeout(BOUND).expect("a frame");
    let frame = next();
    let is = matches!(frame, Frame::SpeechStarted { utterance, .. } if utterance == CORES);
    assert!(is, "{frame:?}");
    for ending in endings {
        assert_eq!(next(), Frame::SpeechEnded { utterance, ending });
    }
    let frame = next();
    let is = matches!(&frame, Frame::Sound { indication, .. } if indication == "start");
    assert!(is, "{frame:?}");
    let frame = next();
    let is = matches!(frame, Frame::SpeechPaused { paused: true, .. });
    assert!(is, "{frame:?}");
}
