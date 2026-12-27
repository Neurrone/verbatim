//! Speech's thread, Core's hold on the hosts and the mixer, run together as
//! Core runs them, with real hosts over real pipes: eSpeak NG's, and this
//! binary as a stand-in whose synthesizer dies or hangs where it is told to.
//! Every wait is for evidence, and `BOUND` only bounds a hang.

// These tests make the named events by which a stand-in is told when to die.
// Test code may panic, index, cast and compute freely.
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm
)]

use std::num::{NonZeroU32, NonZeroU64};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use verbatim_audio::{
    AudioDevice, AudioError, AudioSettings, AudioTap, MIX, Mixer, MixerBuilder, PcmFormat,
    SilentDevice, SilentWake, SoundEnded, SoundListener, Until,
};
use verbatim_control::plane::Broadcast;
use verbatim_control::protocol::LatencyRecord;
use verbatim_core_rewrite::SpeechProgress;
use verbatim_core_shell::shell::Item;
use verbatim_core_shell::speech::children::{HostChildren, HostInbox, HostItem};
use verbatim_core_shell::speech::reducing::{self, ForSpeech};
use verbatim_core_shell::speech::telling::Told;
use verbatim_model::synth::{SynthRequest, Wanted};
use verbatim_model::{
    KeySeq, Origin, OutputDevice, TraceId, UtteranceEnding, UtteranceId, UtteranceSegment,
};
use verbatim_process::event::{Event, wait_any};
use verbatim_process::port_queue::Poster;
use verbatim_protocol::peer::RequestNumber;
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::{Carrier, Stamped, carrier};
use verbatim_scenario_replay::speech::replay_alone;
use verbatim_speech::reducer::{HostNumber, Say, SpeechReducer, ToHosts, ToSpeech};
use verbatim_speech::{
    Renderer, SettingDescriptor, SettingId, SettingValue, SpeechSequence, SynthDriver, SynthError,
    SynthId, SynthSink,
};
use verbatim_synth_host::{parse_args, serve};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::core::HSTRING;

const TRACE: TraceId = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);

/// The longest a test waits for what it expects: longer than a host is given
/// before it is judged hung.
const BOUND: Duration = Duration::from_secs(20);

/// The audio device is kept awake as by default.
const SETTINGS: AudioSettings = AudioSettings {
    output: OutputDevice::Default,
    awake: Duration::from_secs(30),
    noise: None,
};

/// A named manual-reset event, which the stand-in and its test share.
struct Signal(HANDLE);

// SAFETY: an event's handle may be used from any thread.
unsafe impl Send for Signal {}
// SAFETY: as above.
unsafe impl Sync for Signal {}

impl Signal {
    fn of(synth: &str) -> Self {
        let name = HSTRING::from(format!("verbatim-test-speaking-{synth}"));
        // SAFETY: a new or shared named event, closed in `drop`.
        Self(unsafe { CreateEventW(None, true, false, &name) }.expect("an event"))
    }

    fn set(&self) {
        // SAFETY: the event this owns.
        unsafe { SetEvent(self.0) }.expect("the event is set");
    }

    fn is_set(&self) -> bool {
        // SAFETY: the event this owns.
        unsafe { WaitForSingleObject(self.0, 0) }.0 == 0
    }

    fn wait(&self) {
        // SAFETY: the event this owns.
        unsafe { WaitForSingleObject(self.0, INFINITE) };
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        // SAFETY: the event this owns, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn hang() {
    let never = Event::new().expect("an event");
    let _ = wait_any(&[&never], None);
}

/// The stand-in's synthesizer: each word is 100 ms of sound, but for the first
/// of what tells it to do something else.
struct Scripted(Arc<Signal>);

impl SynthDriver for Scripted {
    fn id(&self) -> SynthId {
        SynthId::new("scripted")
    }

    fn supported_settings(&self) -> Vec<SettingDescriptor> {
        Vec::new()
    }

    fn setting(&self, _: &SettingId) -> Option<SettingValue> {
        None
    }

    fn set_setting(&mut self, id: &SettingId, _: SettingValue) -> Result<(), SynthError> {
        Err(SynthError::Setting(format!("no setting {id}")))
    }

    fn speak(
        &mut self,
        sequence: &SpeechSequence,
        sink: &mut dyn SynthSink,
    ) -> Result<(), SynthError> {
        let text = sequence.text();
        let format = PcmFormat::mono(NonZeroU32::new(22_050).unwrap());
        let mut words = text.split_whitespace();
        for word in words.by_ref() {
            match word {
                "crash-once" if !self.0.is_set() => {
                    self.0.set();
                    std::process::exit(3);
                }
                "hang-once" if !self.0.is_set() => {
                    self.0.set();
                    hang();
                }
                // Three seconds, more than one read of its pipe holds.
                "drone" if sink.push_pcm(format, &vec![1_000; 66_150]).is_break() => break,
                "crash-when-idle" => {
                    let told = Arc::clone(&self.0);
                    std::thread::spawn(move || {
                        told.wait();
                        std::process::exit(4);
                    });
                }
                _ => {}
            }
            if sink.push_pcm(format, &[1_000; 2_205]).is_break() {
                break;
            }
        }
        Ok(())
    }
}

fn stand_in(args: &[String]) -> ExitCode {
    let (pipe_in, pipe_out, synth) = parse_args(args).expect("the host's command line");
    // SAFETY: the values of the pipe ends made for this process, which
    // inherited them and uses them nowhere else.
    let (commands, replies) =
        unsafe { verbatim_process::inherited_pipe_handles(pipe_in, pipe_out) }
            .expect("the inherited pipes");
    serve(commands, replies, |_| {
        if synth.starts_with("dies") {
            std::process::exit(2);
        }
        if synth.starts_with("hangs") {
            hang();
        }
        Ok(Box::new(Scripted(Arc::new(Signal::of(&synth)))))
    })
}

/// A device that opens, and plays on, only while `there`.
struct Unplugged {
    device: SilentDevice,
    there: Arc<AtomicBool>,
}

impl AudioDevice for Unplugged {
    fn open(&mut self) -> Result<NonZeroU32, AudioError> {
        if self.there.load(Ordering::SeqCst) {
            self.device.open()
        } else {
            Err(AudioError::Device("no device".to_owned()))
        }
    }

    fn queued_frames(&mut self) -> Result<u32, AudioError> {
        if self.there.load(Ordering::SeqCst) {
            self.device.queued_frames()
        } else {
            Err(AudioError::Device("the device left".to_owned()))
        }
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        self.device.write(samples)
    }

    fn start(&mut self) -> Result<(), AudioError> {
        self.device.start()
    }

    fn stop(&mut self) {
        self.device.stop();
    }

    fn wait(&mut self, until: Until, timeout: Duration) -> Result<(), AudioError> {
        self.device.wait(until, timeout)
    }
}

/// A mixer on a device that is there while the flag beside it says so.
fn unplugged(is_there: bool) -> (MixerBuilder, Arc<AtomicBool>) {
    let there = Arc::new(AtomicBool::new(is_there));
    let (wake, at) = (SilentWake::default(), Arc::clone(&there));
    let mixer = MixerBuilder::new(Box::new(wake.clone()), MIX, SETTINGS, move |_| {
        Box::new(Unplugged {
            device: SilentDevice::waking(wake),
            there: at,
        })
    });
    (mixer, there)
}

/// Tells how many frames that sound each piece of what plays has.
struct Sounding(Sender<u32>);

impl AudioTap for Sounding {
    fn played(&mut self, samples: &[f32]) {
        let channels = usize::from(MIX.channels.get());
        let frames = samples.chunks(channels);
        let sound = frames.filter(|frame| frame.iter().any(|sample| *sample != 0.0));
        let sound = u32::try_from(sound.count()).expect("a few frames");
        let _ = self.0.send(sound);
    }
}

/// What speech told, in order.
#[derive(Debug, PartialEq)]
enum Heard {
    Applied(SynthId),
    /// How many were tried, and whether each could not be launched.
    NoSpeech(usize, bool),
    Ended(UtteranceId),
    Launch,
    Started(UtteranceId),
    How(UtteranceId, UtteranceEnding),
    Paused(bool),
}

/// The end of the utterance `id` where no device could play it.
fn no_device(id: u64) -> Heard {
    let why = "there is no audio device".to_owned();
    Heard::How(UtteranceId(id), UtteranceEnding::Failed(why))
}

struct Teller {
    heard: Sender<Heard>,
    hosts: Sender<HostItem>,
}

impl Told for Teller {
    fn core(&self, told: Stamped<Item>) {
        let _ = self.heard.send(match told.item() {
            Item::SpeechApplied { running, .. } => Heard::Applied(running.synthesizer.clone()),
            Item::NoSpeech(tried) => Heard::NoSpeech(
                tried.len(),
                tried.iter().all(|one| one.why.starts_with("launch ")),
            ),
            Item::Spoke(SpeechProgress::Ended { utterance }) => Heard::Ended(*utterance),
            Item::Spoke(SpeechProgress::Mark { .. }) => return,
            other => panic!("speech told Core {other:?}"),
        });
    }

    fn hosts(&self, asked: ToHosts) {
        if matches!(asked, ToHosts::Launch { .. }) {
            let _ = self.heard.send(Heard::Launch);
        }
        let _ = self.hosts.send(HostItem::asked(asked));
    }

    fn broadcast(&self, broadcast: Broadcast) {
        let shown = format!("{broadcast:?}");
        for id in (1..=9).map(UtteranceId) {
            for ending in [UtteranceEnding::Completed, UtteranceEnding::Cancelled] {
                if shown == format!("{:?}", Broadcast::speech_ended(id, ending.clone())) {
                    let _ = self.heard.send(Heard::How(id, ending));
                }
            }
            let failed = UtteranceEnding::Failed(String::new());
            let failed = format!("{:?}", Broadcast::speech_ended(id, failed));
            let (before, _) = failed.split_once("\"\"").expect("a why");
            let why = shown
                .strip_prefix(before)
                .and_then(|why| why.split('"').nth(1));
            if let Some(why) = why {
                let ending = UtteranceEnding::Failed(why.to_owned());
                let _ = self.heard.send(Heard::How(id, ending));
            }
            if shown.contains("SpeechStarted") && shown.contains(&format!("UtteranceId({})", id.0))
            {
                let _ = self.heard.send(Heard::Started(id));
            }
        }
        if shown.contains("SpeechPaused") {
            let _ = self
                .heard
                .send(Heard::Paused(shown.contains("paused: true")));
        }
    }

    fn latency(&self, _: LatencyRecord) {}

    fn synthesizer(&self, _: String) {}
}

/// Speech as Core runs it. Core's thread is one that takes the hosts' items
/// alone.
struct Rig {
    speech: Poster<ForSpeech>,
    sounds: SoundListener,
    heard: Receiver<Heard>,
    /// Everything taken from `heard`.
    all: Vec<Heard>,
    renderer: Renderer,
    memory: Memory,
    /// What makes the reducer of the run, and of its replay.
    reducer: fn() -> SpeechReducer,
    _mixer: Mixer,
}

impl Rig {
    fn new() -> Self {
        let test = std::env::current_exe().expect("the test's own path");
        Self::with(test, MixerBuilder::silent(SETTINGS))
    }

    fn with(exe: PathBuf, mixer: MixerBuilder) -> Self {
        Self::of(exe, mixer, SpeechReducer::new)
    }

    fn of(exe: PathBuf, mut mixer: MixerBuilder, reducer: fn() -> SpeechReducer) -> Self {
        let memory = memory();
        let recorder = memory.recorder;
        let (speech, queue) = reducing::port().expect("a port");
        let (parts, sounds) = reducing::listeners(&speech, recorder);
        let lane = mixer.parts(parts);
        let (hosts, items) = channel();
        let inbox: HostInbox = {
            let hosts = hosts.clone();
            Arc::new(move |item| drop(hosts.send(item)))
        };
        let children = speech.clone();
        std::thread::spawn(move || {
            let mut children = HostChildren::new(exe, inbox, children, recorder);
            while let Ok(item) = items.recv() {
                children.take(item);
            }
        });
        let (tell, heard) = channel();
        let told = Teller { heard: tell, hosts };
        reducing::start(queue, lane, Box::new(told), recorder, reducer).expect("speech's thread");
        Self {
            speech,
            sounds,
            heard,
            all: Vec::new(),
            renderer: Renderer::builtin(),
            memory,
            reducer,
            _mixer: mixer.start().expect("the mixer"),
        }
    }

    /// What this run's threads post by.
    fn by(&self) -> Carrier<carrier::Inbox> {
        Carrier::of(self.memory.recorder)
    }

    fn post(&self, item: ToSpeech) {
        self.speech
            .send(ForSpeech::outside(item, &self.by()))
            .expect("posted");
    }

    /// Has the first of `synths` that can start run, and waits for it.
    fn apply(&mut self, synths: &[&str]) {
        self.post(ToSpeech::ApplySpeech {
            request: RequestNumber(NonZeroU64::MIN),
            asked: starting(synths),
        });
        let last = SynthId::new(*synths.last().expect("a synthesizer"));
        self.until(&Heard::Applied(last));
    }

    fn say(&self, id: u64, text: &str, key: u64) {
        let handed = self.renderer.say(
            UtteranceId(id).caller().expect("an id of Core's"),
            vec![UtteranceSegment::text(text)],
            verbatim_config::SpellingConfig::default(),
            (KeySeq::new(key), TRACE),
            None,
        );
        let handed = handed.expect("it has words");
        self.post(ToSpeech::Say(Box::new(Say {
            handed,
            measured: None,
        })));
    }

    /// Waits until speech tells `wanted`.
    fn until(&mut self, wanted: &Heard) {
        let deadline = Instant::now() + BOUND;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.heard.recv_timeout(left) {
                Ok(heard) => {
                    let found = heard == *wanted;
                    self.all.push(heard);
                    if found {
                        return;
                    }
                }
                Err(error) => panic!("no {wanted:?}: {error}, after {:?}", self.all),
            }
        }
    }

    /// Whether a line of this run's recording holds `text`.
    fn wrote(&self, text: &str) -> bool {
        let lines = self.memory.written().expect("the lines read back");
        lines.iter().any(|(_, line)| line.contains(text))
    }

    fn count(&self, wanted: &Heard) -> usize {
        self.all.iter().filter(|heard| *heard == wanted).count()
    }

    /// Waits for `id` to be heard to its end.
    fn completed(&mut self, id: u64) {
        self.until(&Heard::Ended(UtteranceId(id)));
        let how = Heard::How(UtteranceId(id), UtteranceEnding::Completed);
        assert_eq!(self.count(&how), 1, "{:?}", self.all);
    }
}

/// Every run's recording replays to all that speech's thread did in it.
impl Drop for Rig {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let log = self.memory.log().expect("the recording loads");
            let judge = replay_alone(log, None, self.reducer)
                .expect("speech ran")
                .judge;
            assert!(
                judge.misses.is_empty() && judge.departures.is_empty(),
                "{judge:#?}"
            );
        }
    }
}

/// A recorder on the run's clock, by whose lines speech's thread steps.
fn memory() -> Memory {
    let core = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    let clock = Box::new(verbatim_process::clock::now_us);
    Memory::clocked(core, clock).expect("a recorder")
}

/// All Core wants: the first of `synths` that can start.
fn starting(synths: &[&str]) -> SynthRequest {
    let mut synths = synths.iter().map(|synth| wanted(synth));
    SynthRequest {
        first: synths.next().expect("a synthesizer"),
        fallbacks: synths.collect(),
        trim_leading_silence: true,
    }
}

fn wanted(synth: &str) -> Wanted {
    Wanted {
        synthesizer: SynthId::new(synth),
        settings: Vec::new(),
    }
}

/// A synthesizer of the stand-in's of its own, whose name begins with `what`.
fn synth(what: &str) -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{what}-{}-{next}", std::process::id())
}

fn espeak_ngs_host_speaks_what_is_said_to_its_end() {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_verbatim-synth-host"));
    let mut rig = Rig::with(exe, MixerBuilder::silent(SETTINGS));
    rig.apply(&["espeak"]);
    rig.say(1, "one two", 1);
    rig.completed(1);
    assert_eq!(rig.count(&Heard::Started(UtteranceId(1))), 1);
}

fn onecores_host_speaks_what_is_said_to_its_end() {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_verbatim-synth-host"));
    let mut rig = Rig::with(exe, MixerBuilder::silent(SETTINGS));
    rig.apply(&["onecore"]);
    rig.say(1, "one two", 1);
    rig.completed(1);
    assert_eq!(rig.count(&Heard::Started(UtteranceId(1))), 1);
}

fn espeak_ngs_rate_raised_as_it_runs_shortens_the_same_words() {
    assert_a_raised_rate_shortens_words("espeak");
}

fn onecores_rate_raised_as_it_runs_shortens_the_same_words() {
    assert_a_raised_rate_shortens_words("onecore");
}

/// The same words before and after the rate goes from its middle to its
/// highest while `synth` runs, asked just ahead of the second, by one host.
fn assert_a_raised_rate_shortens_words(synth: &str) {
    const WORDS: &str = "one two three four five six seven eight";
    let (sounds, sounded) = channel();
    let mut mixer = MixerBuilder::silent(SETTINGS);
    mixer.tap(Box::new(Sounding(sounds)));
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_verbatim-synth-host"));
    let mut rig = Rig::with(exe, mixer);
    rig.apply(&[synth]);
    rig.say(1, WORDS, 1);
    rig.completed(1);
    let before: u32 = sounded.try_iter().sum();
    let rate = (SettingId::new("rate"), SettingValue::Number(100));
    rig.post(ToSpeech::ApplySpeech {
        request: RequestNumber(NonZeroU64::new(2).expect("a number")),
        asked: SynthRequest {
            first: Wanted {
                settings: vec![rate],
                ..wanted(synth)
            },
            ..starting(&[synth])
        },
    });
    rig.say(2, WORDS, 1);
    rig.until(&Heard::Applied(SynthId::new(synth)));
    rig.completed(2);
    let after: u32 = sounded.try_iter().sum();
    assert!(
        after > 0 && after < before / 4 * 3,
        "{before} frames, then {after}"
    );
    assert_eq!(rig.count(&Heard::Launch), 1);
}

/// Each is heard in turn, by a host of its own.
fn a_switch_to_onecore_and_back_is_heard_each_time() {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_verbatim-synth-host"));
    let mut rig = Rig::with(exe, MixerBuilder::silent(SETTINGS));
    let turns = [
        ["espeak", "onecore"],
        ["onecore", "espeak"],
        ["espeak", "onecore"],
    ];
    for (id, synths) in (1..).zip(turns) {
        rig.post(ToSpeech::ApplySpeech {
            request: RequestNumber(NonZeroU64::new(id).expect("a number")),
            asked: starting(&synths),
        });
        // Said before the new one runs, it waits for that.
        rig.say(id, "one two", 1);
        rig.until(&Heard::Applied(SynthId::new(synths[0])));
        rig.completed(id);
    }
    assert_eq!(rig.count(&Heard::Launch), 3);
}

/// The first dies as it starts and the second hangs: the third speaks what
/// waited.
fn a_host_that_dies_or_hangs_as_it_starts_is_given_up_for_the_next() {
    let mut rig = Rig::new();
    rig.say(1, "waited", 1);
    let (dies, hangs, good) = (synth("dies"), synth("hangs"), synth("good"));
    rig.apply(&[&dies, &hangs, &good]);
    rig.completed(1);
    assert_eq!(rig.count(&Heard::Launch), 3);
}

fn no_host_launched_is_no_speech() {
    let exe = PathBuf::from("no-such-host.exe");
    let mut rig = Rig::with(exe, MixerBuilder::silent(SETTINGS));
    rig.post(ToSpeech::ApplySpeech {
        request: RequestNumber(NonZeroU64::MIN),
        asked: starting(&["one", "two"]),
    });
    rig.until(&Heard::NoSpeech(2, true));
    assert!(rig.wrote("LaunchFailed"));
}

/// A crash is known by the pipe's end, not by the time a hang takes.
fn assert_found_by_its_pipe(asked: Instant) {
    let took = asked.elapsed();
    assert!(took < Duration::from_secs(9), "found only after {took:?}");
}

/// Its utterance is said again by a new host, and ends once.
fn a_host_that_crashes_as_it_speaks_is_started_again() {
    let mut rig = Rig::new();
    let good = synth("good");
    // Held here, so that the second host finds what the first set.
    let _crashed = Signal::of(&good);
    rig.apply(&[&good]);
    let asked = Instant::now();
    rig.say(1, "one crash-once two", 1);
    rig.say(2, "after", 1);
    rig.completed(1);
    rig.completed(2);
    assert_eq!(rig.count(&Heard::Launch), 2);
    assert_eq!(rig.count(&Heard::Ended(UtteranceId(1))), 1);
    assert_found_by_its_pipe(asked);
}

fn a_host_that_crashes_while_idle_is_started_again_for_what_is_said_next() {
    let mut rig = Rig::new();
    let good = synth("good");
    let told = Signal::of(&good);
    rig.apply(&[&good]);
    rig.say(1, "crash-when-idle", 1);
    rig.completed(1);
    assert_eq!(rig.count(&Heard::Launch), 1);
    let asked = Instant::now();
    told.set();
    rig.say(2, "after", 1);
    rig.completed(2);
    // One that had not exited yet as it was asked is lost there instead.
    rig.say(3, "later", 1);
    rig.completed(3);
    assert_eq!(rig.count(&Heard::Launch), 2);
    assert_found_by_its_pipe(asked);
}

/// A cut's `Cancel`, and the `Speak` sent right behind it, which waits in the
/// pipe since a hung host reads nothing, do not put off its end: a new host
/// says what it never took. The host is judged hung after a second here, not
/// the product's ten.
fn a_host_hung_as_its_speech_is_cut_is_ended_and_the_next_words_are_heard() {
    let test = std::env::current_exe().expect("the test's own path");
    let mut rig = Rig::of(test, MixerBuilder::silent(SETTINGS), || {
        SpeechReducer::judging_hung_after(Duration::from_secs(1))
    });
    let good = synth("good");
    let hung = Signal::of(&good);
    rig.apply(&[&good]);
    rig.say(1, "hang-once one", 1);
    hung.wait();
    rig.post(ToSpeech::KeyPressed(KeySeq::new(2)));
    rig.say(2, "next", 2);
    rig.completed(2);
    let cut = Heard::How(UtteranceId(1), UtteranceEnding::Cancelled);
    assert_eq!(rig.count(&cut), 1, "{:?}", rig.all);
    assert_eq!(rig.count(&Heard::Launch), 2);
}

/// The recording has a host's launch, and its end with its code and why.
fn a_hosts_life_is_recorded_from_its_launch_to_its_exit() {
    let memory = memory();
    let (inbox, items) = channel();
    let inbox: HostInbox = Arc::new(move |item| drop(inbox.send(item)));
    let (speech, _queue) = reducing::port().expect("a port");
    let exe = std::env::current_exe().expect("the test's own path");
    let mut children = HostChildren::new(exe, inbox, speech, memory.recorder);
    let host = HostNumber(1);
    let synthesizer = SynthId::new(synth("dies"));
    children.take(HostItem::asked(ToHosts::Launch {
        host,
        synthesizer: synthesizer.clone(),
    }));
    children.take(items.recv_timeout(BOUND).expect("its launch"));
    children.take(HostItem::asked(ToHosts::ClosePipe(host)));
    children.take(items.recv_timeout(BOUND).expect("its exit"));

    let lines = memory.written().expect("the lines read back");
    let mut spans = Vec::new();
    for (_, line) in lines {
        let line: serde_json::Value = serde_json::from_str(&line).expect("JSON");
        if let Some(what @ ("host_started" | "host_ended")) = line["what"].as_str() {
            spans.push((what.to_owned(), line["item"].clone()));
        }
    }
    let pid = spans.first().expect("its launch").1["pid"].clone();
    assert!(pid.is_u64(), "{spans:?}");
    let started = serde_json::json!({"synth": synthesizer, "pid": pid, "host": host});
    let ended = serde_json::json!({
        "synth": synthesizer, "pid": pid, "host": host, "code": 2, "why": "its pipe was closed",
    });
    let life = |what: &str, item| (what.to_owned(), item);
    assert_eq!(
        spans,
        [life("host_started", started), life("host_ended", ended)]
    );
}

fn speech_with_no_device_ends_and_what_is_said_once_one_is_there_is_heard() {
    let (mixer, there) = unplugged(false);
    let test = std::env::current_exe().expect("the test's own path");
    let mut rig = Rig::with(test, mixer);
    rig.apply(&[&synth("good")]);
    rig.say(1, "lost", 1);
    rig.say(2, "lost too", 1);
    rig.until(&Heard::Ended(UtteranceId(1)));
    rig.until(&Heard::Ended(UtteranceId(2)));
    for id in [1, 2] {
        assert_eq!(rig.count(&no_device(id)), 1, "{:?}", rig.all);
    }
    there.store(true, Ordering::SeqCst);
    rig.say(3, "heard", 1);
    rig.completed(3);
}

/// The device leaves in the midst of a long text and cannot be opened again: what
/// was handed to it and what waited behind end, unheard, and what is said once
/// there is a device again is heard, by the same host.
fn a_device_lost_in_mid_speech_ends_what_it_had_and_the_next_is_heard() {
    let (mixer, there) = unplugged(true);
    let test = std::env::current_exe().expect("the test's own path");
    let mut rig = Rig::with(test, mixer);
    rig.apply(&[&synth("good")]);
    rig.say(1, &"word ".repeat(190), 1);
    rig.say(2, "behind", 1);
    rig.until(&Heard::Started(UtteranceId(1)));
    there.store(false, Ordering::SeqCst);
    rig.until(&Heard::Ended(UtteranceId(1)));
    assert_eq!(rig.count(&no_device(1)), 1, "{:?}", rig.all);
    rig.until(&Heard::Ended(UtteranceId(2)));
    let heard = Heard::How(UtteranceId(2), UtteranceEnding::Completed);
    assert_eq!(rig.count(&heard), 0, "{:?}", rig.all);
    there.store(true, Ordering::SeqCst);
    rig.say(3, "heard", 1);
    rig.completed(3);
    assert_eq!(rig.count(&Heard::Launch), 1);
}

/// A chunk of audio longer than one read of its host's pipe is heard whole, the
/// reads that end inside it bringing no message.
fn a_chunk_longer_than_a_read_is_heard() {
    let mut rig = Rig::new();
    rig.apply(&[&synth("good")]);
    // The first is written with the message that audio began.
    rig.say(1, "drone drone", 1);
    rig.completed(1);
    assert!(rig.wrote("\"frames\":[]"));
}

/// A key posted as the hook posts it silences nineteen seconds of speech, and what
/// is said for it is heard next.
fn a_keys_cut_silences_what_plays() {
    let (sounds, sounded) = channel();
    let mut mixer = MixerBuilder::silent(SETTINGS);
    mixer.tap(Box::new(Sounding(sounds)));
    let test = std::env::current_exe().expect("the test's own path");
    let mut rig = Rig::with(test, mixer);
    rig.apply(&[&synth("good")]);
    rig.say(1, &"word ".repeat(190), 1);
    rig.until(&Heard::Started(UtteranceId(1)));
    let half = MIX.sample_rate.get() / 2;
    // By then a second of speech is given to the mixer ahead.
    let mut before = 0;
    while before < half {
        before += sounded.recv_timeout(BOUND).expect("speech goes on");
    }
    rig.post(ToSpeech::KeyPressed(KeySeq::new(2)));
    rig.until(&Heard::Ended(UtteranceId(1)));
    // What played before speech's thread took the key, however late a busy
    // machine let it, is no fault of the cut's.
    let _ = sounded.try_iter().count();
    rig.say(2, "next", 2);
    rig.completed(2);
    let cut = Heard::How(UtteranceId(1), UtteranceEnding::Cancelled);
    assert_eq!(rig.count(&cut), 1, "{:?}", rig.all);
    // A cut that reached the host alone would let that second be heard.
    let after: u32 = sounded.try_iter().sum();
    assert!(after < half, "{after} frames were heard after the key");
}

/// A thousand keys, as the hook posts them, while a host writes audio that no
/// longer has a listener: each utterance ends once, and the last is heard.
fn a_flood_of_keys_as_a_host_writes_ends_each_utterance_once() {
    let mut rig = Rig::new();
    rig.apply(&[&synth("good")]);
    let long = "word ".repeat(190);
    for id in 1..=8 {
        rig.say(id, &long, id * 1_000);
        // Its host now writes far more than has been read.
        rig.until(&Heard::Started(UtteranceId(id)));
        for more in 0..125 {
            rig.post(ToSpeech::KeyPressed(KeySeq::new(id * 1_000 + more)));
            rig.say(id * 1_000 + more, "more", id * 1_000 + more);
        }
        rig.post(ToSpeech::KeyPressed(KeySeq::new((id + 1) * 1_000 - 1)));
    }
    rig.say(9, "last", 9_000);
    rig.completed(9);
    let more = (1..=8).flat_map(|id| (id * 1_000)..(id * 1_000 + 125));
    for id in (1..=9).chain(more) {
        assert_eq!(
            rig.count(&Heard::Ended(UtteranceId(id))),
            1,
            "utterance {id}"
        );
    }
    assert_eq!(rig.count(&Heard::Launch), 1);
}

/// Who waits to quit is told of each sound's end from the time it asks, and of
/// no utterance of Core's.
fn the_end_of_a_sound_is_told_to_who_waits_to_quit() {
    let mut rig = Rig::new();
    let ended = |sound| SoundEnded {
        sound,
        ending: UtteranceEnding::Completed,
    };
    let sound = |number| UtteranceId(UtteranceId::PIPELINE_FIRST.0 + number);
    (rig.sounds)(ended(sound(1)));
    let (told, waits) = channel();
    rig.speech
        .send(ForSpeech::quitting(told, &rig.by()))
        .expect("posted");
    rig.apply(&[&synth("good")]);
    rig.say(1, "one", 1);
    rig.completed(1);
    (rig.sounds)(ended(sound(2)));
    assert_eq!(waits.recv_timeout(BOUND), Ok(sound(2)));
    assert!(waits.try_recv().is_err());
}

fn main() -> ExitCode {
    // SAFETY: first thing in `main`, before any thread starts.
    unsafe { verbatim_process::clock::hand_on() }.expect("the run's clock");
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--pipe-in") {
        return stand_in(&args);
    }
    macro_rules! trials {
        ($($test:ident),* $(,)?) => {
            vec![$(libtest_mimic::Trial::test(stringify!($test), || {
                $test();
                Ok(())
            })),*]
        };
    }
    let trials = trials![
        espeak_ngs_host_speaks_what_is_said_to_its_end,
        onecores_host_speaks_what_is_said_to_its_end,
        espeak_ngs_rate_raised_as_it_runs_shortens_the_same_words,
        onecores_rate_raised_as_it_runs_shortens_the_same_words,
        a_switch_to_onecore_and_back_is_heard_each_time,
        a_host_that_dies_or_hangs_as_it_starts_is_given_up_for_the_next,
        no_host_launched_is_no_speech,
        a_host_that_crashes_as_it_speaks_is_started_again,
        a_host_that_crashes_while_idle_is_started_again_for_what_is_said_next,
        a_host_hung_as_its_speech_is_cut_is_ended_and_the_next_words_are_heard,
        a_hosts_life_is_recorded_from_its_launch_to_its_exit,
        speech_with_no_device_ends_and_what_is_said_once_one_is_there_is_heard,
        a_device_lost_in_mid_speech_ends_what_it_had_and_the_next_is_heard,
        a_chunk_longer_than_a_read_is_heard,
        a_keys_cut_silences_what_plays,
        a_flood_of_keys_as_a_host_writes_ends_each_utterance_once,
        the_end_of_a_sound_is_told_to_who_waits_to_quit,
    ];
    libtest_mimic::run(&libtest_mimic::Arguments::from_args(), trials).exit_code()
}
