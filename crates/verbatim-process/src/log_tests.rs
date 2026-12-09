//! The log's setup and writer (`docs/design/logging-latency.md`, sections
//! 3.3 to 3.5). A test of a whole process runs this test binary again as
//! the child, naming its case in `CHILD`.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{
    BATCH, BOUND, Chosen, Counts, Filter, FolderMiss, Judged, LogFolder, Source, ToWriter, finish,
    finish_on, send, start, start_writing, write,
};

/// The variable naming the case a child runs.
const CHILD: &str = "VERBATIM_LOG_TEST_CHILD";

/// What a test's writer did, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Did {
    Wrote(Vec<u8>),
    Served(u32),
}

/// A sink that records each write, and when `gate` is given, tells it of
/// each write and waits for its release before going on.
struct Recorder {
    did: Arc<Mutex<Vec<Did>>>,
    gate: Option<(Sender<()>, Receiver<()>)>,
}

impl Write for Recorder {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.did.lock().unwrap().push(Did::Wrote(bytes.to_vec()));
        if let Some((writing, released)) = &self.gate {
            // A test that has failed has stopped releasing.
            let _ = writing.send(());
            let _ = released.recv_timeout(Duration::from_secs(30));
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn line(text: &str) -> ToWriter<u32> {
    ToWriter::Line {
        bytes: text.as_bytes().to_vec(),
        judged: Judged::No,
    }
}

fn judged(text: &str) -> ToWriter<u32> {
    ToWriter::Line {
        bytes: text.as_bytes().to_vec(),
        judged: Judged::Yes,
    }
}

/// Runs a writer over what `inputs` queue before it starts, with a cap of
/// `cap`, until it finishes; what it did, as text, and its answer.
fn written(inputs: Vec<ToWriter<u32>>, cap: usize) -> (Vec<String>, u64) {
    let (sender, inbox) = channel();
    for input in inputs {
        sender.send(input).unwrap();
    }
    let did = Arc::new(Mutex::new(Vec::new()));
    let sink = Recorder {
        did: Arc::clone(&did),
        gate: None,
    };
    let counts = Arc::new(Counts::default());
    let served = Arc::clone(&did);
    let writer_counts = Arc::clone(&counts);
    let writer = std::thread::spawn(move || {
        let serve = |work| served.lock().unwrap().push(Did::Served(work));
        write(&inbox, sink, serve, (&writer_counts, cap));
    });
    let finished = finish_on(&sender).expect("the writer answers");
    writer.join().unwrap();
    let did = did.lock().unwrap().clone();
    let text = did.into_iter().map(|each| match each {
        Did::Wrote(bytes) => String::from_utf8(bytes).unwrap(),
        Did::Served(work) => format!("served {work}"),
    });
    (text.collect(), finished.dropped)
}

/// `text` with each line's leading UTC time, as the writer's own lines
/// begin, written `<time>`.
fn untimed(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| match line.split_once("Z  ") {
            Some((time, rest)) if time.len() == 26 && time.starts_with("20") => {
                format!("<time>  {rest}")
            }
            Some(_) | None => line.to_owned(),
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
             <time>  WARN verbatim::log: the log reached its cap of 100 bytes; ordinary lines are dropped from here\n\
             a defect............................................\n",
            "<time>  INFO verbatim::log: the log ends dropped=2\n",
        ]
    );
}

/// A segment request queued behind lines is served before any is written.
#[test]
fn a_segment_request_is_served_before_the_lines_ahead_of_it() {
    let inputs = vec![line("one\n"), line("two\n"), ToWriter::Segment(7)];
    let (did, dropped) = written(inputs, usize::MAX);
    assert_eq!(dropped, 0);
    assert_eq!(did[0], "served 7");
    assert_eq!(did[1], "one\ntwo\n");
}

/// `Finish` writes what was queued before it, then the end's line.
#[test]
fn finish_writes_what_was_queued() {
    let (did, _) = written(vec![line("one\n"), judged("two\n")], usize::MAX);
    assert_eq!(did.len(), 2, "{did:?}");
    assert_eq!(did[0], "one\ntwo\n");
    assert!(
        did[1].ends_with(" INFO verbatim::log: the log ends dropped=0\n"),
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

/// A segment request that arrives while a batch is written is served
/// before the next batch.
#[test]
fn a_segment_request_during_a_write_is_served_before_the_next() {
    let (sender, inbox) = channel();
    let half = format!("{}\n", "y".repeat(BATCH / 2 + 10));
    sender.send(line(&half)).unwrap();
    sender.send(line(&half)).unwrap();
    let did = Arc::new(Mutex::new(Vec::new()));
    let (writing, written_one) = channel();
    let (release, released) = channel();
    let sink = Recorder {
        did: Arc::clone(&did),
        gate: Some((writing, released)),
    };
    let served = Arc::clone(&did);
    let writer = std::thread::spawn(move || {
        let counts = Counts::default();
        let serve = |work| served.lock().unwrap().push(Did::Served(work));
        write(&inbox, sink, serve, (&counts, usize::MAX));
    });
    let wait = Duration::from_secs(30);
    written_one
        .recv_timeout(wait)
        .expect("the first batch is written");
    sender.send(ToWriter::Segment(9)).unwrap();
    release.send(()).unwrap();
    written_one
        .recv_timeout(wait)
        .expect("the second batch is written apart");
    release.send(()).unwrap();
    drop(sender);
    writer.join().unwrap();
    let did = did.lock().unwrap().clone();
    let half = half.into_bytes();
    let expected = [Did::Wrote(half.clone()), Did::Served(9), Did::Wrote(half)];
    assert_eq!(did, expected);
}

/// Past the bound, an ordinary line is dropped as it is sent, and a
/// judged one still queued.
#[test]
fn past_the_bound_ordinary_lines_are_dropped_as_sent() {
    let (sender, inbox) = channel::<ToWriter<u32>>();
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
        write(&inbox, Panics, |_: u32| {}, (&counts, usize::MAX));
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
        write(&inbox, Fails, |_: u32| {}, (&counts, usize::MAX));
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

/// A malformed filter is passed over for the next, and kept to be
/// warned of; with none that parses, `info`.
#[test]
fn a_malformed_filter_is_passed_over_and_kept_to_be_warned_of() {
    let malformed = Some(Filter::parse(Source::RustLog, "verbatim=loud"));
    let given = Some(Filter::parse(Source::Settings, "debug"));
    let chosen = Chosen::of([malformed, given]);
    assert_eq!(chosen.text(), "debug");
    assert!(matches!(
        &chosen.passed[..],
        [Filter::Malformed { source: Source::RustLog, text, .. }] if text == "verbatim=loud"
    ));
    let chosen = Chosen::of([Some(Filter::parse(Source::RustLog, "verbatim=loud"))]);
    assert_eq!((chosen.text(), chosen.passed.len()), ("info", 1));
}

/// Whether the harness's defect check fails a run on `line`, as
/// `verbatim-e2e`'s `defect_lines` matches.
fn is_judged_defect(line: &str) -> bool {
    line.contains(" verbatim::defect: ") || line.contains("' panicked at ")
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
            start(None, Chosen::of([])).unwrap();
            let panics = std::thread::Builder::new()
                .name("verbatim-test".to_owned())
                .spawn(|| panic!("on purpose"))
                .unwrap();
            let _ = panics.join();
        }
        "writer" => {
            start_writing(None, Chosen::of([]), Panics).unwrap();
            tracing::info!("a line the writer panics on");
            // Were the hook not to end the process, the end would not wait.
            finish();
            crate::child::end_without_detach(0);
        }
        "defect" => {
            start(None, Chosen::of([])).unwrap();
            tracing::error!(target: verbatim_model::DEFECT_TARGET, "a defect on purpose");
            finish();
            crate::child::end_without_detach(4);
        }
        "error" | "off" => {
            static HOOKED: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            let filter = if case == "off" { "off" } else { "info" };
            start(
                None,
                Chosen::of([Some(Filter::parse(Source::RustLog, filter))]),
            )
            .unwrap();
            super::on_error(|| HOOKED.store(true, std::sync::atomic::Ordering::Relaxed));
            tracing::error!("an error on purpose");
            finish();
            let hooked = HOOKED.load(std::sync::atomic::Ordering::Relaxed);
            crate::child::end_without_detach(if hooked { 5 } else { 6 });
        }
        other => panic!("no case {other}"),
    }
}
