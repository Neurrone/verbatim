//! Speech as Core's thread holds it, with speech's own thread, the mixer, the
//! control plane and, where a test asks for one, eSpeak NG's real host.

use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use serde_json::json;
use verbatim_config::{Indication, IndicationSetting, Presentation, Rendering, SoundSource, Theme};
use verbatim_control::client::Client;
use verbatim_control::plane::{Answer, Broadcast, ControlPlane, CoreStatus, Forwarded};
use verbatim_control::protocol::{Frame, LatencyRecord, ReplyPayload, Request};
use verbatim_core_shell_logic::speech;
use verbatim_live::core_shell::door::link::{RootPort, Woke};
use verbatim_model::synth::{RunningSynth, SettingId, SynthId, SynthRequest, Unstarted, Wanted};
use verbatim_model::{CallerUtteranceId, Earcon, KeySeq, SpeechMark, TraceId, UtteranceSegment};
use verbatim_protocol::cause::{Began, Cause, SeenKey};
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::speech::{FromSpeech, SpeechAnswer, SpeechAsk, SpeechProgress};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::{TestLines, by};
use verbatim_recording::recorder::{Recorder, unrecorded};
use verbatim_speech::reducer::{
    Control, Effect, HostNumber, Measured, Record, Say, SpeechReducer, ToHosts, ToPlane,
};
use verbatim_speech::{ActiveTheme, Handed, Renderer};
use verbatim_test_temp::TempFolder;
use verbatim_windows_calls::api::{At, Untaken};

use super::telling::Told;
use super::*;
use crate::shell::{CoreInbox, Item};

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

/// A recorder on the run's clock, by whose lines speech's thread steps.
fn memory() -> Memory {
    let core = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    let clock = Box::new(|| clock::ToldAt::now().micros());
    Memory::clocked(core, clock).expect("a recorder")
}

/// Core's inbox and a control plane of the test's own, and speech on them.
struct Rig {
    speech: Speech,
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
            let Forwarded::Status(reply) = forwarded else {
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
        let plane = ControlPlane::start_on(&pipe, unhooked, Box::new(status)).expect("the plane");
        let start = SpeechStart::new(&built, &PlayerConfig::default(), (Audio::Silent, record));
        let inboxes = Inboxes {
            core: &core,
            plane: &plane.inbox(),
        };
        let speech = Speech::start(start, inboxes).expect("speech");
        Self {
            speech,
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

/// What asks speech for the first of `synths` that can start.
pub(crate) fn asking(request: RequestNumber, synths: &[&str]) -> FromCore {
    let mut wanted = synths.iter().map(|synth| Wanted {
        synthesizer: SynthId::new(*synth),
        settings: Vec::new(),
    });
    FromCore::Asked(SpeechAsk::ApplySpeech {
        request,
        asked: SynthRequest {
            first: wanted.next().expect("a synthesizer"),
            fallbacks: wanted.collect(),
            whole: verbatim_config::Settings::default().speech.whole(),
        },
    })
}

/// Core's utterance `id` of `text`, on the trace 17 and measured from a key.
fn say(id: CallerUtteranceId, text: &str) -> FromCore {
    let words = vec![UtteranceSegment::text(text)];
    let handed = Handed::fixture(id, words, (KeySeq::new(1), trace(17)));
    let cause = Cause::new(trace(17), Began::Key(Time(5_000_000)), Time(5_000_100));
    let ran = (Time(5_000_100), Time(5_000_100));
    let unsaid =
        verbatim_core_rewrite::Unsaid::fixture(cause, ran, (0, 0, (0, 0, 0)), (0, 0), [0; 4]);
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

/// Each `speech` line in `memory`: what it says and its item.
pub(crate) fn lines(memory: &Memory) -> Vec<(String, serde_json::Value)> {
    let written = memory.written().expect("a log").into_iter();
    let speech = written.filter(|(kind, _)| *kind == "speech");
    speech
        .map(|(_, content)| {
            let mut line: serde_json::Value = serde_json::from_str(&content).expect("JSON");
            let what = line["what"].as_str().expect("what").to_owned();
            (what, line["item"].take())
        })
        .collect()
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

/// How loud a test's sound is, and how many frames it has, at the mixer's rate.
const LOUD: i16 = 24_000;
const SOUND_FRAMES: usize = 14_400;

/// The exit reported by a sound of `frames` frames at half its volume.
fn exits_by_sound(frames: usize) -> Renderer {
    let mut theme = Theme::new("sounded", "Sounded");
    theme.gain = 50;
    theme.indications.insert(
        Indication::Exit,
        IndicationSetting {
            report: Presentation::Sound,
            sound: Some(SoundSource::File("exit.wav".to_owned())),
            ..IndicationSetting::default()
        },
    );
    let mono = verbatim_audio::PcmFormat::mono(verbatim_audio::MIX.sample_rate);
    let sound = |_: &str| Some(verbatim_audio::Sound::from_pcm(mono, vec![LOUD; frames]));
    Renderer::new(ActiveTheme::new(theme, sound), None)
}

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
    let earlier = exits_by_sound(480).event(Earcon::Exit, TRACE, Rendering::fixture(), &by());
    let mut renderer = exits_by_sound(SOUND_FRAMES);
    // Its own number, which the earlier one has not.
    let _ = renderer.event(Earcon::Exit, TRACE, Rendering::fixture(), &by());
    let exit = renderer.event(Earcon::Exit, TRACE, Rendering::fixture(), &by());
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

/// An event's sound that the mixer refuses is told as a fault, by the number its
/// line has, and not as played, and is not waited for.
#[test]
#[expect(
    clippy::used_underscore_binding,
    reason = "the mixer is stopped under speech, as nothing else does"
)]
fn an_events_sound_the_mixer_refuses_is_told_and_not_waited_for() {
    let memory = memory();
    let mut rig = Rig::start(memory.recorder, None);
    let stopped = MixerBuilder::silent(&PlayerConfig::default())
        .start()
        .expect("a mixer");
    drop(std::mem::replace(&mut rig.speech._mixer, stopped));
    let sound = exits_by_sound(480)
        .event(Earcon::Exit, TRACE, Rendering::fixture(), &by())
        .sound;
    let sound = sound.expect("a sound");
    // Told of its end, though it is not waited for.
    let (told, ended) = channel();
    let tell = move |ended| told.send(ended).expect("the test waits");
    let quitting = ForSpeech::quitting(tell, &Carrier::of(memory.recorder));
    rig.speech.posts.send(quitting).expect("posted");
    rig.speech.leaving = Some(BTreeSet::new());
    rig.speech.play(&sound);
    assert!(!rig.speech.awaits_events(), "it is not waited for");
    assert_eq!(ended.recv_timeout(BOUND), Ok(sound.id()));
    let unplayed = json!({
        "utterance": sound.id(),
        "indication": "exit",
        "why": "the mixer has stopped",
    });
    assert_eq!(lines(&memory), [("unplayed".to_owned(), unplayed)]);
}

/// The audio device Core asks for is answered in its inbox: opened by the mixer, and
/// not opened at once where the mixer has stopped, so that no keep of the settings
/// dialog waits for ever.
#[test]
#[expect(
    clippy::used_underscore_binding,
    reason = "the mixer is stopped under speech, as nothing else does"
)]
fn each_device_asked_for_is_answered_once_the_mixer_stopped_or_not() {
    let mut rig = Rig::start(unrecorded(), None);
    let asks = |rig: &mut Rig, number| {
        let device = verbatim_model::OutputDevice::Chosen("one".to_owned());
        let request = request(number);
        rig.speech.audio(&ToAudio::OpenDevice { request, device });
    };
    let answered = |rig: &mut Rig| match rig.item() {
        Item::DeviceOpened { request, opened } => (request.0.get(), opened),
        other => panic!("{other:?}"),
    };
    asks(&mut rig, 1);
    assert_eq!(answered(&mut rig), (1, true));
    let stopped = MixerBuilder::silent(&PlayerConfig::default())
        .start()
        .expect("a mixer");
    drop(std::mem::replace(&mut rig.speech._mixer, stopped));
    let ((), log) = verbatim_test_log::logged(|| asks(&mut rig, 2));
    assert_eq!(log.len(), 1, "{log:?}");
    // The first answer that comes is this one's, so the other had no second.
    assert_eq!(answered(&mut rig), (2, false));
}

/// How long the device is kept awake is told to the mixer, and one that has stopped
/// leaves a warning, since the time holds from the next start.
#[test]
#[expect(
    clippy::used_underscore_binding,
    reason = "the mixer is stopped under speech, as nothing else does"
)]
fn an_awake_time_the_mixer_cannot_take_is_a_warning() {
    let mut rig = Rig::start(unrecorded(), None);
    let told = ToAudio::KeepAwake(verbatim_config::AwakeSeconds::new(5));
    let ((), log) = verbatim_test_log::logged(|| rig.speech.audio(&told));
    assert!(log.is_empty(), "{log:?}");
    let stopped = MixerBuilder::silent(&PlayerConfig::default())
        .start()
        .expect("a mixer");
    drop(std::mem::replace(&mut rig.speech._mixer, stopped));
    let ((), log) = verbatim_test_log::logged(|| rig.speech.audio(&told));
    let [warned] = &log[..] else {
        panic!("{log:?}");
    };
    assert!(warned.message.contains("at the next start"), "{warned:?}");
}

/// Has Core's exit say its words, and holds that it waits until they are heard to
/// their end: how many hosts `memory` says were started for it.
fn says_its_exit(memory: &Memory, rig: &mut Rig) -> usize {
    let words = Renderer::builtin()
        .event(Earcon::Exit, TRACE, Rendering::fixture(), &by())
        .words;
    let handed = words.expect("the exit's words");
    let measured = None;
    rig.speech.await_events();
    rig.speech
        .hand(FromCore::Say(Box::new(Say { handed, measured })), &by());
    assert!(rig.heard());
    let lines = lines(memory);
    let (what, last) = lines.last().expect("the end's line");
    assert_eq!(what, "end", "{lines:?}");
    assert_eq!(last["ending"], json!("Completed"), "{lines:?}");
    let hosts = lines.iter().filter(|(what, _)| what == "host_started");
    hosts.count()
}

/// An event's words are waited for until they have been heard.
#[test]
fn an_exit_waits_for_its_words_end() {
    let memory = memory();
    let mut rig = Rig::start(memory.recorder, None);
    rig.apply(&["espeak"]);
    assert_eq!(says_its_exit(&memory, &mut rig), 1);
}

/// Words said before their synthesizer's host is even launched, as with no exit
/// sound at a quit just after the start, are heard to their end.
#[test]
fn an_exits_words_wait_for_a_host_that_still_starts() {
    let memory = memory();
    let mut rig = Rig::start(memory.recorder, None);
    rig.speech.hand(asking(request(1), &["espeak"]), &by());
    assert_eq!(says_its_exit(&memory, &mut rig), 1);
}

/// An exit reported by nothing leaves nothing to wait for.
#[test]
fn an_exit_that_is_not_reported_is_not_waited_for() {
    let mut theme = Theme::new("silent", "Silent");
    let setting = IndicationSetting {
        report: Presentation::Off,
        ..IndicationSetting::default()
    };
    theme.indications.insert(Indication::Exit, setting);
    let theme = ActiveTheme::new(theme, |_| None);
    let exit = Renderer::new(theme, None).event(Earcon::Exit, TRACE, Rendering::fixture(), &by());
    assert!(exit.sound.is_none() && exit.words.is_none(), "{exit:?}");
    let mut rig = Rig::start(unrecorded(), None);
    rig.speech.await_events();
    assert!(!rig.speech.awaits_events());
}

/// Everything told of the plane, in order, as its `Debug` text.
#[derive(Default)]
struct Noted(Mutex<Vec<String>>);

impl Noted {
    fn note(&self, what: String) {
        self.0.lock().expect("unpoisoned").push(what);
    }
}

impl Told for Noted {
    fn core(&self, told: verbatim_recording::recorder::Stamped<Item>) {
        self.note(format!("core {:?}", told.item()));
    }
    fn hosts(&self, asked: ToHosts) {
        self.note(format!("hosts {asked:?}"));
    }
    fn broadcast(&self, broadcast: Broadcast) {
        self.note(format!("{:?}", broadcast.frame()));
    }
    fn latency(&self, _: LatencyRecord) {
        self.note("latency".to_owned());
    }
    fn synthesizer(&self, id: String) {
        self.note(format!("synthesizer {id}"));
    }
}

/// What tells beyond speech's thread, as its shell does, and does nothing else.
struct Telling<'a>(&'a Lines, &'a dyn Told);

impl speech::Outside for Telling<'_> {
    type Parts = crate::shell::Live;

    fn observe(
        &mut self,
        line: impl FnOnce() -> Result<verbatim_recording::line::Recorded, serde_json::Error>,
    ) {
        self.0.observe(line);
    }
    fn core(&mut self, told: verbatim_recording::recorder::Stamped<Item>) {
        self.1.core(told);
    }
    fn plane(&mut self, told: ToPlane) {
        telling::plane(told, self.1);
    }
    fn host(&mut self, _: HostNumber, _: &verbatim_speech::hosting::ToHost) {}
    fn read_on(&mut self, _: HostNumber) {}
    fn hosts(&mut self, _: ToHosts) {}
    fn lane(&mut self, _: Record) {}
    fn control(&mut self, _: Control) {}
    fn ended(&mut self, _: UtteranceId) {}
    fn stepped(&mut self) {}
}

fn tell(lines: &Lines, effect: Effect, to: &dyn Told) {
    speech::carry_out(&mut Telling(lines, to), effect, &by());
}

/// An utterance's start, a mark, its end with how, and a pause are each a debug
/// line, so that a run that is not recorded can be followed by its log.
#[test]
fn what_speech_tells_is_logged() {
    let lines = Lines(Carrier::of(unrecorded()));
    let told = Noted::default();
    let (trace, at) = (trace(1), Time(5));
    let utterance = CORES;
    let ending = UtteranceEnding::Failed("why".to_owned());
    let ((), logged) = verbatim_test_log::logged(|| {
        tell(
            &lines,
            Effect::Plane(ToPlane::Started {
                utterance,
                trace,
                at,
            }),
            &told,
        );
        let mark = FromSpeech::Answer(SpeechAnswer::Spoke(SpeechProgress::Mark {
            utterance: CallerUtteranceId::FIRST,
            mark: SpeechMark(3),
            reached: at,
        }));
        tell(&lines, Effect::Core(mark), &told);
        tell(
            &lines,
            Effect::Plane(ToPlane::Ended {
                utterance,
                trace,
                ending,
                at,
            }),
            &told,
        );
        tell(
            &lines,
            Effect::Plane(ToPlane::Paused { paused: true, at }),
            &told,
        );
    });
    let said: Vec<String> = logged
        .iter()
        .map(|line| format!("{:?} {} {:?}", line.kind, line.message, line.fields))
        .collect();
    let expected = [
        r#"Debug an utterance's audio started [("utterance", "u1")]"#,
        r#"Debug a mark was reached [("utterance", "u1"), ("mark", "3")]"#,
        r#"Debug an utterance ended [("utterance", "u1"), ("ending", "Failed(\"why\")")]"#,
        r#"Debug speech was paused or resumed [("paused", "true")]"#,
    ];
    assert_eq!(said, expected);
    let traces: Vec<_> = logged.iter().map(|line| line.trace).collect();
    assert_eq!(traces, [Some(trace), None, Some(trace), None]);
}

/// Each start, mark and ending of an utterance, a sound and each fault is
/// written as a `speech` line while the process records.
#[test]
fn what_speech_tells_is_written_as_speech_lines() {
    let memory = memory();
    let lines = Lines(Carrier::of(memory.recorder));
    let told = Noted::default();
    let (trace, at) = (trace(1), Time(5));
    let utterance = CORES;
    tell(
        &lines,
        Effect::Plane(ToPlane::Started {
            utterance,
            trace,
            at,
        }),
        &told,
    );
    let mark = FromSpeech::Answer(SpeechAnswer::Spoke(SpeechProgress::Mark {
        utterance: CallerUtteranceId::FIRST,
        mark: SpeechMark(3),
        reached: at,
    }));
    tell(&lines, Effect::Core(mark), &told);
    for ending in [
        UtteranceEnding::Completed,
        UtteranceEnding::Cancelled,
        UtteranceEnding::Failed("why".to_owned()),
    ] {
        tell(
            &lines,
            Effect::Plane(ToPlane::Ended {
                utterance,
                trace,
                ending,
                at,
            }),
            &told,
        );
    }
    lines.sound("start", clock::ToldAt::now(), &told);
    lines.unplayed(utterance, "exit", "why");
    tell(
        &lines,
        Effect::Plane(ToPlane::Unstarted(Unstarted {
            synthesizer: SynthId::new("espeak"),
            step: "launch".to_owned(),
            why: "why".to_owned(),
        })),
        &told,
    );
    tell(
        &lines,
        Effect::Plane(ToPlane::SettingRefused {
            synthesizer: SynthId::new("espeak"),
            setting: SettingId::new("rate"),
            why: "why".to_owned(),
        }),
        &told,
    );
    let mut written = self::lines(&memory);
    // The one stamped as it is told.
    let sounded = &mut written[5].1["at"];
    assert!(sounded.as_u64().is_some_and(|at| at > 0), "{sounded}");
    *sounded = json!(0);
    let expected = [
        ("start", json!({"utterance": 1, "at": 5})),
        ("mark", json!({"utterance": 1, "mark": 3, "at": 5})),
        (
            "end",
            json!({"utterance": 1, "ending": "Completed", "at": 5}),
        ),
        (
            "cut",
            json!({"utterance": 1, "ending": "Cancelled", "at": 5}),
        ),
        (
            "failed",
            json!({"utterance": 1, "ending": {"Failed": "why"}, "at": 5}),
        ),
        ("sound", json!({"indication": "start", "at": 0})),
        (
            "unplayed",
            json!({"utterance": 1, "indication": "exit", "why": "why"}),
        ),
        (
            "unstarted",
            json!({"synthesizer": "espeak", "step": "launch", "why": "why"}),
        ),
        (
            "setting_refused",
            json!({"synthesizer": "espeak", "setting": "rate", "why": "why"}),
        ),
    ];
    assert_eq!(
        written,
        expected.map(|(what, item)| (what.to_owned(), item))
    );
    let told = told.0.into_inner().expect("unpoisoned");
    let kinds = told
        .iter()
        .map(|told| told.split([' ', '{']).next().unwrap());
    let kinds: Vec<_> = kinds.collect();
    let ends = ["SpeechEnded"; 3];
    assert_eq!(kinds[..2], ["SpeechStarted", "core"]);
    assert_eq!(kinds[2..5], ends);
    assert_eq!(kinds[5..], ["Sound"]);
}

/// An input taken once the reducer's timer was due writes when that was, and one
/// taken before it, or the timer itself, writes nothing.
#[test]
fn an_input_taken_after_the_timer_was_due_says_so() {
    let host = HostNumber(1);
    let late = |after: Option<i64>| {
        let memory = memory();
        let by = Carrier::<carrier::Inbox>::of(memory.recorder);
        let (observed, told) = (Lines(Carrier::of(memory.recorder)), Noted::default());
        let mut shell = Telling(&observed, &told);
        let mut reducer = SpeechReducer::new();
        let asked = Untaken::items([by.send(ToSpeech::Core(asking(request(1), &["espeak"])))]);
        let Ok(()) = speech::turn(&mut reducer, &mut shell, &mut At(1), asked);
        let due = reducer.wake().expect("a launch is waited for").0;
        let (at, woken) = match after {
            Some(after) => (
                due.saturating_add_signed(after),
                Untaken::items([by.send(ToSpeech::Launched(host))]),
            ),
            None => (due, Untaken::due(due)),
        };
        let Ok(()) = speech::turn(&mut reducer, &mut shell, &mut At(at), woken);
        let mut written = lines(&memory);
        written.retain(|(what, _)| what == speech::OVERDUE);
        (written, due)
    };
    for after in [0, 1] {
        let (written, due) = late(Some(after));
        let expected = [("overdue".to_owned(), json!({"due": due}))];
        assert_eq!(written, expected, "{after}");
    }
    for in_time in [Some(-1), None] {
        assert_eq!(late(in_time).0, [], "{in_time:?}");
    }
}

/// What speech's thread tells reaches Core's inbox as the item Core's reducer
/// takes, in order, and what it asks of a host Core's thread.
#[test]
fn what_speech_tells_core_is_an_item_of_its_inbox() {
    let mut rig = Rig::start(unrecorded(), None);
    let running = RunningSynth {
        synthesizer: SynthId::new("espeak"),
        settings: Vec::new(),
        values: Vec::new(),
    };
    let utterance = CallerUtteranceId::FIRST;
    let told = &rig.speech.told;
    let core = |what| tell(&rig.speech.lines, Effect::Core(what), told);
    let spoke = |progress| core(FromSpeech::Answer(SpeechAnswer::Spoke(progress)));
    spoke(SpeechProgress::Mark {
        utterance,
        mark: SpeechMark(3),
        reached: Time(5),
    });
    spoke(SpeechProgress::Ended { utterance });
    core(FromSpeech::Answer(SpeechAnswer::SpeechApplied {
        request: request(1),
        running,
    }));
    core(FromSpeech::NoSpeech(Vec::new()));
    told.hosts(ToHosts::ClosePipe(HostNumber(7)));
    let mut items = Vec::new();
    for _ in 0..5 {
        items.push(match rig.next() {
            ToCore::Item(item) => format!("{:?}", item.item()),
            ToCore::Host(item) => format!("{item:?}"),
            other @ (ToCore::Arrived(_)
            | ToCore::Hooked(_)
            | ToCore::EventEnded(_)
            | ToCore::KeyRecords
            | ToCore::IoFailed(_)
            | ToCore::PlaneFailed(_)) => {
                panic!("{other:?}")
            }
        });
    }
    let expected = [
        "Speech(Answer(Spoke(Mark { utterance: CallerUtteranceId(1), mark: SpeechMark(3), reached: Time(5) })))",
        "Speech(Answer(Spoke(Ended { utterance: CallerUtteranceId(1) })))",
        "Speech(Answer(SpeechApplied { request: RequestNumber(1), running: RunningSynth { synthesizer: SynthId(\"espeak\"), settings: [], values: [] } }))",
        "Speech(NoSpeech([]))",
        "HostItem(Asked(ClosePipe(HostNumber(7))))",
    ];
    assert_eq!(items, expected);
}
