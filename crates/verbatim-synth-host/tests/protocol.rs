//! The synthesizer host over its two pipes, each command written and each
//! message read by the test: the real `verbatim-synth-host.exe` with
//! `OneCore`, which every Windows 11 machine and GitHub's Windows runners
//! have, or with eSpeak NG; and this binary as a stand-in host, which serves
//! through the host's own loop (`verbatim_synth_host::serve`) with a scripted
//! driver whose timing the test decides. Nothing is played or shown. What
//! Core decides about a host is the speech reducer's, tested there and in
//! `speaking.rs`.
//!
//! Which `OneCore` voice speaks depends on the machine, so no test expects
//! particular samples. A new host's first part is reproducible, though: the
//! same text with the same settings gives the same samples on one machine. (A
//! later part of the same host need not: `OneCore` carries state from one to
//! the next.)
//!
//! The scripted driver speaks text made of chunk lengths, such as "5 5":
//! for each chunk, it first waits on the test's gate, a named semaphore,
//! then pushes that many samples, plus the `rate` setting, each the part's
//! number times 100 plus the chunk's index. The text "never" makes it wait
//! as `OneCore` does, through `OneCore`'s own wait, for a synthesis that
//! never completes, after setting the test's named event. A chunk "hold"
//! pushes nothing: it waits at the gate, then reads the commands that have
//! come by asking whether it was cancelled, then [`HANDSHAKES`] times sets
//! the test's event and waits at the gate again; it is held even once the
//! part is cancelled, as a driver finishes a chunk it has begun.

// These tests call Windows directly to drive and observe the program under
// test.
// Test code may panic, index, cast and compute freely.
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm
)]

use std::collections::VecDeque;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use verbatim_audio::{OutputGeneration, PcmFormat};
use verbatim_model::synth::Values;
use verbatim_model::{Origin, SpeechMark, TraceId, UtteranceId};
use verbatim_process::clock::now_us;
use verbatim_process::event::{Event, wait_any};
use verbatim_process::log::ProcessName;
use verbatim_process::overlapped::{End, Flow, pipe};
use verbatim_process::transport::{EventReader, EventWriter, Taken, put_frame};
use verbatim_process::{ChildEnds, ChildSpec, Contained, launch_with_ends};
use verbatim_speech::hosting::{FromHost, Samples, ToHost, decode_from_host, encode_to_host};
use verbatim_speech::{
    IndexMark, SettingDescriptor, SettingId, SettingValue, SpeechItem, SpeechSequence, SynthDriver,
    SynthError, SynthId, SynthSink, quiet_frames,
};
use verbatim_synth_host::{parse_args, serve};
use verbatim_synth_onecore::{Waited, wait_for_synthesis};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateSemaphoreW, EVENT_MODIFY_STATE, OpenEventW, OpenSemaphoreW,
    ReleaseSemaphore, SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForSingleObject,
};
use windows::core::HSTRING;

/// The trace of every utterance here: no test reads it.
const TRACE: TraceId = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);

/// The audio format the scripted driver speaks in.
const FORMAT: PcmFormat = PcmFormat::mono(NonZeroU32::new(22_050).unwrap());

/// The longest a test, or its stand-in, waits; it only bounds a hang.
const WAIT_LIMIT_MS: u32 = 10_000;
/// The same, for a wait on an [`Event`].
const LIMIT: Duration = Duration::from_secs(10);

/// The buffer of the pipe a host writes to, as Core makes it, and how much a
/// read of it asks for.
const PIPE_BUFFER: u32 = 4_096;

/// The gate's name for the script named `script`.
fn gate_name(script: &str) -> HSTRING {
    HSTRING::from(format!("verbatim-test-gate-{script}"))
}

/// The name of the event the driver sets as it begins waiting for a
/// synthesis that never completes.
fn waiting_name(script: &str) -> HSTRING {
    HSTRING::from(format!("verbatim-test-waiting-{script}"))
}

/// Chunk `index` of part `part`, `length` samples long.
fn chunk(part: u64, index: usize, length: usize) -> Vec<i16> {
    let value = i16::try_from(part * 100 + index as u64).expect("a small value");
    vec![value; length]
}

/// What the name of a script whose driver is strict begins with: it refuses a
/// rate of [`STRICT_RATE`] or more, as a host started after a voice was
/// uninstalled refuses that voice.
const STRICT: &str = "strict-";

/// The lowest rate a strict driver refuses.
const STRICT_RATE: i32 = 50;

/// The scripted driver, in the stand-in host.
struct Scripted {
    gate: HANDLE,
    waiting: HANDLE,
    /// The host's command event.
    interrupt: Arc<Event>,
    rate: i32,
    /// It refuses a rate of [`STRICT_RATE`] or more.
    strict: bool,
}

// SAFETY: the handles are the stand-in process's own, open for its life,
// and used only by the one thread that serves Core.
unsafe impl Send for Scripted {}

impl SynthDriver for Scripted {
    fn id(&self) -> SynthId {
        SynthId::new("scripted")
    }

    fn supported_settings(&self) -> Vec<SettingDescriptor> {
        vec![SettingDescriptor::standard_numeric("rate", "setting-rate")]
    }

    fn setting(&self, id: &SettingId) -> Option<SettingValue> {
        (id.0 == "rate").then_some(SettingValue::Number(self.rate))
    }

    fn set_setting(&mut self, id: &SettingId, value: SettingValue) -> Result<(), SynthError> {
        match (id.0.as_str(), value) {
            ("rate", SettingValue::Number(rate)) if self.strict && rate >= STRICT_RATE => Err(
                SynthError::Setting(format!("this host refuses a rate of {rate}")),
            ),
            ("rate", SettingValue::Number(rate)) => {
                self.rate = rate;
                Ok(())
            }
            _ => Err(SynthError::Setting(format!("no setting {id}"))),
        }
    }

    fn speak(
        &mut self,
        sequence: &SpeechSequence,
        sink: &mut dyn SynthSink,
    ) -> Result<(), SynthError> {
        let text = sequence.text();
        if text == "never" {
            let never = Event::new().expect("an event");
            // SAFETY: the stand-in's open event handle.
            unsafe { SetEvent(self.waiting) }.expect("the test's event is set");
            return match wait_for_synthesis(&never, Some(&self.interrupt), sink)? {
                Waited::Cancelled => Ok(()),
                Waited::Completed => Err(SynthError::Synthesis(
                    "a synthesis that never completes completed".to_owned(),
                )),
            };
        }
        let extra = usize::try_from(self.rate).expect("a rate of 0 to 100");
        for (index, length) in text.split_whitespace().enumerate() {
            if length == "hold" {
                // SAFETY: the stand-in's open semaphore handle.
                let waited = unsafe { WaitForSingleObject(self.gate, WAIT_LIMIT_MS) };
                assert_eq!(waited, WAIT_OBJECT_0, "the gate opens");
                let cancelled = sink.is_cancelled();
                for _ in 0..HANDSHAKES {
                    // SAFETY: the stand-in's open event handle.
                    unsafe { SetEvent(self.waiting) }.expect("the test's event is set");
                    // SAFETY: as above.
                    let waited = unsafe { WaitForSingleObject(self.gate, WAIT_LIMIT_MS) };
                    assert_eq!(waited, WAIT_OBJECT_0, "the gate opens");
                }
                if cancelled {
                    return Ok(());
                }
                continue;
            }
            let length: usize = length.parse().expect("a chunk length");
            // SAFETY: the stand-in's open semaphore handle.
            let waited = unsafe { WaitForSingleObject(self.gate, WAIT_LIMIT_MS) };
            assert_eq!(waited, WAIT_OBJECT_0, "the gate opens");
            let samples = chunk(sequence.utterance.0, index, length + extra);
            if sink.push_pcm(FORMAT, &samples).is_break() {
                return Ok(());
            }
        }
        Ok(())
    }
}

/// The stand-in host: serves Core with the scripted driver.
fn stand_in(args: &[String]) -> ExitCode {
    let (pipe_in, pipe_out, script) = parse_args(args).expect("the host's command line");
    // SAFETY: the test passes the values of the pipe ends it created for
    // this process, which inherited them and uses them nowhere else.
    let (commands, replies) =
        unsafe { verbatim_process::inherited_pipe_handles(pipe_in, pipe_out) }
            .expect("the inherited pipes");
    // SAFETY: opening named objects the test created.
    let gate = unsafe { OpenSemaphoreW(SYNCHRONIZATION_SYNCHRONIZE, false, &gate_name(&script)) }
        .expect("the test's gate");
    // SAFETY: as above.
    let waiting = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &waiting_name(&script)) }
        .expect("the test's event");
    serve(commands, replies, |command_event| {
        Ok(Box::new(Scripted {
            gate,
            waiting,
            interrupt: Arc::clone(command_event),
            rate: 0,
            strict: script.starts_with(STRICT),
        }))
    })
}

/// The host's executable, as it is deployed.
fn host_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_verbatim-synth-host"))
}

/// A running host, ended as this is dropped, and Core's ends of its pipes.
struct Host {
    commands: EventWriter,
    messages: EventReader,
    /// Read and not yet taken, in order.
    read: VecDeque<FromHost>,
    contained: Contained,
}

impl Host {
    /// Starts `exe` for `synth`, and waits for it to say what it is.
    fn start(exe: &Path, synth: &str) -> Self {
        let (commands, commands_end) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (messages, messages_end) =
            pipe(Flow::Inbound, PIPE_BUFFER, End::Overlapped).expect("a pipe");
        let arguments = |pipe_in: usize, pipe_out: usize| {
            format!("--pipe-in {pipe_in} --pipe-out {pipe_out} --synth {synth}").into()
        };
        let contained = launch_with_ends(
            &ChildSpec {
                exe,
                arguments: &arguments,
                log_name: &ProcessName::synth(synth),
            },
            ChildEnds {
                commands: commands_end,
                messages: messages_end,
            },
        )
        .expect("the host is launched");
        let mut host = Self {
            commands: EventWriter::new(commands).expect("a writer"),
            messages: EventReader::new(messages, PIPE_BUFFER as usize).expect("a reader"),
            read: VecDeque::new(),
            contained,
        };
        let first = host.next();
        assert!(matches!(first, FromHost::Ready(_)), "{first:?}");
        host
    }

    fn onecore() -> Self {
        Self::start(&host_exe(), "onecore")
    }

    /// Ends the host and waits until it has exited, for a test that then
    /// removes its executable, which Windows refuses while it runs.
    fn end(self) {
        self.contained.terminate().expect("the host is ended");
        let ended = self.contained.wait_for_exit(LIMIT);
        assert!(ended, "the host exits once it is ended");
    }

    /// Writes `messages` in one write, and waits until the host has read it.
    fn send(&mut self, messages: &[ToHost]) {
        let done = self.commands.start(|buffer| {
            for message in messages {
                put_frame(buffer, |body| encode_to_host(message, body))?;
            }
            Ok(())
        });
        if !done.expect("the write starts") {
            let waited = wait_any(&[self.commands.event()], Some(LIMIT)).expect("a wait");
            assert_eq!(waited, Some(0), "the host reads its commands");
            let done = self.commands.poll().expect("the write has ended");
            done.expect("the commands are written");
        }
    }

    /// The host's next message. Nothing is read from its pipe while one read
    /// before is left.
    fn next(&mut self) -> FromHost {
        loop {
            if let Some(message) = self.read.pop_front() {
                return message;
            }
            let read = &mut self.read;
            let taken = self.messages.take(|parts| {
                read.push_back(decode_from_host(parts.body, parts.raw)?);
                Ok(())
            });
            match taken {
                Taken::Frames => {}
                Taken::Waiting => {
                    let waited = wait_any(&[self.messages.event()], Some(LIMIT)).expect("a wait");
                    assert_eq!(waited, Some(0), "the host sends a message");
                }
                Taken::Ended(how) => panic!("the host's pipe ended: {how:?}"),
            }
        }
    }

    /// Every message up to the end of `part`, the next to be told of, which
    /// is not failed; each is of `part`.
    fn part(&mut self, part: u32) -> Vec<FromHost> {
        let mut told = Vec::new();
        loop {
            let message = self.next();
            assert_eq!(message.part(), Some(OutputGeneration(part)), "{message:?}");
            assert!(!matches!(message, FromHost::Failed(..)), "{message:?}");
            if message.ends_part() {
                return told;
            }
            told.push(message);
        }
    }

    /// Has part `part` say `items`, and gives what is told of it.
    fn speak(&mut self, part: u32, items: Vec<SpeechItem>) -> Vec<FromHost> {
        self.send(&[speak(part, items)]);
        self.part(part)
    }

    /// Sets the rate, and gives the answer.
    fn rate(&mut self, rate: i32) -> (Option<String>, Values) {
        self.send(&[set_rate(rate)]);
        applied(self.next())
    }
}

fn speak(part: u32, items: Vec<SpeechItem>) -> ToHost {
    ToHost::Speak {
        generation: OutputGeneration(part),
        sequence: SpeechSequence {
            utterance: UtteranceId(part.into()),
            trace_id: TRACE,
            language: None,
            items,
        },
    }
}

const fn cancel(part: u32) -> ToHost {
    ToHost::Cancel(OutputGeneration(part))
}

fn set_rate(rate: i32) -> ToHost {
    set("rate", rate)
}

fn set(id: &str, value: i32) -> ToHost {
    ToHost::SetSetting {
        id: SettingId::new(id),
        value: SettingValue::Number(value),
    }
}

/// What a setting's answer holds.
fn applied(message: FromHost) -> (Option<String>, Values) {
    let FromHost::SettingApplied { refused, values } = message else {
        panic!("a setting is answered with {message:?}");
    };
    (refused, values)
}

fn rate_of(values: &Values) -> Option<&SettingValue> {
    let rate = SettingId::new("rate");
    values
        .iter()
        .find(|(id, _)| *id == rate)
        .map(|(_, value)| value)
}

fn text(text: &str) -> Vec<SpeechItem> {
    vec![SpeechItem::Text(text.to_owned())]
}

/// The audio among `told`, a chunk each.
fn chunks(told: &[FromHost]) -> Vec<Vec<i16>> {
    let mut chunks = Vec::new();
    for message in told {
        if let FromHost::Pcm(_, Samples { samples, .. }) = message {
            chunks.push(samples.clone());
        }
    }
    chunks
}

/// Every sample among `told`.
fn samples(told: &[FromHost]) -> Vec<i16> {
    chunks(told).concat()
}

/// A script: its gate, which lets one chunk through per count, and its
/// waiting event, both named for it.
struct Script {
    name: String,
    gate: HANDLE,
    waiting: HANDLE,
}

impl Script {
    /// A new script, whose name begins with `what`, and whose gate lets
    /// `open` chunks through.
    fn new(what: &str, open: i32) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{what}scripted-{}-{next}", std::process::id());
        // SAFETY: a new named semaphore, closed in `drop`.
        let gate =
            unsafe { CreateSemaphoreW(None, open, i32::MAX, &gate_name(&name)) }.expect("a gate");
        // SAFETY: a new named auto-reset event, closed in `drop`.
        let waiting =
            unsafe { CreateEventW(None, false, false, &waiting_name(&name)) }.expect("an event");
        Self {
            name,
            gate,
            waiting,
        }
    }

    /// This test binary running as its host.
    fn start(&self) -> Host {
        Host::start(
            &std::env::current_exe().expect("the test binary"),
            &self.name,
        )
    }

    /// Lets `count` more chunks through.
    fn open(&self, count: i32) {
        // SAFETY: the semaphore this script owns.
        unsafe { ReleaseSemaphore(self.gate, count, None) }.expect("the gate opens");
    }

    /// Waits until the driver says that it waits.
    fn await_waiting(&self) {
        // SAFETY: the event this script owns.
        let waited = unsafe { WaitForSingleObject(self.waiting, WAIT_LIMIT_MS) };
        assert_eq!(waited, WAIT_OBJECT_0, "the driver waits");
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        // SAFETY: the semaphore this script owns, closed once.
        let _ = unsafe { CloseHandle(self.gate) };
        // SAFETY: the event this script owns, closed once.
        let _ = unsafe { CloseHandle(self.waiting) };
    }
}

fn onecore_streams_audio_and_marks_in_order() {
    let mark = IndexMark::Speech(SpeechMark(1));
    let told = Host::onecore().speak(
        1,
        vec![
            SpeechItem::Text("first".to_owned()),
            SpeechItem::Mark(mark),
            SpeechItem::Text("second".to_owned()),
        ],
    );
    assert!(matches!(told[0], FromHost::FirstAudio(..)), "{:?}", told[0]);
    let marks: Vec<_> = (told.iter().enumerate())
        .filter(|(_, message)| matches!(message, FromHost::Mark(..)))
        .collect();
    let [(at, told_mark)] = marks[..] else {
        panic!("exactly one mark is told: {marks:?}");
    };
    assert_eq!(*told_mark, FromHost::Mark(OutputGeneration(1), mark));
    assert!(
        !samples(&told[..at]).is_empty() && !samples(&told[at..]).is_empty(),
        "the mark falls between the two words' audio"
    );
}

/// `OneCore` speaks a pitch change inside its SSML: a raised capital is
/// spoken at the raised pitch, neither refused, ignored, nor read aloud. Each
/// part is a new host's first, so the same letter twice is the same speech,
/// and the raised letter's differing from it is the markup's doing; and it is
/// shorter than the markup read aloud as text.
fn onecore_speaks_a_raised_capital_within_one_utterance() {
    let first = |items| samples(&Host::onecore().speak(1, items));
    let plain = first(text("B"));
    assert!(first(text("B")) == plain, "the same letter twice");
    let raised = first(vec![
        SpeechItem::Pitch(30),
        SpeechItem::Text("B".to_owned()),
        SpeechItem::Pitch(0),
    ]);
    assert!(raised != plain, "the pitch markup changes the speech");
    let read_aloud = first(text("<prosody pitch=\"30%\">B</prosody>"));
    assert!(
        raised.len() < read_aloud.len(),
        "the markup is not read aloud: {} samples against {}",
        raised.len(),
        read_aloud.len()
    );
}

/// At a pitch of 90 a change of 30 is heard as more than one of 10, though
/// both pass 100, as in NVDA. `OneCore`'s own limit is 50%: a change of 90
/// reaches it, and 100 is heard as the same.
fn onecore_raises_a_capital_past_a_pitch_of_100() {
    let raised = |offset| {
        let mut host = Host::onecore();
        host.send(&[set("pitch", 90)]);
        assert_eq!(applied(host.next()).0, None);
        samples(&host.speak(
            1,
            vec![
                SpeechItem::Pitch(offset),
                SpeechItem::Text("B".to_owned()),
                SpeechItem::Pitch(0),
            ],
        ))
    };
    let by_30 = raised(30);
    assert!(by_30 == raised(30), "the same change twice");
    assert!(by_30 != raised(10), "a change of 30 is not one of 10");
    assert!(by_30 != raised(90), "nor yet OneCore's limit");
    assert!(raised(90) == raised(100), "OneCore's limit");
}

/// A character is its plain text to `OneCore`, alone, beside text, and raised,
/// as NVDA has no character mode for it (`nvda/source/synthDrivers/oneCore.py`
/// 94 to 97).
fn onecore_speaks_a_character_as_its_plain_text() {
    let first = |items| samples(&Host::onecore().speak(1, items));
    let raised = |item| vec![SpeechItem::Pitch(30), item, SpeechItem::Pitch(0)];
    let b = || SpeechItem::Character('B');
    for (character, plain) in [
        (vec![b()], text("B")),
        ([text("Alt+ "), vec![b()]].concat(), text("Alt+ B")),
        (raised(b()), raised(SpeechItem::Text("B".to_owned()))),
    ] {
        let named = format!("{character:?}");
        assert!(first(character) == first(plain), "{named}");
    }
}

/// `OneCore` makes a break of a second before the words, and shortens it with
/// its speech as the rate rises, as it does NVDA's, whose markup is the same
/// (`nvda/source/speechXml.py` 300): 1,000 ms at the default rate, 665 at the
/// fastest, and 194 at the fastest with the rate boost, as measured
/// (2026-12-27).
fn onecore_makes_a_break_before_the_words() {
    let quiet_ms = |boost, rate, items| {
        let mut host = Host::onecore();
        let (id, value) = (SettingId::new("rate-boost"), SettingValue::Toggle(boost));
        host.send(&[ToHost::SetSetting { id, value }]);
        assert_eq!(applied(host.next()).0, None);
        assert_eq!(host.rate(rate).0, None);
        let told = host.speak(1, items);
        let format = told.iter().find_map(|message| match message {
            FromHost::Pcm(_, audio) => Some(audio.format),
            _ => None,
        });
        let format = format.expect("audio");
        let rate = usize::try_from(format.sample_rate.get()).unwrap();
        quiet_frames(format, &samples(&told)) * 1_000 / rate
    };
    let milliseconds = 1_000;
    let described = || [vec![SpeechItem::Break { milliseconds }], text("Bravo")].concat();
    for (boost, rate, expected) in [
        (false, 50, 900..=1_100),
        (false, 100, 565..=765),
        (true, 100, 130..=260),
    ] {
        let pause = quiet_ms(boost, rate, described()) - quiet_ms(boost, rate, text("Bravo"));
        assert!(expected.contains(&pause), "{boost} {rate}: {pause} ms");
    }
}

/// A setting is answered with the value that now runs, and shapes the next
/// part.
fn onecore_speaks_at_the_rate_it_is_given() {
    let mut fast = Host::onecore();
    let (refused, values) = fast.rate(70);
    assert_eq!(refused, None);
    assert_eq!(rate_of(&values), Some(&SettingValue::Number(70)));
    let fast = samples(&fast.speak(1, text("again"))).len();
    let own = samples(&Host::onecore().speak(1, text("again"))).len();
    assert!(fast < own, "{fast} samples against {own}");
}

/// A long part, its cancel and the next one reach `OneCore`'s host together:
/// the first is never begun, and is ended all the same.
fn a_part_cancelled_before_its_turn_ends_unspoken_and_the_next_is_whole() {
    let long = "a long paragraph that would take OneCore a while to synthesize, ".repeat(20);
    let mut host = Host::onecore();
    host.send(&[speak(1, text(&long)), cancel(1), speak(2, text("next"))]);
    assert_eq!(host.part(1), []);
    assert_ne!(samples(&host.part(2)).len(), 0);
}

/// The host and eSpeak NG's data, side by side as deployed, in a folder whose
/// name the ANSI code page cannot represent.
fn espeak_ng_speaks_from_a_folder_with_a_non_ascii_name() {
    let built = host_exe();
    let folder = verbatim_test_temp::TempFolder::new("Zoë-日本");
    copy_tree(
        &built.with_file_name("espeak-ng-data"),
        &folder.join("espeak-ng-data"),
    );
    let exe = folder.join("verbatim-synth-host.exe");
    std::fs::copy(&built, &exe).expect("copies the host");
    let mut host = Host::start(&exe, "espeak");
    let told = host.speak(1, text("hello"));
    host.end();
    drop(folder);
    assert!(!samples(&told).is_empty(), "eSpeak NG speaks");
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).expect("creates the folder");
    for entry in std::fs::read_dir(from).expect("reads the data") {
        let entry = entry.expect("reads an entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("reads a type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copies a file");
        }
    }
}

/// A panic of the host's is written in the form the end-to-end harness's
/// defect check matches, which the runtime's own line, with the thread's id
/// after its name, is not.
fn a_panic_of_the_host_is_a_line_the_harness_judges() {
    let output = std::process::Command::new(host_exe())
        .args(["--pipe-in", "1", "--pipe-out", "2", "--synth", "espeak"])
        .env("VERBATIM_TEST_FAULT", "synth:panic")
        .output()
        .expect("the host runs");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("thread 'main' panicked at "), "{said}");
    assert!(!output.status.success());
}

/// A host started again is given the values that ran; one the new host
/// refuses, as a voice uninstalled meanwhile is, is answered with the new
/// host's own, at which it speaks.
fn a_value_a_new_host_refuses_is_answered_as_the_new_hosts_own() {
    let took = Script::new("", 0).start().rate(STRICT_RATE);
    let ran = vec![(SettingId::new("rate"), SettingValue::Number(STRICT_RATE))];
    assert_eq!(took, (None, ran));

    let mut host = Script::new(STRICT, 1).start();
    let (refused, values) = host.rate(STRICT_RATE);
    let why = "synthesizer setting rejected: this host refuses a rate of 50";
    assert_eq!(refused.as_deref(), Some(why));
    assert_eq!(rate_of(&values), Some(&SettingValue::Number(0)));
    assert_eq!(chunks(&host.speak(1, text("5"))), [chunk(1, 0, 5)]);
}

/// The next part is asked for right behind a cancel, as the first one's second
/// chunk waits at the gate: the host stops the first at that chunk, tells its
/// end, and speaks the next whole.
fn a_new_part_goes_right_behind_a_cancel() {
    let script = Script::new("", 1);
    let mut host = script.start();
    host.send(&[speak(1, text("5 5"))]);
    assert!(matches!(host.next(), FromHost::FirstAudio(..)));
    assert_eq!(chunks(&[host.next()]), [chunk(1, 0, 5)]);

    host.send(&[cancel(1), speak(2, text("5 5"))]);
    // The first part's second chunk, then the next one's two.
    script.open(3);
    assert_eq!(host.part(1), []);
    assert_eq!(chunks(&host.part(2)), [chunk(2, 0, 5), chunk(2, 1, 5)]);
}

/// A cancel before any audio stops a driver waiting, as `OneCore` does, for a
/// synthesis that never completes: the command event wakes its wait, with no
/// timer. The cancel is sent once the driver has begun to wait.
fn a_cancel_stops_a_synthesis_that_never_completes() {
    let script = Script::new("", 1);
    let mut host = script.start();
    host.send(&[speak(1, text("never"))]);
    script.await_waiting();
    host.send(&[cancel(1), speak(2, text("5"))]);
    assert_eq!(host.part(1), []);
    assert_eq!(chunks(&host.part(2)), [chunk(2, 0, 5)]);
}

/// The length of a chunk whose frame is far larger than the pipe's buffer and
/// the test's read together.
const LARGE: usize = 40_000;

/// A part is cancelled while its host waits for a frame larger than its pipe's
/// buffer to be taken, whose stamps alone, in the same write, have been read:
/// that frame is finished whole, then the part's end, the setting sent behind
/// the cancel and the next part, at that setting, come in turn.
fn a_frame_pended_at_a_cancel_is_finished_whole_and_the_rest_come_in_turn() {
    let script = Script::new("", 2);
    let mut host = script.start();
    host.send(&[speak(1, text(&LARGE.to_string()))]);
    assert!(matches!(host.next(), FromHost::FirstAudio(..)));
    assert!(host.read.is_empty(), "the rest is still in the host");
    host.send(&[cancel(1), set_rate(3), speak(2, text("5"))]);
    assert_eq!(chunks(&host.part(1)), [chunk(1, 0, LARGE)]);
    let (refused, values) = applied(host.next());
    assert_eq!(refused, None);
    assert_eq!(rate_of(&values), Some(&SettingValue::Number(3)));
    assert_eq!(chunks(&host.part(2)), [chunk(2, 0, 8)]);
}

/// How many times a "hold" hands over to the test and back once it has
/// read the commands: each is a wake in each process, so together they
/// keep the host in the old part, with the new request taken in, far
/// longer than the scripted driver takes to its first chunk.
const HANDSHAKES: usize = 20;

/// The host's first-chunk stage runs from its taking the request in, so the
/// time a request waits in the host behind a cancelled part is in it. The old
/// part's second chunk holds the host at the gate until the new request is
/// written; the host then reads the commands waiting, the new request among
/// them, and hands over to the test and back [`HANDSHAKES`] times. At the
/// last, the test stamps the shared clock and opens the gate for the rest. So
/// the host took the request in before that stamp and began it only after.
fn a_request_waiting_in_the_host_is_in_its_first_chunk() {
    let script = Script::new("", 1);
    let mut host = script.start();
    host.send(&[speak(1, text("5 hold"))]);
    assert!(matches!(host.next(), FromHost::FirstAudio(..)));
    let written = now_us();
    host.send(&[cancel(1), speak(2, text("5"))]);
    script.open(1);
    for _ in 1..HANDSHAKES {
        script.await_waiting();
        script.open(1);
    }
    script.await_waiting();
    let held = now_us();
    script.open(2);
    assert_eq!(chunks(&host.part(1)), [chunk(1, 0, 5)]);
    let told = host.part(2);
    let FromHost::FirstAudio(_, timing) = told[0] else {
        panic!("the stamps come first: {told:?}");
    };
    let taken = timing.received_at_us;
    assert!(
        (written..=held).contains(&taken),
        "taken in at {taken}, not from {written} to {held}"
    );
    assert!(
        taken + timing.first_chunk_us >= held,
        "{timing:?} leaves out part of the wait to {held}"
    );
}

fn main() -> ExitCode {
    // SAFETY: first thing in `main`, before any thread starts: the hosts this
    // binary launches stamp their times on the same clock as the test, as
    // Verbatim's do.
    unsafe { verbatim_process::clock::hand_on() }.expect("the run's clock");
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--pipe-in") {
        return stand_in(&args);
    }
    // The tests run with libtest's command line (`libtest-mimic`), so
    // cargo-nextest can list them and run each in a process of its own;
    // under `cargo test` they run one after another on the main thread.
    let mut arguments = libtest_mimic::Arguments::from_args();
    arguments.test_threads = Some(1);
    macro_rules! trials {
        ($($test:ident),* $(,)?) => {
            vec![$(libtest_mimic::Trial::test(stringify!($test), || {
                $test();
                Ok(())
            })),*]
        };
    }
    let trials = trials![
        onecore_streams_audio_and_marks_in_order,
        onecore_speaks_a_raised_capital_within_one_utterance,
        onecore_raises_a_capital_past_a_pitch_of_100,
        onecore_makes_a_break_before_the_words,
        onecore_speaks_a_character_as_its_plain_text,
        onecore_speaks_at_the_rate_it_is_given,
        a_part_cancelled_before_its_turn_ends_unspoken_and_the_next_is_whole,
        espeak_ng_speaks_from_a_folder_with_a_non_ascii_name,
        a_panic_of_the_host_is_a_line_the_harness_judges,
        a_value_a_new_host_refuses_is_answered_as_the_new_hosts_own,
        a_new_part_goes_right_behind_a_cancel,
        a_cancel_stops_a_synthesis_that_never_completes,
        a_frame_pended_at_a_cancel_is_finished_whole_and_the_rest_come_in_turn,
        a_request_waiting_in_the_host_is_in_its_first_chunk,
    ];
    libtest_mimic::run(&arguments, trials).exit_code()
}
