//! The log's setup and writer (`docs/design/logging-latency.md`, sections
//! 3.3 to 3.5). A test of a whole process runs this test binary again as
//! the child, naming its case in `CHILD`.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{
    BATCH, BOUND, Chosen, Counts, FolderMiss, Judged, LogFolder, Passed, ProcessName, ToWriter,
    finish, finish_on, send, start, start_writing, write,
};
use verbatim_log::{Category, Level, LevelSetting, Line, LineKind};

/// The variable naming the case a child runs.
const CHILD: &str = "VERBATIM_LOG_TEST_CHILD";

/// A sink that records each write, in order.
struct Recorder {
    did: Arc<Mutex<Vec<Vec<u8>>>>,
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

fn line(text: &str) -> ToWriter {
    ToWriter::Line {
        bytes: text.as_bytes().to_vec(),
        judged: Judged::No,
    }
}

fn judged(text: &str) -> ToWriter {
    ToWriter::Line {
        bytes: text.as_bytes().to_vec(),
        judged: Judged::Yes,
    }
}

/// Runs a writer over what `inputs` queue before it starts, with a cap of
/// `cap`, until it finishes; what it did, as text, and its answer.
fn written(inputs: Vec<ToWriter>, cap: usize) -> (Vec<String>, u64) {
    let (sender, inbox) = channel();
    for input in inputs {
        sender.send(input).unwrap();
    }
    let did = Arc::new(Mutex::new(Vec::new()));
    let sink = Recorder {
        did: Arc::clone(&did),
    };
    let counts = Arc::new(Counts::default());
    let writer_counts = Arc::clone(&counts);
    let writer = std::thread::spawn(move || {
        write(&inbox, sink, (&writer_counts, cap, &name()));
    });
    let finished = finish_on(&sender).expect("the writer answers");
    writer.join().unwrap();
    let did = did.lock().unwrap().clone();
    let text = did
        .into_iter()
        .map(|bytes| String::from_utf8(bytes).unwrap());
    (text.collect(), finished.dropped)
}

/// A process's name.
fn name() -> ProcessName {
    ProcessName::parse("test-1").unwrap()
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

/// Past the cap, ordinary lines go, counted, with one warning, and judged
/// lines stay.
#[test]
fn past_the_cap_ordinary_lines_go_and_judged_lines_stay() {
    let inputs = vec![
        line("first 60 bytes......................................\n"),
        line("over the cap........................................\n"),
        judged("a defect............................................\n"),
        line("over the cap again\n"),
    ];
    let (did, dropped) = written(inputs, 100);
    assert_eq!(dropped, 2);
    let did: Vec<String> = did.iter().map(|text| untimed(text)).collect();
    assert_eq!(
        did,
        [
            "first 60 bytes......................................\n\
             <time> test-1 warning general [-] the log reached its cap of 100 bytes; ordinary lines are dropped from here\n\
             a defect............................................\n",
            "<time> test-1 info general [-] the log ends dropped=2\n",
        ]
    );
}

/// `Finish` writes what was queued before it, then the end's line.
#[test]
fn finish_writes_what_was_queued() {
    let (did, _) = written(vec![line("one\n"), judged("two\n")], usize::MAX);
    assert_eq!(did.len(), 2, "{did:?}");
    assert_eq!(did[0], "one\ntwo\n");
    assert!(
        did[1].ends_with(" test-1 info general [-] the log ends dropped=0\n"),
        "{did:?}"
    );
}

/// A line longer than a batch is written whole and alone, and the lines
/// after it in the next write.
#[test]
fn a_line_over_a_batch_is_written_whole_and_alone() {
    let long = format!("{}\n", "x".repeat(BATCH + 100));
    let (did, _) = written(vec![line(&long), line("after\n")], usize::MAX);
    assert_eq!(did[0], long);
    assert_eq!(did[1], "after\n");
}

/// Past the bound, an ordinary line is dropped as it is sent, and a
/// judged one still queued.
#[test]
fn past_the_bound_ordinary_lines_are_dropped_as_sent() {
    let (sender, inbox) = channel::<ToWriter>();
    let counts = Counts::default();
    counts
        .queued
        .store(BOUND - 2, std::sync::atomic::Ordering::Relaxed);
    send(&sender, &counts, b"ordinary\n".to_vec(), Judged::No);
    send(&sender, &counts, b"judged\n".to_vec(), Judged::Yes);
    assert_eq!(counts.dropped(), 1);
    let queued: Vec<_> = inbox.try_iter().collect();
    assert!(
        matches!(
            &queued[..],
            [ToWriter::Line {
                judged: Judged::Yes,
                ..
            }]
        ),
        "{queued:?}"
    );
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

/// A writer that panicked answers no `Finish`, and the end goes on rather
/// than wait.
#[test]
fn a_finish_after_the_writer_panicked_does_not_wait() {
    let (sender, inbox) = channel();
    sender.send(line("one\n")).unwrap();
    let writer = std::thread::spawn(move || {
        let counts = Counts::default();
        write(&inbox, Panics, (&counts, usize::MAX, &name()));
    });
    assert!(writer.join().is_err());
    let (answered, answer) = channel();
    std::thread::spawn(move || answered.send(finish_on(&sender)));
    let finished = answer.recv_timeout(Duration::from_secs(30));
    assert_eq!(finished, Ok(None));
}

/// A sink whose every write fails, as a closed standard error's does.
struct Fails;

impl Write for Fails {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("refused on purpose"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A batch whose write fails counts each of its lines dropped.
#[test]
fn a_failed_write_drops_every_line_of_its_batch() {
    let (sender, inbox) = channel();
    for text in ["one\n", "two\n", "three\n"] {
        sender.send(line(text)).unwrap();
    }
    let writer = std::thread::spawn(move || {
        let counts = Counts::default();
        write(&inbox, Fails, (&counts, usize::MAX, &name()));
    });
    let finished = finish_on(&sender).expect("the writer answers");
    writer.join().unwrap();
    assert_eq!(finished.dropped, 3);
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
    use tracing_subscriber::layer::SubscriberExt as _;
    let sink = Shared::default();
    let written = sink.clone();
    let lines = tracing_subscriber::fmt::layer()
        .event_format(super::format::Form { process: name() })
        .with_writer(move || written.clone());
    let subscriber = tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new(filter))
        .with(lines);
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

/// With the judged lines added, every filter writes every defect and every
/// fallback, whatever else it writes: a category's detail alone, the
/// measuring filter, none, one that turns everything off, and ones that turn
/// the judged lines off by name.
#[test]
fn every_filter_with_the_judged_lines_writes_them() {
    let all: Vec<String> = Category::ALL
        .iter()
        .map(|category| category.word().to_owned())
        .collect();
    for filter in [
        "verbatim::uia=trace",
        "warn,verbatim=info",
        "",
        "off",
        "warn,verbatim=debug,verbatim::defect=off,verbatim::uia_classic_fallback=off",
        "verbatim::defect::uia=off,verbatim::uia_classic_fallback::uia=off",
    ] {
        let mut written = written_with(&verbatim_log::with_judged(filter));
        written.retain(|(word, _)| ["defect", "uia-classic-fallback"].contains(word));
        assert_eq!(
            written,
            [
                ("defect", all.clone()),
                ("uia-classic-fallback", vec!["uia".to_owned()])
            ],
            "{filter}"
        );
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
    let uia = format!(
        "{},{}=trace",
        Level::Debug.filter(),
        Category::Uia.target(LineKind::Debug)
    );
    assert_eq!(
        written_with(&uia),
        debug(vec!["uia".to_owned(), "general".to_owned()])
    );
}

/// The writer each event asks for, kept as its kind and whether a bound may
/// drop its line.
#[derive(Clone, Default)]
struct Judging(Arc<Mutex<Vec<(LineKind, Judged)>>>);

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Judging {
    type Writer = std::io::Sink;

    fn make_writer(&'a self) -> std::io::Sink {
        std::io::sink()
    }

    fn make_writer_for(&'a self, meta: &tracing::Metadata<'_>) -> std::io::Sink {
        let judged = super::ToChannel.make_writer_for(meta).judged;
        self.0.lock().unwrap().push((LineKind::of(meta).0, judged));
        std::io::sink()
    }
}

/// No bound drops a line the harness judges, a defect's and a UI Automation
/// fallback's, and one may drop any other.
#[test]
fn no_bound_drops_a_defect_or_a_fallback() {
    use tracing_subscriber::layer::SubscriberExt as _;
    let judging = Judging::default();
    let lines = tracing_subscriber::fmt::layer().with_writer(judging.clone());
    let subscriber = tracing_subscriber::registry().with(lines);
    tracing::subscriber::with_default(subscriber, log_one_of_each);
    let seen = judging.0.lock().unwrap();
    for kind in LineKind::ALL {
        let judged = match kind {
            LineKind::Defect | LineKind::UiaClassicFallback => Judged::Yes,
            LineKind::Error
            | LineKind::Warning
            | LineKind::Info
            | LineKind::DebugWarning
            | LineKind::InputOutput
            | LineKind::Debug => Judged::No,
        };
        let mut of_kind = seen.iter().filter(|(seen, _)| *seen == kind).peekable();
        assert!(of_kind.peek().is_some(), "{kind:?} is logged");
        assert!(of_kind.all(|(_, seen)| *seen == judged), "{kind:?}");
    }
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
        verbatim_log::io!(Category::Speech, trace = 17_u64, "speaking {said:?}");
        let none: Option<u64> = None;
        verbatim_log::info!(Category::General, trace = none, text = %"one\r\ntwo\u{1b}[2m", "a\nb");
    });
    assert_eq!(
        untimed(&text),
        "<time> test-1 debug-warning uia [-] a property's read failed; it is sent as failed id=\"Description\" why=Busy\n\
         <time> test-1 input-output speech [17] speaking \"Encoding: combo box\"\n\
         <time> test-1 info general [-] a\\nb text=one\\r\\ntwo\\u{1b}[2m\n"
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
    for refused in ["", "a b", "a/b", "a\\b", "a\n"] {
        assert_eq!(ProcessName::parse(refused), None, "{refused:?}");
    }
    let seven = std::num::NonZeroU64::new(7).unwrap();
    let outpost = ProcessName::outpost(seven);
    assert_eq!(outpost.as_str(), "outpost-7");
    assert_eq!(ProcessName::parse("outpost-7"), Some(outpost));
    assert_eq!(ProcessName::synth("a b").as_str(), "synth-a_b");
}

/// Whether the harness's defect check fails a run on `line`, as
/// `verbatim-e2e`'s `defect_lines` matches.
fn is_judged_defect(line: &str) -> bool {
    Line::parse(line).is_some_and(|line| line.head.kind == LineKind::Defect)
        || line.contains("' panicked at ")
}

/// The panic line's form is the one the check matches, and the form the
/// hooks wrote before is not.
#[test]
fn the_panic_lines_form_is_the_one_the_defect_check_matches() {
    let old = "verbatim-test panicked: panicked at src\\log.rs:1:1:\non purpose";
    assert!(!is_judged_defect(old.lines().next().unwrap()));
    let output = child("panic");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let line = stderr
        .lines()
        .find(|line| line.contains("thread 'verbatim-test'"))
        .unwrap_or_else(|| panic!("no panic line: {stderr}"));
    assert!(is_judged_defect(line), "{line}");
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

/// A process that ends on a defect, deliberately, has its defect line in
/// its log.
#[test]
fn a_deliberate_end_at_a_defect_writes_its_defect_line() {
    let output = child("defect");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let line = stderr
        .lines()
        .find(|line| line.contains("a defect on purpose"));
    assert!(line.is_some_and(is_judged_defect), "{stderr}");
    assert!(stderr.contains("the log ends dropped=0"), "{stderr}");
    assert_eq!(output.status.code(), Some(4));
}

/// An error logged runs the error hook on its thread, Core's error sound;
/// with the log filtered off, it does not.
#[test]
fn an_error_runs_the_hook_unless_the_log_is_off() {
    assert_eq!(child("error").status.code(), Some(5));
    assert_eq!(child("off").status.code(), Some(6));
}

/// Runs this test binary again as a child running `case`, and gives what
/// it wrote and how it ended, failing if it runs 60 seconds.
fn child(case: &str) -> Output {
    let exe = std::env::current_exe().unwrap();
    let child = Command::new(exe)
        .args([
            "--exact",
            "log::tests::run_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, case)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (ended, end) = channel();
    std::thread::spawn(move || ended.send(child.wait_with_output()));
    end.recv_timeout(Duration::from_secs(60))
        .expect("the child ends")
        .unwrap()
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
            start(name(), None, info()).unwrap();
            let panics = std::thread::Builder::new()
                .name("verbatim-test".to_owned())
                .spawn(|| panic!("on purpose"))
                .unwrap();
            let _ = panics.join();
        }
        "writer" => {
            start_writing(name(), None, info(), Panics).unwrap();
            verbatim_log::info!(Category::General, "a line the writer panics on");
            // Were the hook not to end the process, the end would not wait.
            finish(verbatim_recording::recorder::quit());
            crate::child::end_without_detach(0);
        }
        "defect" => {
            start(name(), None, info()).unwrap();
            verbatim_log::defect!(Category::General, "a defect on purpose");
            finish(verbatim_recording::recorder::quit());
            crate::child::end_without_detach(4);
        }
        "error" | "off" => {
            static HOOKED: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            let level = if case == "off" {
                Level::Disabled
            } else {
                Level::Info
            };
            start(name(), None, Chosen::of(None, &LevelSetting::Known(level))).unwrap();
            super::on_error(|| HOOKED.store(true, std::sync::atomic::Ordering::Relaxed));
            verbatim_log::error!(Category::General, "an error on purpose");
            finish(verbatim_recording::recorder::quit());
            let hooked = HOOKED.load(std::sync::atomic::Ordering::Relaxed);
            crate::child::end_without_detach(if hooked { 5 } else { 6 });
        }
        other => panic!("no case {other}"),
    }
}
