//! One logging setup in every process of the rewrite
//! (`docs/design/logging-latency.md`, section 3): the filter, the launch's
//! log folder, the writer thread `verbatim-log`, the end that writes what
//! is queued ([`finish`]), and the panic line ([`write_panic_line`]).
//!
//! The thread that logs formats its line and sends it to the writer, the
//! one thread that writes standard error, so no root blocks on a write. A
//! line on the defect or remote-fallback target is judged by the harness,
//! so it is never dropped; past [`CAP`] written or [`BOUND`] queued, an
//! ordinary line is dropped and counted, and the count is in the line a
//! deliberate end writes.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};

use tracing::{Level, Metadata, Subscriber};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::{FormatTime, SystemTime};
use tracing_subscriber::layer::{Context, SubscriberExt as _};
use tracing_subscriber::util::SubscriberInitExt as _;
use verbatim_model::{DEFECT_TARGET, REMOTE_FALLBACK_TARGET};

/// The most a process's log takes of ordinary lines in its life.
pub const CAP: usize = 64 << 20;

/// The most bytes of ordinary lines queued for the writer and not yet
/// written.
pub const BOUND: usize = 64 << 20;

/// The most one write takes, unless one line is longer: a segment request
/// waits for at most one write.
pub const BATCH: usize = 64 << 10;

/// The environment variable the guardian hands Core the launch's log
/// folder in (`docs/design/logging-latency.md`, section 3.3).
pub const FOLDER_VARIABLE: &str = "VERBATIM_LOG_FOLDER";

/// The writer's thread's name.
pub const WRITER_THREAD: &str = "verbatim-log";

/// Whether the harness judges a line, which no bound drops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judged {
    /// The defect or remote-fallback target's.
    Yes,
    /// Any other.
    No,
}

/// Work the recording's writers give the writer (`recording.md` 8.2):
/// none until they are built, so no value of it exists.
#[derive(Debug)]
pub enum SegmentWork {}

/// The writer's one input.
#[derive(Debug)]
pub enum ToWriter<S = SegmentWork> {
    /// A formatted line, with whether the harness judges it.
    Line {
        /// The line, its newline included.
        bytes: Vec<u8>,
        /// Whether a bound may drop it.
        judged: Judged,
    },
    /// Write what is queued, answer, and take nothing more.
    Finish(Sender<Finished>),
    /// Work served before any line waiting, and between writes.
    Segment(S),
}

/// The writer's answer to [`ToWriter::Finish`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finished {
    /// The ordinary lines dropped in the process's life.
    pub dropped: u64,
}

/// Where a filter came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The environment's `RUST_LOG`.
    RustLog,
    /// Core's `settings.toml`, its `log_filter`.
    Settings,
}

impl fmt::Display for Source {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::RustLog => "RUST_LOG",
            Self::Settings => "log_filter",
        })
    }
}

/// A filter's text, parsed once.
#[derive(Debug)]
pub enum Filter {
    /// One that parses, with its text.
    Given(Box<EnvFilter>, String),
    /// One that does not, passed over for the next.
    Malformed {
        /// Where it came from.
        source: Source,
        /// Its text.
        text: String,
        /// Why it does not parse.
        error: String,
    },
}

impl Filter {
    /// Parses `text`, from `source`.
    #[must_use]
    pub fn parse(source: Source, text: &str) -> Self {
        match EnvFilter::try_new(text) {
            Ok(filter) => Self::Given(Box::new(filter), text.to_owned()),
            Err(error) => Self::Malformed {
                source,
                text: text.to_owned(),
                error: error.to_string(),
            },
        }
    }
}

/// The filter a process logs with: the first of `RUST_LOG` and, in Core,
/// the settings' `log_filter` that parses, else `info`, with those passed
/// over, each logged once as a warning when the log starts.
#[derive(Debug)]
pub struct Chosen {
    filter: EnvFilter,
    text: String,
    passed: Vec<Filter>,
}

impl Chosen {
    /// The filter from `RUST_LOG`, then from `settings` when given.
    #[must_use]
    pub fn from_env(settings: Option<&str>) -> Self {
        let given = std::env::var("RUST_LOG").ok();
        Self::of([
            given
                .as_deref()
                .map(|text| Filter::parse(Source::RustLog, text)),
            settings.map(|text| Filter::parse(Source::Settings, text)),
        ])
    }

    /// The first of `filters` given that parses, else `info`.
    fn of(filters: impl IntoIterator<Item = Option<Filter>>) -> Self {
        let mut passed = Vec::new();
        for filter in filters.into_iter().flatten() {
            match filter {
                Filter::Given(filter, text) => {
                    return Self {
                        filter: *filter,
                        text,
                        passed,
                    };
                }
                malformed @ Filter::Malformed { .. } => passed.push(malformed),
            }
        }
        Self {
            filter: EnvFilter::new("info"),
            text: "info".to_owned(),
            passed,
        }
    }

    /// Its text, which Core hands every child as `RUST_LOG`.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// The launch's log folder as the guardian made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogFolder {
    /// Made, at this path.
    Folder(PathBuf),
    /// The guardian could not make it, so no child has a log file.
    Unmade,
}

/// Why [`LogFolder::parse`] refused the variable.
#[derive(Debug, PartialEq, Eq)]
pub enum FolderMiss {
    /// It is not set.
    Missing,
    /// It names neither a folder nor `unmade`.
    Malformed(OsString),
}

impl fmt::Display for FolderMiss {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => write!(formatter, "{FOLDER_VARIABLE} is not set"),
            Self::Malformed(value) => {
                write!(
                    formatter,
                    "{FOLDER_VARIABLE} is malformed: {}",
                    value.display()
                )
            }
        }
    }
}

impl LogFolder {
    /// The prefix of a made folder's value.
    const MADE: &'static str = "folder:";
    /// The value of a folder not made.
    const UNMADE: &'static str = "unmade";

    /// Parses the variable's value: `folder:` and a path, or `unmade`.
    ///
    /// # Errors
    ///
    /// A value missing, or one that is neither.
    pub fn parse(value: Option<OsString>) -> Result<Self, FolderMiss> {
        let value = value.ok_or(FolderMiss::Missing)?;
        match value.to_str() {
            Some(Self::UNMADE) => Ok(Self::Unmade),
            Some(text) => match text.strip_prefix(Self::MADE) {
                Some(path) if !path.is_empty() => Ok(Self::Folder(PathBuf::from(path))),
                Some(_) | None => Err(FolderMiss::Malformed(value)),
            },
            None => Err(FolderMiss::Malformed(value)),
        }
    }

    /// The variable's value for this folder.
    #[must_use]
    pub fn value(&self) -> OsString {
        match self {
            Self::Folder(path) => {
                let mut value = OsString::from(Self::MADE);
                value.push(path.as_os_str());
                value
            }
            Self::Unmade => OsString::from(Self::UNMADE),
        }
    }
}

/// What the writer counts, shared by every thread that logs.
#[derive(Debug, Default)]
pub struct Counts {
    /// Bytes queued and not yet written: each line's bytes are added as it
    /// is sent and taken off once, as the writer takes it or its send
    /// fails, so the count never goes below zero.
    queued: AtomicUsize,
    /// Ordinary lines dropped.
    dropped: AtomicU64,
}

impl Counts {
    /// Ordinary lines dropped so far.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    fn drop_lines(&self, lines: u64) {
        self.dropped.fetch_add(lines, Ordering::Relaxed);
    }

    fn unqueue(&self, bytes: usize) {
        self.queued.fetch_sub(bytes, Ordering::Relaxed);
    }
}

/// The process's sending end of its writer and the counts, set once by
/// [`start`].
static WRITER: OnceLock<(Sender<ToWriter>, Arc<Counts>)> = OnceLock::new();

/// The launch's log folder, set once by [`start`] in Core.
static FOLDER: OnceLock<LogFolder> = OnceLock::new();

/// The hook told of each error logged, set once ([`on_error`]).
static ON_ERROR: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Why [`start`] could not start the log: the writer's thread could not
/// start.
#[derive(Debug)]
pub struct Unstarted(std::io::Error);

impl fmt::Display for Unstarted {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the log's writer could not start: {}", self.0)
    }
}

/// Starts this process's log, filtered by `chosen`, written to standard
/// error by the writer thread: called once, after every change to the
/// environment, since the writer is the process's first thread. `handed`
/// is the launch's log folder the guardian handed this process, Core's
/// alone; with none, its children's folder is its own pid's. Each filter
/// passed over is logged once as a warning. A second start, a defect,
/// says so on standard error and changes nothing.
///
/// # Errors
///
/// [`Unstarted`], which the caller reports as its start failing.
pub fn start(handed: Option<LogFolder>, chosen: Chosen) -> Result<(), Unstarted> {
    start_writing(handed, chosen, std::io::stderr())
}

/// [`start`], writing to `sink`: a test's sink that panics shows a panic
/// on the writer ends nothing else.
fn start_writing(
    handed: Option<LogFolder>,
    chosen: Chosen,
    sink: impl Write + Send + 'static,
) -> Result<(), Unstarted> {
    let (sender, inbox) = channel();
    let counts = Arc::new(Counts::default());
    if WRITER.set((sender, Arc::clone(&counts))).is_err() {
        // The first log stays; a write that fails is the process's end.
        let _ = writeln!(
            std::io::stderr(),
            "a defect: the log was started twice; the first stays"
        );
        return Ok(());
    }
    if let Some(folder) = handed {
        // Set only here, after the writer's, which is set once.
        let _ = FOLDER.set(folder);
    }
    let written = Arc::clone(&counts);
    std::thread::Builder::new()
        .name(WRITER_THREAD.to_owned())
        .spawn(move || {
            write(
                &inbox,
                sink,
                |work: SegmentWork| match work {},
                (&written, CAP),
            );
        })
        .map_err(Unstarted)?;
    let Chosen {
        filter,
        text: _,
        passed,
    } = chosen;
    let lines = tracing_subscriber::fmt::layer()
        .with_writer(ToChannel)
        .with_ansi(false)
        .log_internal_errors(false);
    let installed = tracing_subscriber::registry()
        .with(filter)
        .with(lines)
        .with(ErrorHook)
        .try_init();
    if let Err(error) = installed {
        // Another subscriber was installed first, a defect; its log stays.
        let _ = writeln!(
            std::io::stderr(),
            "a defect: the log's subscriber could not be installed: {error}"
        );
    }
    for malformed in passed {
        if let Filter::Malformed {
            source,
            text,
            error,
        } = malformed
        {
            tracing::warn!(%source, malformed = text, error, "a log filter does not parse; it is passed over");
        }
    }
    Ok(())
}

/// Has `hook` told of each error logged from now on, on the thread that
/// logs it: Core's error sound. It must never wait. Only the first hook
/// set is kept.
pub fn on_error(hook: impl Fn() + Send + Sync + 'static) {
    let _ = ON_ERROR.set(Box::new(hook));
}

/// The folder a child launched beside `exe_dir` logs to: the one the
/// guardian handed Core, none when it could not make it, and for a process
/// with no guardian `logs\<own pid>` beside the executables.
#[must_use]
pub fn launch_folder(exe_dir: &Path) -> Option<PathBuf> {
    match FOLDER.get() {
        Some(LogFolder::Folder(path)) => Some(path.clone()),
        Some(LogFolder::Unmade) => None,
        None => Some(crate::launch_log_dir(exe_dir)),
    }
}

/// Writes what is queued and waits for the writer's answer, on a
/// deliberate end alone, on the thread that decides it: never in a panic
/// hook or on the writer. A writer that has ended answers nothing, and
/// this returns.
pub fn finish() {
    if let Some((sender, _)) = WRITER.get() {
        finish_on(sender);
    }
}

/// [`finish`] through `sender`; the writer's answer, if it gave one.
fn finish_on<S>(sender: &Sender<ToWriter<S>>) -> Option<Finished> {
    let (answer, answered) = channel();
    sender.send(ToWriter::Finish(answer)).ok()?;
    answered.recv().ok()
}

/// The fmt layer's writer: each event's line, formatted whole, goes to the
/// writer as one [`ToWriter::Line`].
struct ToChannel;

/// One event's line as it is formatted.
struct LineBuffer {
    bytes: Vec<u8>,
    judged: Judged,
}

impl<'a> MakeWriter<'a> for ToChannel {
    type Writer = LineBuffer;

    fn make_writer(&'a self) -> LineBuffer {
        LineBuffer {
            bytes: Vec::new(),
            judged: Judged::No,
        }
    }

    fn make_writer_for(&'a self, meta: &Metadata<'_>) -> LineBuffer {
        let judged = if meta.target() == DEFECT_TARGET || meta.target() == REMOTE_FALLBACK_TARGET {
            Judged::Yes
        } else {
            Judged::No
        };
        LineBuffer {
            bytes: Vec::new(),
            judged,
        }
    }
}

impl Write for LineBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for LineBuffer {
    fn drop(&mut self) {
        if self.bytes.is_empty() {
            return;
        }
        if let Some((sender, counts)) = WRITER.get() {
            let bytes = std::mem::take(&mut self.bytes);
            send(sender, counts, bytes, self.judged);
        }
    }
}

/// Queues `bytes` for the writer, unless it is ordinary and the queue is
/// past [`BOUND`]: a guess from the count, which can only cost a line near
/// the bound.
fn send<S>(sender: &Sender<ToWriter<S>>, counts: &Counts, bytes: Vec<u8>, judged: Judged) {
    let length = bytes.len();
    // A sum past the largest count is past the bound too.
    if judged == Judged::No && counts.queued.load(Ordering::Relaxed).saturating_add(length) > BOUND
    {
        counts.drop_lines(1);
        return;
    }
    counts.queued.fetch_add(length, Ordering::Relaxed);
    if sender.send(ToWriter::Line { bytes, judged }).is_err() {
        counts.unqueue(length);
        counts.drop_lines(1);
    }
}

/// The layer that tells [`on_error`]'s hook of each error.
struct ErrorHook;

impl<S: Subscriber> tracing_subscriber::Layer<S> for ErrorHook {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        if *event.metadata().level() == Level::ERROR
            && let Some(hook) = ON_ERROR.get()
        {
            hook();
        }
    }
}

/// The writer: takes what is queued, serves every segment request in it
/// first, and writes the lines in batches of at most [`BATCH`], taking
/// what has arrived again between writes. Past `cap` bytes written, an
/// ordinary line is dropped, and one warning says so. It ends at
/// `Finish`, once what was queued before it is written, or when every
/// sender has gone.
fn write<S, W: Write>(
    inbox: &Receiver<ToWriter<S>>,
    mut sink: W,
    mut serve: impl FnMut(S),
    (counts, cap): (&Counts, usize),
) {
    let mut lines: Lines = VecDeque::new();
    let mut finish = None;
    let mut written: usize = 0;
    let mut capped = false;
    loop {
        if lines.is_empty() && finish.is_none() {
            let Ok(first) = inbox.recv() else { return };
            take(first, (&mut lines, &mut finish), &mut serve);
        }
        while finish.is_none() {
            let Ok(next) = inbox.try_recv() else { break };
            take(next, (&mut lines, &mut finish), &mut serve);
        }
        let mut batch = Vec::new();
        let mut taken: usize = 0;
        let mut in_batch: u64 = 0;
        // A line longer than a batch goes alone.
        while let Some((line, _)) = lines.front() {
            if !batch.is_empty() && batch.len().saturating_add(line.len()) > BATCH {
                break;
            }
            let Some((line, judged)) = lines.pop_front() else {
                break;
            };
            // Each sum is of lines queued and counted, under the bound or
            // past the cap, far below the largest count.
            taken = taken.saturating_add(line.len());
            let length = line.len();
            if judged == Judged::No && written.saturating_add(length) > cap {
                counts.drop_lines(1);
                if !std::mem::replace(&mut capped, true) {
                    let warning = format!(
                        "the log reached its cap of {cap} bytes; ordinary lines are dropped from here"
                    );
                    batch.extend(own_line("WARN", &warning));
                }
                continue;
            }
            written = written.saturating_add(length);
            in_batch = in_batch.saturating_add(1);
            batch.extend_from_slice(&line);
        }
        counts.unqueue(taken);
        if !batch.is_empty() && sink.write_all(&batch).is_err() {
            counts.drop_lines(in_batch);
        }
        if lines.is_empty()
            && let Some(answer) = finish.take()
        {
            let dropped = counts.dropped();
            let end = own_line("INFO", &format!("the log ends dropped={dropped}"));
            let _ = sink.write_all(&end);
            let _ = sink.flush();
            let _ = answer.send(Finished { dropped });
            return;
        }
    }
}

/// The lines waiting to be written, each with whether it is judged.
type Lines = VecDeque<(Vec<u8>, Judged)>;

/// Takes one input: a line is queued, a segment request served at once,
/// and `Finish` kept until the lines before it are written.
fn take<S>(
    input: ToWriter<S>,
    (lines, finish): (&mut Lines, &mut Option<Sender<Finished>>),
    serve: &mut impl FnMut(S),
) {
    match input {
        ToWriter::Line { bytes, judged } => lines.push_back((bytes, judged)),
        ToWriter::Finish(answer) => *finish = Some(answer),
        ToWriter::Segment(work) => serve(work),
    }
}

/// A line of the writer's own, in the fmt layer's form.
fn own_line(level: &str, message: &str) -> Vec<u8> {
    format!("{} {level:>5} verbatim::log: {message}\n", utc_now()).into_bytes()
}

/// Now in UTC, as the fmt layer writes its lines' times.
fn utc_now() -> String {
    let mut now = String::new();
    let _ = SystemTime.format_time(&mut Writer::new(&mut now));
    now
}

/// The panic line in the runtime's own form, `thread '<name>' panicked at
/// <file>:<line>:<column>:` and the message on the next line, after the
/// line's UTC time: the form the harness's defect check matches.
#[must_use]
pub fn panic_line(info: &std::panic::PanicHookInfo<'_>) -> Vec<u8> {
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("<unnamed>");
    let message = info.payload_as_str().unwrap_or("Box<dyn Any>");
    let at = info.location().map_or_else(String::new, |location| {
        format!(
            " at {}:{}:{}",
            location.file(),
            location.line(),
            location.column()
        )
    });
    format!("{} thread '{name}' panicked{at}:\n{message}\n", utc_now()).into_bytes()
}

/// Writes the panic line straight to standard error in one write, not
/// through the writer, which may be the thread that panicked or may never
/// run again. A failed write is ignored: the process is ending, and its
/// parent judges its end.
pub fn write_panic_line(info: &std::panic::PanicHookInfo<'_>) {
    let _ = std::io::stderr().write_all(&panic_line(info));
}

#[cfg(test)]
#[path = "log_tests.rs"]
mod tests;
