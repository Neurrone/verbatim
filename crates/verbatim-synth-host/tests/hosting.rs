//! The synthesizer host end to end (decision D18): `HostedSynth` driving the
//! real `verbatim-synth-host.exe` with the `OneCore` synthesizer, which
//! every Windows 11 machine and GitHub's Windows runners have, or with
//! eSpeak NG.
//!
//! Which `OneCore` voice speaks depends on the machine, so no test expects
//! particular samples. A new host's first utterance is reproducible,
//! though: the same text with the same settings gives the same samples on
//! one machine, which is what lets the tests compare speech exactly. (A
//! later utterance of the same host need not: `OneCore` carries state from
//! one utterance to the next.)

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
    clippy::unwrap_used
)]

use std::cell::Cell;
use std::num::{NonZeroU32, NonZeroU64};
use std::ops::ControlFlow;
use std::path::PathBuf;

use verbatim_audio::PcmFormat;
use verbatim_model::{Origin, SpeechMark, TraceId, UtteranceId};
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;
use verbatim_speech::{
    IndexMark, SettingId, SettingValue, SpeechItem, SpeechSequence, SynthDriver, SynthError,
    SynthId, SynthSink,
};
use verbatim_synth_hosted::HostedSynth;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::Threading::{
    OpenProcess, OpenThread, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, ResumeThread, SuspendThread,
    THREAD_SUSPEND_RESUME, TerminateProcess, WaitForSingleObject,
};

/// The trace of every utterance here: no test reads it.
const TRACE: TraceId = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);

/// The longest a killed host may take to exit; it only bounds a hang.
const EXIT_TIMEOUT_MS: u32 = 10_000;

fn host_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_verbatim-synth-host"))
}

fn onecore() -> HostedSynth {
    HostedSynth::start(
        host_exe(),
        SynthId::new("onecore"),
        verbatim_recording::recorder::unrecorded(),
        None,
    )
    .expect("the host starts")
}

fn sequence(id: u64, items: Vec<SpeechItem>) -> SpeechSequence {
    SpeechSequence {
        utterance: UtteranceId(id),
        trace_id: TRACE,
        language: None,
        items,
    }
}

fn text(text: &str) -> Vec<SpeechItem> {
    vec![SpeechItem::Text(text.to_owned())]
}

/// What a sink received, in order.
#[derive(Debug, PartialEq, Eq)]
enum Received {
    Audio(Vec<i16>),
    Mark(IndexMark),
}

/// Every sample received, in order.
fn samples(received: &[Received]) -> Vec<i16> {
    received
        .iter()
        .filter_map(|item| match item {
            Received::Audio(samples) => Some(samples.as_slice()),
            Received::Mark(_) => None,
        })
        .flatten()
        .copied()
        .collect()
}

/// Collects everything; calls `on_audio` at each push and stops when it
/// says so.
struct Collect<F: FnMut() -> ControlFlow<()>> {
    received: Vec<Received>,
    on_audio: F,
    cancelled: bool,
}

impl<F: FnMut() -> ControlFlow<()>> SynthSink for Collect<F> {
    fn push_pcm(&mut self, _format: PcmFormat, samples: &[i16]) -> ControlFlow<()> {
        self.received.push(Received::Audio(samples.to_vec()));
        (self.on_audio)()
    }

    fn index_reached(&mut self, mark: IndexMark) {
        self.received.push(Received::Mark(mark));
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled
    }
}

/// A sink that takes everything.
fn collect_all() -> Collect<impl FnMut() -> ControlFlow<()>> {
    Collect {
        received: Vec::new(),
        cancelled: false,
        on_audio: || ControlFlow::Continue(()),
    }
}

/// Everything `synth` relays for `items`.
fn spoken(synth: &mut HostedSynth, id: u64, items: Vec<SpeechItem>) -> Vec<Received> {
    let mut sink = collect_all();
    synth
        .speak(&sequence(id, items), &mut sink)
        .expect("speaks");
    sink.received
}

/// Ends the process `pid` and waits until it has exited.
fn kill(pid: u32) {
    // SAFETY: opening a process by id; the handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) }
        .expect("opens the host process");
    // SAFETY: the handle just opened, with terminate access.
    unsafe { TerminateProcess(process, 1) }.expect("ends the host process");
    // SAFETY: the handle just opened, with synchronize access.
    let exited = unsafe { WaitForSingleObject(process, EXIT_TIMEOUT_MS) };
    // SAFETY: the handle opened above, closed once.
    unsafe { CloseHandle(process) }.expect("closes the process handle");
    assert_eq!(exited, WAIT_OBJECT_0, "the host process exits");
}

#[test]
fn a_hosted_synthesizer_streams_audio_and_marks_in_order() {
    let mut synth = onecore();
    assert!(synth.places_marks(), "OneCore places marks itself");
    let received = spoken(
        &mut synth,
        1,
        vec![
            SpeechItem::Text("first".to_owned()),
            SpeechItem::Mark(IndexMark::Speech(SpeechMark(1))),
            SpeechItem::Text("second".to_owned()),
        ],
    );
    let marks: Vec<usize> = received
        .iter()
        .enumerate()
        .filter(|(_, item)| matches!(item, Received::Mark(_)))
        .map(|(index, _)| index)
        .collect();
    let [mark] = marks[..] else {
        panic!("exactly one mark is reported: {marks:?}");
    };
    assert_eq!(
        received[mark],
        Received::Mark(IndexMark::Speech(SpeechMark(1)))
    );
    assert!(
        !samples(&received[..mark]).is_empty() && !samples(&received[mark..]).is_empty(),
        "the mark falls between the two words' audio"
    );
}

/// `OneCore` speaks a pitch change inside its SSML: the host says so, and a
/// raised capital is spoken at the raised pitch, neither refused, ignored,
/// nor read aloud. Each utterance is a new host's first, so the same letter
/// twice is the same speech, and the raised letter's differing from it is
/// the markup's doing; and it is shorter than the markup read aloud as
/// text.
#[test]
fn onecore_speaks_a_raised_capital_within_one_utterance() {
    assert!(onecore().changes_pitch(), "OneCore changes pitch itself");
    let first = |items| samples(&spoken(&mut onecore(), 1, items));
    let plain = first(text("B"));
    assert_eq!(first(text("B")), plain);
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

/// A host killed while it streams an utterance fails that utterance; the
/// next one is spoken by a new host, which was given the old one's rate:
/// its speech is exactly that of a host set to the same rate, and not
/// that of a host left at the default.
#[test]
fn a_host_that_dies_fails_its_utterance_and_the_next_gets_a_new_host_with_the_same_settings() {
    let rate = SettingId::new("rate");
    let mut synth = onecore();
    synth
        .set_setting(&rate, SettingValue::Number(70))
        .expect("sets the rate");
    let first_pid = synth.process_id().expect("a host is running");

    // The host is ended, and has exited, before the first audio is taken,
    // and the utterance is long enough that the pipe cannot hold the rest
    // of it.
    let mut killed = false;
    let mut sink = Collect {
        received: Vec::new(),
        cancelled: false,
        on_audio: || {
            if !killed {
                killed = true;
                kill(first_pid);
            }
            ControlFlow::Continue(())
        },
    };
    let result = synth.speak(
        &sequence(
            1,
            text("a sentence long enough to still be streaming when its host dies"),
        ),
        &mut sink,
    );
    assert!(
        matches!(result, Err(SynthError::Synthesis(_))),
        "the utterance fails: {result:?}"
    );

    let again = samples(&spoken(&mut synth, 2, text("again")));
    let second_pid = synth.process_id().expect("a new host is running");
    assert_ne!(first_pid, second_pid);

    let mut at_70 = onecore();
    at_70
        .set_setting(&rate, SettingValue::Number(70))
        .expect("sets the rate");
    assert!(
        again == samples(&spoken(&mut at_70, 1, text("again"))),
        "the new host speaks as a host set to the same rate"
    );
    assert!(
        again != samples(&spoken(&mut onecore(), 1, text("again"))),
        "the rate changes the speech"
    );
}

/// A cancelled utterance ends without waiting for the host: the sink
/// suspends every thread of the host as it asks to stop, so the host can
/// answer nothing until `speak` has returned and the test resumes it. A
/// driver that waited for the host's end of the utterance would wait
/// until it judged the host hung and fail the utterance.
#[test]
fn a_cancelled_utterance_ends_without_the_hosts_answer_and_the_host_carries_on() {
    let mut synth = onecore();
    let pid = synth.process_id().expect("a host is running");
    let suspended = Cell::new(false);
    let mut sink = Collect {
        received: Vec::new(),
        cancelled: false,
        on_audio: || {
            suspend(pid);
            suspended.set(true);
            ControlFlow::Break(())
        },
    };
    synth
        .speak(
            &sequence(
                1,
                text("a long sentence that is cut off after its first chunk of audio"),
            ),
            &mut sink,
        )
        .expect("a cancelled utterance is not a failure");
    assert!(suspended.get(), "audio arrived");
    assert_eq!(
        sink.received.len(),
        1,
        "nothing is relayed after the cancel"
    );
    resume(pid);

    assert_ne!(spoken(&mut synth, 2, text("next")), []);
    assert_eq!(
        synth.process_id(),
        Some(pid),
        "the same host speaks the next utterance"
    );
}

#[test]
fn an_utterance_cancelled_before_any_audio_ends_without_any_and_the_host_carries_on() {
    let mut synth = onecore();
    let pid = synth.process_id().expect("a host is running");
    let mut sink = Collect {
        received: Vec::new(),
        cancelled: true,
        on_audio: || ControlFlow::Continue(()),
    };
    let text_ = "a long paragraph that would take OneCore a while to synthesize, ".repeat(20);
    synth
        .speak(&sequence(1, text(&text_)), &mut sink)
        .expect("a cancelled utterance is not a failure");
    assert_eq!(
        sink.received,
        [],
        "nothing is relayed for a cancelled utterance"
    );
    assert_eq!(synth.process_id(), Some(pid), "the host is kept");

    // Nothing of the cancelled utterance is left on the pipe for the next.
    assert_ne!(spoken(&mut synth, 2, text("next")), []);
    assert_eq!(synth.process_id(), Some(pid));
}

#[test]
fn espeak_ng_speaks_from_a_folder_with_a_non_ascii_name() {
    // The host and eSpeak NG's data, side by side as deployed, in a folder
    // whose name the ANSI code page cannot represent.
    let built = host_exe();
    let folder = verbatim_test_temp::TempFolder::new("Zoë-日本");
    copy_tree(
        &built.with_file_name("espeak-ng-data"),
        &folder.join("espeak-ng-data"),
    );
    let exe = folder.join("verbatim-synth-host.exe");
    std::fs::copy(&built, &exe).expect("copies the host");

    let mut synth = HostedSynth::start(
        exe,
        SynthId::new("espeak"),
        verbatim_recording::recorder::unrecorded(),
        None,
    )
    .expect("eSpeak NG starts");
    let received = spoken(&mut synth, 1, text("hello"));
    drop(synth);
    drop(folder);
    assert!(!samples(&received).is_empty(), "eSpeak NG speaks");
}

/// A host that died between utterances, and has exited, is found gone
/// before the next request, which a new host speaks, and the recording says
/// when each was launched, when it ended and why.
#[test]
fn a_host_that_died_while_idle_is_replaced_before_the_next_utterance() {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .expect("a recorder");
    let mut synth = HostedSynth::start(host_exe(), SynthId::new("espeak"), memory.recorder, None)
        .expect("the host starts");
    let first_pid = synth.process_id().expect("a host is running");
    kill(first_pid);
    assert!(
        !samples(&spoken(&mut synth, 1, text("hello"))).is_empty(),
        "the utterance is spoken"
    );
    let second_pid = synth.process_id().expect("a new host is running");
    assert_ne!(second_pid, first_pid);
    drop(synth);
    let mut lives = Vec::new();
    for (_, line) in memory.written().expect("the lines read back") {
        let line: serde_json::Value = serde_json::from_str(&line).expect("JSON");
        if let Some(what @ ("host_started" | "host_ended")) = line["what"].as_str() {
            assert_eq!(line["item"]["synth"], "espeak");
            let why = line["item"]["why"].as_str().map(str::to_owned);
            lives.push((what.to_owned(), line["item"]["pid"].clone(), why));
        }
    }
    let whys: Vec<_> = lives.iter().filter_map(|(.., why)| why.clone()).collect();
    let [lost, left] = <[String; 2]>::try_from(whys).expect("two ends");
    assert!(lost.contains("host ended"), "{lost}");
    let life = |what: &str, pid: u32, why| (what.to_owned(), serde_json::json!(pid), why);
    assert_eq!(
        lives,
        [
            life("host_started", first_pid, None),
            life("host_ended", first_pid, Some(lost)),
            life("host_started", second_pid, None),
            life("host_ended", second_pid, Some(left)),
        ]
    );
}

/// Suspends every thread of process `pid`: the process stays alive, so a
/// request reaches it, but it answers nothing.
fn suspend(pid: u32) {
    // SAFETY: a handle with suspend access, from `each_thread`.
    each_thread(pid, |thread| unsafe { SuspendThread(thread) });
}

/// Resumes every thread of process `pid` that [`suspend`] suspended.
fn resume(pid: u32) {
    // SAFETY: a handle with resume access, from `each_thread`.
    each_thread(pid, |thread| unsafe { ResumeThread(thread) });
}

/// Calls `act`, which returns the thread's previous suspend count or
/// `u32::MAX` on failure, with a handle to each thread of process `pid`
/// opened with suspend and resume access.
fn each_thread(pid: u32, act: impl Fn(HANDLE) -> u32) {
    // SAFETY: a snapshot of the system's threads; the handle is closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }
        .expect("takes a snapshot of the threads");
    let mut entry = THREADENTRY32 {
        dwSize: u32::try_from(std::mem::size_of::<THREADENTRY32>()).expect("a small struct"),
        ..THREADENTRY32::default()
    };
    let mut acted = 0;
    // SAFETY: the snapshot just taken, and an entry whose size is set.
    let mut more = unsafe { Thread32First(snapshot, &raw mut entry) }.is_ok();
    while more {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: opening a thread by id; the handle is closed below.
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) }
                .expect("opens the host's thread");
            let previous = act(thread);
            assert_ne!(previous, u32::MAX, "suspends or resumes the host's thread");
            acted += 1;
            // SAFETY: the handle opened above, closed once.
            unsafe { CloseHandle(thread) }.expect("closes the thread handle");
        }
        // SAFETY: as for `Thread32First`.
        more = unsafe { Thread32Next(snapshot, &raw mut entry) }.is_ok();
    }
    // SAFETY: the snapshot handle, closed once.
    unsafe { CloseHandle(snapshot) }.expect("closes the snapshot");
    assert!(acted > 0, "the host has threads");
}

/// A sink that ends `host` the first time the driver, waiting for the
/// host's first answer, asks whether the utterance was cancelled, and
/// collects everything relayed.
struct EndsTheHost {
    host: u32,
    ended: Cell<bool>,
    received: Vec<Received>,
}

impl SynthSink for EndsTheHost {
    fn push_pcm(&mut self, _format: PcmFormat, samples: &[i16]) -> ControlFlow<()> {
        self.received.push(Received::Audio(samples.to_vec()));
        ControlFlow::Continue(())
    }

    fn index_reached(&mut self, mark: IndexMark) {
        self.received.push(Received::Mark(mark));
    }

    fn is_cancelled(&self) -> bool {
        if !self.ended.replace(true) {
            kill(self.host);
        }
        false
    }
}

/// A request that reaches a host as it dies, before anything of the
/// utterance was relayed, is sent once more, to a new host, and the
/// utterance is spoken whole. The host is alive and has sent nothing when
/// the request goes out, so the request reaches it; it is suspended, so it
/// answers nothing, and it is ended while the driver waits for its first
/// answer. The utterance is then exactly a new host's first utterance of
/// the same text.
#[test]
fn an_utterance_sent_to_a_dying_host_is_sent_again_to_a_new_one() {
    let espeak = || {
        HostedSynth::start(
            host_exe(),
            SynthId::new("espeak"),
            verbatim_recording::recorder::unrecorded(),
            None,
        )
        .expect("the host starts")
    };
    let mut synth = espeak();
    let first_pid = synth.process_id().expect("a host is running");
    suspend(first_pid);
    let mut sink = EndsTheHost {
        host: first_pid,
        ended: Cell::new(false),
        received: Vec::new(),
    };
    synth
        .speak(&sequence(1, text("hello")), &mut sink)
        .expect("the utterance is spoken");
    assert!(sink.ended.get(), "the host was ended during the request");
    let second_pid = synth.process_id().expect("a new host is running");
    assert_ne!(second_pid, first_pid);
    assert!(
        samples(&sink.received) == samples(&spoken(&mut espeak(), 1, text("hello"))),
        "the utterance is a new host's first utterance of the same text"
    );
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
#[test]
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
