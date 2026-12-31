//! The log's setup and writer (ADR 0011, "Logging and latency"). A test of a whole process runs this test binary again as
//! the child, naming its case in `CHILD`.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{
    Chosen, FolderMiss, LINES, LogFolder, Passed, ProcessName, Writer, finish, start, start_writing,
};
use verbatim_log::{Category, Level, LevelSetting, Line, LineKind, Selection, SpanKind};
use verbatim_model::{Origin, TraceId};

/// The variable naming the case a child runs.
const CHILD: &str = "VERBATIM_LOG_TEST_CHILD";

/// The variable naming the folder of the child that redirects its standard
/// error.
const FOLDER: &str = "VERBATIM_LOG_TEST_FOLDER";

/// The writes a sink was given, in order.
type Writes = Arc<Mutex<Vec<Vec<u8>>>>;

/// A sink that records each write, in order.
struct Recorder {
    did: Writes,
}

impl Write for Recorder {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.did.lock().unwrap().push(bytes.to_vec());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Writer {
    /// Queues `text` as a formatted line.
    fn line(&self, text: &str) {
        self.lines.clone().write_all(text.as_bytes()).unwrap();
    }
}

/// A writer of `limit` lines to a [`Recorder`], and what it writes.
fn recording(limit: usize) -> (Writer, Writes) {
    let did = Arc::new(Mutex::new(Vec::new()));
    let sink = Recorder {
        did: Arc::clone(&did),
    };
    (Writer::new(name(), limit, sink), did)
}

/// The writes of `did`, as text.
fn texts(did: &Mutex<Vec<Vec<u8>>>) -> Vec<String> {
    let did = did.lock().unwrap();
    did.iter()
        .map(|bytes| String::from_utf8(bytes.clone()).unwrap())
        .collect()
}

/// A process's name.
fn name() -> ProcessName {
    ProcessName::outpost(std::num::NonZeroU64::MIN)
}

/// `text` with the leading UTC time of each line of the log's form written
/// `<time>`.
fn untimed(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| match Line::parse(line) {
            Some(parsed) => {
                let time = parsed.head.time;
                assert_eq!(time.len(), 27, "microseconds: {line}");
                assert!(time.starts_with("20") && time.ends_with('Z'), "{line}");
                line.replacen(time, "<time>", 1)
            }
            None => line.to_owned(),
        })
        .collect()
}

/// The end writes what was queued, each line in one write of its own, then
/// the closing line; a second end writes nothing.
#[test]
fn the_end_writes_each_queued_line_whole_then_the_closing_line() {
    let (writer, did) = recording(LINES);
    let long = format!("{}\n", "x".repeat(200_000));
    writer.line("one\n");
    writer.line(&long);
    writer.finish();
    writer.finish();
    let did = texts(&did);
    assert_eq!(did.len(), 3, "{did:?}");
    assert_eq!(did[..2], ["one\n".to_owned(), long]);
    assert_eq!(
        untimed(&did[2]),
        "<time> outpost-1 info general [-] the log ends dropped=0\n"
    );
}

/// A sink whose every write waits until the test lets it go, first saying
/// it has begun.
struct Waits {
    begun: Sender<()>,
    go: Receiver<()>,
    sink: Recorder,
}

impl Write for Waits {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let _ = self.begun.send(());
        // Closed once the test lets every later write go.
        let _ = self.go.recv();
        self.sink.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A writer of two lines whose sink waits, with its first line begun: what
/// it writes, and the end that lets its writes go as it drops.
fn waiting() -> (Writer, Writes, Sender<()>) {
    let did = Arc::new(Mutex::new(Vec::new()));
    let ((begun, first), (release, go)) = (channel(), channel());
    let sink = Waits {
        begun,
        go,
        sink: Recorder {
            did: Arc::clone(&did),
        },
    };
    let writer = Writer::new(name(), 2, sink);
    writer.line("begun\n");
    first
        .recv_timeout(Duration::from_secs(10))
        .expect("the write begins");
    (writer, did, release)
}

/// A line that finds the queue full is dropped and counted, whatever it
/// says, the logging thread waiting for nothing, and the closing line gives
/// the count.
#[test]
fn a_line_that_finds_the_queue_full_is_dropped_and_counted() {
    let (writer, did, release) = waiting();
    for text in ["two\n", "three\n", "four\n", "five\n"] {
        writer.line(text);
    }
    assert_eq!(writer.dropped(), 2);
    drop(release);
    // The end queues its line only once there is room.
    let until = Instant::now() + Duration::from_secs(10);
    while did.lock().unwrap().len() < 3 {
        assert!(Instant::now() < until, "the queued lines are written");
        std::thread::yield_now();
    }
    writer.finish();
    let did = texts(&did);
    assert_eq!(did[..3], ["begun\n", "two\n", "three\n"]);
    assert!(did[3].ends_with(" the log ends dropped=2\n"), "{did:?}");
}

/// The end gives up on a write that blocks, within a bound the test leaves
/// far above the crate's, and the log has no closing line.
#[test]
fn the_end_does_not_wait_for_a_write_that_blocks() {
    let (writer, did, release) = waiting();
    let (ended, end) = channel();
    std::thread::spawn(move || {
        writer.finish();
        ended.send(())
    });
    assert_eq!(end.recv_timeout(Duration::from_secs(10)), Ok(()));
    assert_eq!(texts(&did), Vec::<String>::new());
    drop(release);
}

/// A sink that panics, as a writer's write could.
struct Panics;

impl Write for Panics {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        panic!("the writer panics on purpose")
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A writer that panicked is not waited for by the end.
#[test]
fn an_end_after_the_writer_panicked_does_not_wait() {
    let writer = Writer::new(name(), LINES, Panics);
    writer.line("one\n");
    let (ended, end) = channel();
    std::thread::spawn(move || {
        writer.finish();
        ended.send(())
    });
    assert_eq!(end.recv_timeout(Duration::from_secs(10)), Ok(()));
}

/// A sink whose first two writes fail, as a full disk's do until there is
/// room.
struct FailsTwice {
    left: u32,
    sink: Recorder,
}

impl Write for FailsTwice {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.left > 0 {
            self.left -= 1;
            return Err(std::io::Error::other("refused on purpose"));
        }
        self.sink.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A line whose write fails is counted with those dropped, and the writer
/// goes on.
#[test]
fn a_line_whose_write_fails_is_counted() {
    let did = Arc::new(Mutex::new(Vec::new()));
    let sink = FailsTwice {
        left: 2,
        sink: Recorder {
            did: Arc::clone(&did),
        },
    };
    let writer = Writer::new(name(), LINES, sink);
    for text in ["one\n", "two\n", "three\n"] {
        writer.line(text);
    }
    let until = Instant::now() + Duration::from_secs(10);
    while did.lock().unwrap().is_empty() {
        assert!(Instant::now() < until, "the third line is written");
        std::thread::yield_now();
    }
    writer.finish();
    let did = texts(&did);
    assert_eq!(did[0], "three\n");
    assert!(did[1].ends_with(" the log ends dropped=2\n"), "{did:?}");
}

/// Several processes append to one file, as the guardian, Core and the
/// recording process do, each making the file its standard error, and no line is
/// split or lost; and it can be read meanwhile.
#[test]
fn several_processes_lines_in_one_file_stay_whole() {
    const EACH: usize = 2_000;
    let folder = verbatim_test_temp::TempFolder::new("log-one-file");
    let path = folder.path().join(verbatim_log::VERBATIM_LOG);
    let children: Vec<_> = (0..3)
        .map(|_| {
            let mut child = child_command("many");
            child.env(FOLDER, folder.path()).stderr(Stdio::null());
            child.spawn().unwrap()
        })
        .collect();
    let until = Instant::now() + Duration::from_secs(10);
    while let Err(error) = std::fs::read(&path) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::NotFound,
            "read while written"
        );
        assert!(Instant::now() < until, "no child made the file");
        std::thread::yield_now();
    }
    for child in children {
        let pid = child.id();
        assert_eq!(output(child).status.code(), Some(0), "{pid}");
    }
    let text = std::fs::read_to_string(&path).unwrap();
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for line in text.lines() {
        let parsed = Line::parse(line).unwrap_or_else(|| panic!("a split line: {line:?}"));
        if parsed.said.starts_with("the log ends") {
            assert!(line.ends_with(" dropped=0"), "{line}");
            continue;
        }
        let filler = parsed.said.rsplit('=').next().unwrap();
        assert_eq!(filler, "y".repeat(filler.len()), "a split line: {line:?}");
        *counts.entry(parsed.head.process.to_owned()).or_default() += 1;
    }
    let counts: Vec<usize> = counts.into_values().collect();
    assert_eq!(counts, [EACH; 3]);
}

/// The log's file takes over the process's standard error: its log, its
/// `report_error!` lines and its panic line are there, its own standard
/// error has only what came before, and a child given its standard error
/// writes there too.
#[test]
fn standard_error_becomes_the_launch_s_log_file() {
    let folder = verbatim_test_temp::TempFolder::new("log-standard-error");
    let mut command = child_command("redirected");
    command.env(FOLDER, folder.path()).stderr(Stdio::piped());
    let output = output(command.spawn().unwrap());
    let given = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(3), "{given}");
    assert!(given.contains("before the file"), "{given}");
    assert!(!given.contains("after the file"), "{given}");
    let log = std::fs::read_to_string(folder.path().join(verbatim_log::VERBATIM_LOG)).unwrap();
    for wanted in [
        "a line after the file",
        "an error after the file",
        "' panicked at ",
        "a child after the file",
    ] {
        assert!(log.contains(wanted), "{wanted}: {log}");
    }
}

/// The launch folder's variable: `folder:` and a path, or `unmade`.
#[test]
fn the_folder_variable_parses_its_two_forms_alone() {
    let folder = LogFolder::Folder(PathBuf::from(r"C:\Verbatim\logs\40"));
    assert_eq!(LogFolder::parse(Some(folder.value())), Ok(folder));
    let unmade = LogFolder::Unmade;
    assert_eq!(LogFolder::parse(Some(unmade.value())), Ok(unmade));
    assert_eq!(LogFolder::parse(None), Err(FolderMiss::Missing));
    for malformed in [r"C:\Verbatim\logs\40", "folder:", "Unmade", ""] {
        let value = OsString::from(malformed);
        assert_eq!(
            LogFolder::parse(Some(value.clone())),
            Err(FolderMiss::Malformed(value))
        );
    }
}

/// `RUST_LOG` wins when it is a filter; a malformed one is passed over for
/// the settings' level, and a level of no name for `info`, each kept to be
/// warned of.
#[test]
fn a_malformed_filter_and_an_unknown_level_are_passed_over_and_kept() {
    let rust_log = |text: &str| Some(text.to_owned());
    let known = LevelSetting::Known(Level::InputOutput);
    let unknown = LevelSetting::Unknown("loud".to_owned());
    let info = Level::Info.filter();

    let chosen = Chosen::of(rust_log("verbatim=trace"), &unknown);
    assert_eq!(chosen.text(), "verbatim=trace");
    assert_eq!(chosen.passed, []);

    let chosen = Chosen::of(None, &known);
    assert_eq!(chosen.text(), Level::InputOutput.filter());
    assert_eq!(chosen.passed, []);

    let chosen = Chosen::of(rust_log("verbatim=loud"), &known);
    assert_eq!(chosen.text(), Level::InputOutput.filter());
    assert!(matches!(
        &chosen.passed[..],
        [Passed::RustLog { text, .. }] if text == "verbatim=loud"
    ));

    let chosen = Chosen::of(None, &unknown);
    assert_eq!(chosen.text(), info);
    assert_eq!(
        chosen.passed,
        [Passed::LogLevel {
            text: "loud".to_owned()
        }]
    );
}

/// A sink of formatted lines, one buffer for all.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What `work` logs, as `name()` writes it with `filter`.
fn logged(filter: &str, work: impl FnOnce()) -> String {
    let sink = Shared::default();
    let written = sink.clone();
    let chosen = Chosen::of(Some(filter.to_owned()), &LevelSetting::default());
    let subscriber = super::subscriber(name(), chosen.filter, move || written.clone());
    tracing::subscriber::with_default(subscriber, work);
    let bytes = sink.0.lock().unwrap().clone();
    String::from_utf8(bytes).unwrap()
}

/// One line of each call, in each category.
macro_rules! one_of_each {
    ($($category:ident)+) => {
        $(
            verbatim_log::defect!(Category::$category, "a line");
            verbatim_log::error!(Category::$category, "a line");
            verbatim_log::warning!(Category::$category, "a line");
            verbatim_log::info!(Category::$category, "a line");
            verbatim_log::handled!(Category::$category, "a line");
            verbatim_log::io!(Category::$category, "a line");
            verbatim_log::debug!(Category::$category, "a line");
        )+
        verbatim_log::uia_classic_fallback!("a line");
        verbatim_log::latency!("a line");
    };
}

fn log_one_of_each() {
    one_of_each!(
        Uia Msaa Events Speech Synthesizers Audio Gui Keyboard Processes Control Recording General
    );
}

/// The words of the lines written with `filter`, each with the categories
/// it was written in.
fn written_with(filter: &str) -> Vec<(&'static str, Vec<String>)> {
    let text = logged(filter, log_one_of_each);
    let lines: Vec<_> = text
        .lines()
        .map(|line| Line::parse(line).unwrap())
        .collect();
    LineKind::ALL
        .into_iter()
        .map(|kind| {
            let about = lines.iter().filter(|line| line.head.kind == kind);
            (
                kind.word(),
                about.map(|line| line.head.about.to_owned()).collect(),
            )
        })
        .filter(|(_, about): &(_, Vec<_>)| !about.is_empty())
        .collect()
}

/// The harness launches with every defect and every fallback written at every
/// level, `disabled` included, and with a category switched on.
#[test]
fn every_selection_with_the_judged_lines_writes_them() {
    let all: Vec<String> = Category::ALL
        .iter()
        .map(|category| category.word().to_owned())
        .collect();
    let levels = Level::ALL.map(Selection::Level);
    for selection in levels.into_iter().chain([debug_of_uia()]) {
        let mut written = written_with(&selection.filter_with_judged());
        // The facts its checks read, among what the level itself writes.
        let (category, kind) = verbatim_log::READ;
        let about = written.iter().find(|(word, _)| *word == kind.word());
        assert!(
            about.is_some_and(|(_, about)| about.iter().any(|word| word == category.word())),
            "{selection:?}: {written:?}"
        );
        // Nothing the level writes is lost to them.
        for (word, about) in written_with(&selection.filter()) {
            let kept = written.iter().find(|(kept, _)| *kept == word);
            assert!(
                kept.is_some_and(|(_, kept)| about.iter().all(|word| kept.contains(word))),
                "{selection:?}: {word}"
            );
        }
        written.retain(|(word, _)| ["defect", "uia-classic-fallback"].contains(word));
        assert_eq!(
            written,
            [
                ("defect", all.clone()),
                ("uia-classic-fallback", vec!["uia".to_owned()])
            ],
            "{selection:?}"
        );
    }
}

/// `debug` with UI Automation's routine detail switched on.
fn debug_of_uia() -> Selection {
    Selection::DebugOf {
        first: Category::Uia,
        rest: Vec::new(),
    }
}

/// Each level writes the calls it names in every category, but routine
/// detail, which `debug` writes in `General` alone until a category is
/// switched on.
#[test]
fn each_level_writes_its_calls() {
    let all = || -> Vec<String> {
        let words = Category::ALL.iter().map(|category| category.word());
        words.map(str::to_owned).collect()
    };
    let one = |word: &str| vec![word.to_owned()];
    let info = || {
        vec![
            ("defect", all()),
            ("error", all()),
            ("warning", all()),
            ("info", all()),
        ]
    };
    let handled = || {
        let mut lines = info();
        lines.push(("debug-warning", all()));
        lines.push(("uia-classic-fallback", one("uia")));
        lines
    };
    let io = || {
        let mut spoken = all();
        // The latency line.
        spoken.push("speech".to_owned());
        let mut lines = handled();
        lines.push(("input-output", spoken));
        lines
    };
    let debug = |about: Vec<String>| {
        let mut lines = io();
        lines.push(("debug", about));
        lines
    };
    assert_eq!(written_with(&Level::Disabled.filter()), []);
    assert_eq!(written_with(&Level::Info.filter()), info());
    assert_eq!(written_with(&Level::DebugWarning.filter()), handled());
    assert_eq!(written_with(&Level::InputOutput.filter()), io());
    assert_eq!(written_with(&Level::Debug.filter()), debug(one("general")));
    assert_eq!(
        written_with(&debug_of_uia().filter()),
        debug(vec!["uia".to_owned(), "general".to_owned()])
    );
}

/// The line's form: the trace id in its place, the message, then the
/// fields, and no text making two lines of one.
#[test]
fn a_line_has_the_one_form() {
    let text = logged(&Level::InputOutput.filter(), || {
        verbatim_log::handled!(
            Category::Uia,
            id = ?"Description",
            why = %"Busy",
            "a property's read failed; it is sent as failed"
        );
        let said = "Encoding: combo box";
        verbatim_log::under(SpanKind::Speech, trace(17), || {
            verbatim_log::io!(Category::Speech, "speaking {said:?}");
        });
        verbatim_log::info!(Category::General, text = %"one\r\ntwo\u{1b}[2m", "a\nb");
    });
    assert_eq!(
        untimed(&text),
        "<time> outpost-1 debug-warning uia [-] a property's read failed; it is sent as failed id=\"Description\" why=Busy\n\
         <time> outpost-1 input-output speech [core-1:17] speaking \"Encoding: combo box\"\n\
         <time> outpost-1 info general [-] a\\nb text=one\\r\\ntwo\\u{1b}[2m\n"
    );
}

/// The trace numbered `number` of Core's first generation.
fn trace(number: u64) -> TraceId {
    let number = std::num::NonZeroU64::new(number).unwrap();
    TraceId::new(Origin::Core(std::num::NonZeroU32::MIN), number)
}

/// A line under a span shows its trace at every level, and with a filter
/// of one category alone; with the log off, nothing is written.
#[test]
fn a_line_under_a_span_shows_its_trace_at_every_level() {
    let work = || {
        verbatim_log::under(SpanKind::Job, trace(17), log_one_of_each);
        log_one_of_each();
    };
    let levels = Level::ALL.map(Level::filter);
    let one = "verbatim::uia=trace".to_owned();
    for filter in levels.into_iter().chain([one]) {
        let text = logged(&filter, work);
        assert_eq!(text.is_empty(), filter == "off", "{filter}: {text}");
        let mut traces: Vec<_> = text
            .lines()
            .map(|line| Line::parse(line).unwrap().head.trace)
            .collect();
        let untraced = traces.split_off(traces.len() / 2);
        assert!(traces.iter().all(|trace| *trace == Some("core-1:17")));
        assert!(untraced.iter().all(Option::is_none), "{filter}: {text}");
    }
}

/// The innermost span names the trace, none opens no span, and a panic
/// leaves its span.
#[test]
fn the_innermost_span_names_a_lines_trace() {
    let line = || verbatim_log::info!(Category::General, "a line");
    let text = logged(&Level::Info.filter(), || {
        verbatim_log::under(SpanKind::Effect, trace(1), || {
            verbatim_log::under(SpanKind::Speech, trace(2), line);
            line();
            let panicked = std::panic::catch_unwind(|| {
                verbatim_log::under(SpanKind::Synthesis, trace(3), || panic!("on purpose"));
            });
            assert!(panicked.is_err());
            line();
        });
        verbatim_log::under(SpanKind::Event, None, line);
    });
    let traces = text
        .lines()
        .map(|line| Line::parse(line).unwrap().head.trace);
    assert_eq!(
        traces.collect::<Vec<_>>(),
        [Some("core-1:2"), Some("core-1:1"), Some("core-1:1"), None]
    );
}

/// A call whose line is off does not evaluate its arguments.
#[test]
fn a_line_that_is_off_evaluates_nothing() {
    let mut read = 0;
    let mut reading = || {
        read += 1;
        read
    };
    let text = logged(&Level::Info.filter(), || {
        verbatim_log::handled!(Category::Uia, read = reading(), "off");
        verbatim_log::io!(Category::Speech, "off {}", reading());
        verbatim_log::info!(Category::Uia, read = reading(), "on");
    });
    assert_eq!(read, 1, "{text}");
    assert!(text.ends_with("[-] on read=1\n"), "{text}");
}

/// A name is one word of a line and of a file's name.
#[test]
fn a_process_is_named_by_one_word() {
    let seven = std::num::NonZeroU64::new(7).unwrap();
    let outpost = ProcessName::outpost(seven);
    assert_eq!(outpost.as_str(), "outpost-7");
    assert_eq!(ProcessName::synth("a b").as_str(), "synth-a_b");
}

/// The panic line the hook writes is one the end-to-end suite's check fails a
/// run on.
#[test]
fn the_panic_lines_form_is_the_one_the_defect_check_matches() {
    let output = child("panic");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let line = stderr
        .lines()
        .find(|line| line.contains("thread 'verbatim-test'"))
        .unwrap_or_else(|| panic!("no panic line: {stderr}"));
    assert!(verbatim_log::states_a_defect(line), "{line}");
    assert!(
        line.starts_with("20"),
        "it begins with its UTC time: {line}"
    );
    assert!(stderr.contains("on purpose"), "{stderr}");
    assert_eq!(output.status.code(), Some(3));
}

/// A panic on the writer's thread ends its process with the panic line,
/// and nothing waits for the writer.
#[test]
fn a_panic_on_the_writer_ends_its_process_with_its_line() {
    let output = child("writer");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let line = stderr
        .lines()
        .find(|line| line.contains("thread 'verbatim-log' panicked at "));
    assert!(line.is_some(), "{stderr}");
    assert_eq!(output.status.code(), Some(3));
}

/// A process whose log is stalled, its queue full as its end begins, still
/// ends, within the writer's bound: here one whose standard output and error
/// are one pipe that nobody reads, as a reader's are one file. The crate's
/// own message of the end it gave up on would wait on that pipe for ever.
#[test]
fn an_end_with_a_stalled_log_and_a_full_queue_does_not_wait() {
    let (unread, written) = std::io::pipe().unwrap();
    let mut child = child_command("stalled")
        .stdout(written.try_clone().unwrap())
        .stderr(written)
        .spawn()
        .unwrap();
    let (ended, end) = channel();
    let process = child.id();
    let waiting = std::thread::spawn(move || {
        let _ = ended.send(child.wait());
    });
    let end = end.recv_timeout(Duration::from_secs(10));
    // Closing the pipe frees a child that still waits on it.
    drop(unread);
    waiting.join().unwrap();
    let end = end
        .unwrap_or_else(|_| panic!("process {process} did not end"))
        .unwrap();
    assert_eq!(end.code(), Some(7));
}

/// A process that ends on a defect, deliberately, has its defect line in
/// its log.
#[test]
fn a_deliberate_end_at_a_defect_writes_its_defect_line() {
    let output = child("defect");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let line = stderr
        .lines()
        .find(|line| line.contains("a defect on purpose"));
    assert!(line.is_some_and(verbatim_log::states_a_defect), "{stderr}");
    assert!(stderr.contains("the log ends dropped=0"), "{stderr}");
    assert_eq!(output.status.code(), Some(4));
}

/// An error logged runs the error hook on its thread, Core's error sound,
/// with the trace of its line, or none; with the log filtered off, it does
/// not.
#[test]
fn an_error_runs_the_hook_unless_the_log_is_off() {
    assert_eq!(child("error").status.code(), Some(5));
    assert_eq!(child("off").status.code(), Some(6));
}

/// Runs this test binary again as a child running `case`, and gives what
/// it wrote and how it ended, failing if it runs 10 seconds.
fn child(case: &str) -> Output {
    output(child_command(case).stderr(Stdio::piped()).spawn().unwrap())
}

/// The command of a child running `case`.
fn child_command(case: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "log::tests::run_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, case)
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    command
}

/// What `child` wrote and how it ended, failing if it runs 10 seconds.
fn output(child: std::process::Child) -> Output {
    let (ended, end) = channel();
    std::thread::spawn(move || ended.send(child.wait_with_output()));
    end.recv_timeout(Duration::from_secs(10))
        .expect("the child ends")
        .unwrap()
}

/// Makes the log file in the folder `FOLDER` names this child's standard error,
/// as the guardian, Core and the recording process do.
fn write_errors_to_folder() {
    let folder = std::env::var_os(FOLDER).unwrap();
    crate::write_errors_to(std::path::Path::new(&folder)).unwrap();
}

/// The default level's filter.
fn info() -> Chosen {
    Chosen::of(None, &LevelSetting::default())
}

/// The child's side: a case `CHILD` names, or nothing when the suite runs.
#[test]
fn run_child() {
    let Ok(case) = std::env::var(CHILD) else {
        return;
    };
    std::panic::set_hook(Box::new(|info| {
        super::write_panic_line(info);
        crate::child::end_without_detach(3);
    }));
    match case.as_str() {
        "panic" => {
            start(name(), None, info());
            let panics = std::thread::Builder::new()
                .name("verbatim-test".to_owned())
                .spawn(|| panic!("on purpose"))
                .unwrap();
            let _ = panics.join();
        }
        "writer" => {
            start_writing(name(), None, info(), Panics);
            verbatim_log::info!(Category::General, "a line the writer panics on");
            // Were the hook not to end the process, the end would not wait.
            finish(verbatim_recording::recorder::quit());
            crate::child::end_without_detach(0);
        }
        "defect" => {
            start(name(), None, info());
            verbatim_log::defect!(Category::General, "a defect on purpose");
            finish(verbatim_recording::recorder::quit());
            crate::child::end_without_detach(4);
        }
        "stalled" => {
            start(name(), None, info());
            for line in 0..LINES.saturating_add(10_000) {
                verbatim_log::info!(Category::General, line, "one of too many");
            }
            finish(verbatim_recording::recorder::quit());
            crate::child::end_without_detach(7);
        }
        "many" => {
            write_errors_to_folder();
            let process = ProcessName::synth(&std::process::id().to_string());
            start(process, None, info());
            // Of lengths that differ, one past a memory page.
            for line in 0..2_000 {
                let filler = "y".repeat(line % 7 * 900);
                verbatim_log::info!(Category::General, line, filler = %filler, "one of many");
            }
            finish(verbatim_recording::recorder::quit());
            crate::child::end_without_detach(0);
        }
        "redirected" => {
            crate::report_error!("before the file");
            write_errors_to_folder();
            start(name(), None, info());
            verbatim_log::info!(Category::General, "a line after the file");
            crate::report_error!("an error after the file");
            let child = Command::new("cmd.exe")
                .args(["/c", "echo a child after the file 1>&2"])
                .status();
            assert!(child.unwrap().success());
            finish(verbatim_recording::recorder::quit());
            panic!("on purpose");
        }
        "error" | "off" => {
            static HOOKED: Mutex<Vec<Option<TraceId>>> = Mutex::new(Vec::new());
            let level = if case == "off" {
                Level::Disabled
            } else {
                Level::Info
            };
            start(name(), None, Chosen::of(None, &LevelSetting::Known(level)));
            super::on_error(|trace| HOOKED.lock().unwrap().push(trace));
            let error = || verbatim_log::error!(Category::General, "an error on purpose");
            verbatim_log::under(SpanKind::Effect, trace(17), error);
            error();
            finish(verbatim_recording::recorder::quit());
            let hooked = HOOKED.lock().unwrap().clone();
            crate::child::end_without_detach(if hooked == [Some(trace(17)), None] {
                5
            } else if hooked.is_empty() {
                6
            } else {
                8
            });
        }
        other => panic!("no case {other}"),
    }
}
