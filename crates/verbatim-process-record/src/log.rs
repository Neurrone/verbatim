//! One logging setup in every process of the rewrite
//! (ADR 0011, "Logging and latency"): the filter, the launch's
//! log folder, the writer thread `verbatim-log`, the end that writes what
//! is queued ([`finish`]), and the panic line ([`write_panic_line`], and
//! [`write_panic_line_unlocked`] on the keyboard hook's thread).
//!
//! Every call is `verbatim-log`'s, and every line has the one form the
//! `format` module gives it.
//!
//! The thread that logs formats its line and queues it for the writer,
//! `tracing-appender`'s non-blocking one in its lossy mode, whose thread is
//! the one that writes standard error, so no root blocks on a write. A line
//! that finds [`LINES`] queued is dropped and counted, whatever it says,
//! and the count is in the line a deliberate end writes.

use std::ffi::OsString;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tracing::Subscriber;
use tracing::span::{Attributes, Id};
use tracing_appender::non_blocking::{NonBlocking, NonBlockingBuilder, WorkerGuard};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::{Context, SubscriberExt as _};
use tracing_subscriber::registry::{LookupSpan, Scope};
use tracing_subscriber::util::SubscriberInitExt as _;
use verbatim_log::{Category, ENDED, LOG_ENDS, Level, LevelSetting, LineKind, SPANS, trace_of};
use verbatim_model::TraceId;

use format::{Form, NoFields, own_line, utc_now};
pub use name::ProcessName;

mod format;
mod name;

/// The most lines queued for the writer and not yet written. The queue's
/// slots are committed as the log starts, 32 bytes each, so this is half a
/// mebibyte in every process, where the crate's own 128,000 is 4 (Claude,
/// 2026-12-17).
pub const LINES: usize = 16_384;

/// The environment variable the guardian hands Core the launch's log
/// folder in (ADR 0011, "Logging and latency").
pub const FOLDER_VARIABLE: &str = "VERBATIM_LOG_FOLDER";

/// The writer's thread's name.
pub(crate) const WRITER_THREAD: &str = "verbatim-log";

/// What was passed over as a process chose its filter.
#[derive(Debug, PartialEq, Eq)]
enum Passed {
    /// `RUST_LOG`, which is no filter.
    RustLog {
        /// Its text.
        text: String,
        /// Why it does not parse.
        error: String,
    },
    /// `settings.toml`'s `log_level`, which names no level.
    LogLevel {
        /// Its text.
        text: String,
    },
}

/// The filter a process logs with: `RUST_LOG`'s when it is set and parses,
/// else a level's, with what was passed over, each logged once as a warning
/// when the log starts.
#[derive(Debug)]
pub struct Chosen {
    filter: EnvFilter,
    text: String,
    passed: Vec<Passed>,
}

impl Chosen {
    /// The filter from `RUST_LOG`, else of the default level: a process's
    /// with no settings to read, whose `RUST_LOG` is Core's filter when
    /// Core launched it.
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_settings(&LevelSetting::default())
    }

    /// The filter from `RUST_LOG`, else of `setting`, `settings.toml`'s
    /// `log_level`: Core's.
    #[must_use]
    pub fn from_settings(setting: &LevelSetting) -> Self {
        Self::of(std::env::var("RUST_LOG").ok(), setting)
    }

    /// `given`'s filter when it is one, else `setting`'s, else the default
    /// level's.
    fn of(given: Option<String>, setting: &LevelSetting) -> Self {
        let mut passed = Vec::new();
        if let Some(text) = given {
            match EnvFilter::try_new(&text) {
                Ok(filter) => {
                    return Self {
                        filter: with_spans(filter, &text),
                        text,
                        passed,
                    };
                }
                Err(error) => passed.push(Passed::RustLog {
                    text,
                    error: error.to_string(),
                }),
            }
        }
        let level = match setting {
            LevelSetting::Known(level) => *level,
            LevelSetting::Unknown(text) => {
                passed.push(Passed::LogLevel { text: text.clone() });
                Level::default()
            }
        };
        let text = level.filter();
        Self {
            filter: with_spans(EnvFilter::new(&text), &text),
            text,
            passed,
        }
    }

    /// Its text, which Core hands every child as `RUST_LOG`.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// `filter`, of `text`, passing the spans that hold a line's trace as well,
/// however narrow it is; itself when it writes nothing.
#[expect(clippy::expect_used, reason = "a fixed text, which every start parses")]
fn with_spans(filter: EnvFilter, text: &str) -> EnvFilter {
    if text == Level::Disabled.filter() {
        return filter;
    }
    let spans = format!("{SPANS}=error").parse();
    filter.add_directive(spans.expect("a directive"))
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

/// A process's writer.
struct Writer {
    process: ProcessName,
    /// Queues a line for the writer's thread, or drops and counts it.
    lines: NonBlocking,
    /// The lines whose write failed.
    failed: Arc<AtomicU64>,
    /// Ends the writer's thread as it drops, taken by the log's end.
    guard: Mutex<Option<WorkerGuard>>,
}

impl Writer {
    /// A writer to `sink`, its queue of `limit` lines. Its thread starts
    /// here: one that cannot start panics.
    fn new(process: ProcessName, limit: usize, sink: impl Write + Send + 'static) -> Self {
        let failed = Arc::new(AtomicU64::new(0));
        let sink = Sink {
            sink,
            failed: Arc::clone(&failed),
        };
        let (lines, guard) = NonBlockingBuilder::default()
            .lossy(true)
            .buffered_lines_limit(limit)
            .thread_name(WRITER_THREAD)
            .finish(sink);
        Self {
            process,
            lines,
            failed,
            guard: Mutex::new(Some(guard)),
        }
    }

    /// The lines lost so far: dropped at a full queue, or whose write
    /// failed. The failed writes of lines still queued are not known yet.
    fn dropped(&self) -> u64 {
        // A count of lines is far below the largest.
        let full = u64::try_from(self.lines.error_counter().dropped_lines()).unwrap_or(u64::MAX);
        full.saturating_add(self.failed.load(Ordering::Relaxed))
    }

    /// Queues the closing line and waits for the writer, at most the 1.1
    /// seconds the guard's drop takes. A second end does nothing.
    fn finish(&self) {
        let taken = self
            .guard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(guard) = taken else { return };
        let dropped = self.dropped();
        let end = own_line(
            &self.process,
            LineKind::Info,
            &format!("{LOG_ENDS} dropped={dropped}"),
        );
        // A full queue drops it, which the harness takes as a fault.
        let _ = self.lines.clone().write_all(&end);
        drop(guard);
    }
}

/// What the writer's thread writes to: each write is one whole line and
/// reaches `sink` as one write, so that the lines of several processes in
/// one file never split each other. A write that fails is counted.
struct Sink<W> {
    sink: W,
    failed: Arc<AtomicU64>,
}

impl<W: Write> Write for Sink<W> {
    fn write(&mut self, line: &[u8]) -> std::io::Result<usize> {
        if self.sink.write_all(line).is_err() {
            self.failed.fetch_add(1, Ordering::Relaxed);
        }
        Ok(line.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.sink.flush()
    }
}

/// A process's log.
struct Log {
    writer: Writer,
    /// The launch's log folder, in Core.
    folder: Option<LogFolder>,
}

/// The process's log, set once by [`start`].
static LOG: OnceLock<Log> = OnceLock::new();

/// The hook told of each error logged, set once ([`on_error`]).
static ON_ERROR: OnceLock<OnError> = OnceLock::new();

/// What is told of each error logged, with its line's trace.
type OnError = Box<dyn Fn(Option<TraceId>) + Send + Sync>;

/// Starts the log of this process, which each line names as `process`,
/// filtered by `chosen`, written to standard error by the writer's thread:
/// called once, after every change to the environment, since the writer is the process's first thread. `handed`
/// is the launch's log folder the guardian handed this process, Core's
/// alone; with none, its children's folder is its own pid's. Each filter
/// passed over is logged once as a warning. A second start, a defect,
/// says so on standard error and changes nothing. A writer whose thread
/// cannot start is a panic, which ends the process.
pub fn start(process: ProcessName, handed: Option<LogFolder>, chosen: Chosen) {
    start_writing(process, handed, chosen, std::io::stderr());
}

/// [`start`], writing to `sink`: a test's sink that panics shows a panic
/// on the writer ends nothing else.
fn start_writing(
    process: ProcessName,
    handed: Option<LogFolder>,
    chosen: Chosen,
    sink: impl Write + Send + 'static,
) {
    let mut first = false;
    let log = LOG.get_or_init(|| {
        first = true;
        Log {
            writer: Writer::new(process.clone(), LINES, sink),
            folder: handed,
        }
    });
    if !first {
        // The first log stays; a write that fails is the process's end.
        verbatim_log::report_error!("a defect: the log was started twice; the first stays");
        return;
    }
    let Chosen {
        filter,
        text: _,
        passed,
    } = chosen;
    let lines = log.writer.lines.clone();
    if let Err(error) = subscriber(process, filter, lines).try_init() {
        // Another subscriber was installed first, a defect; its log stays.
        verbatim_log::report_error!(
            "a defect: the log's subscriber could not be installed: {error}"
        );
    }
    for passed in passed {
        match passed {
            Passed::RustLog { text, error } => verbatim_log::warning!(
                Category::General,
                malformed = text,
                error,
                "RUST_LOG is no log filter; it is passed over"
            ),
            Passed::LogLevel { text } => verbatim_log::warning!(
                Category::General,
                unknown = text,
                "log_level in settings.toml names no level; info is used"
            ),
        }
    }
}

/// What writes each line `filter` passes to `lines`, in `process`'s form.
fn subscriber<W>(process: ProcessName, filter: EnvFilter, lines: W) -> impl Subscriber + Send + Sync
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let lines = tracing_subscriber::fmt::layer()
        .event_format(Form { process })
        .fmt_fields(NoFields)
        .with_writer(lines)
        .with_ansi(false)
        .log_internal_errors(false);
    tracing_subscriber::registry()
        .with(filter)
        .with(lines)
        .with(Traces)
}

/// Has `hook` told of each error logged from now on, with its line's trace,
/// on the thread that logs it: Core's error sound. It must never wait. Only
/// the first hook set is kept.
pub fn on_error(hook: impl Fn(Option<TraceId>) + Send + Sync + 'static) {
    let _ = ON_ERROR.set(Box::new(hook));
}

/// The folder a child launched beside `exe_dir` logs to: the one the
/// guardian handed Core, none when it could not make it, and for a process
/// with no guardian `logs\<own pid>` beside the executables.
#[must_use]
pub fn launch_folder(exe_dir: &Path) -> Option<PathBuf> {
    match LOG.get().and_then(|log| log.folder.as_ref()) {
        Some(LogFolder::Folder(path)) => Some(path.clone()),
        Some(LogFolder::Unmade) => None,
        None => Some(crate::launch_logs::launch_log_dir(exe_dir)),
    }
}

/// Says that `process`, a child whose exit was read, ended deliberately and
/// by a path that calls [`finish`]: the end-to-end harness fails a run whose
/// log lacks a closing line for an end said here. A parent says it, so that
/// a child whose own last lines were lost is still found out. Of the
/// guardian and the recording process, which have no parent in the log, the
/// harness knows it without a line.
pub fn ended(process: &ProcessName) {
    verbatim_log::read_by_harness!(process = %process.as_str(), "{ENDED}");
}

/// Writes the closing line and what is queued before it, on a deliberate
/// end alone, on the thread that decides it: never in a panic hook or on
/// the writer. It takes the token `recorder::quit` gives once the process's
/// recording has written its `stopped` line, so that the line comes before
/// the log's end.
///
/// It waits at most 1.1 seconds, the bounds of `tracing-appender`'s guard:
/// 0.1 for a full queue to take the guard's shutdown, then 1 for the writer.
/// A write that blocks for longer loses the lines after it, the closing one
/// among them, since the closing line is queued before the shutdown: every
/// way the bound runs out loses it, and its absence is the sign, which the
/// end-to-end harness fails a log for. Nothing else says so, since any
/// other write to the log or standard error could stall on what stalled
/// the writer. A writer that panicked is not
/// waited for. The guard says that its first wait ran out with `println!`,
/// which would wait without limit where standard output is the stalled log,
/// as a reader's is, so the process's standard output is taken away first,
/// for good.
pub fn finish(_quit: verbatim_recording::recorder::Quit) {
    let Some(log) = LOG.get() else { return };
    // Were it not taken away, the end could wait for ever: the process ends
    // with no closing line instead.
    if crate::launch_logs::take_standard_output_away().is_ok() {
        log.writer.finish();
    }
}

/// The layer that keeps each span's trace in the span, parsed once, and
/// tells [`on_error`]'s hook of each error.
struct Traces;

impl<S> tracing_subscriber::Layer<S> for Traces
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        if let (Some(trace), Some(span)) = (trace_of(attributes), context.span(id)) {
            span.extensions_mut().insert(trace);
        }
    }

    fn on_event(&self, event: &tracing::Event<'_>, context: Context<'_, S>) {
        if *event.metadata().level() == tracing::Level::ERROR
            && let Some(hook) = ON_ERROR.get()
        {
            hook(trace_in(context.event_scope(event)));
        }
    }
}

/// The trace of an event in `spans`: the innermost's that has one.
fn trace_in<'a, S: LookupSpan<'a>>(spans: Option<Scope<'a, S>>) -> Option<TraceId> {
    spans?.find_map(|span| span.extensions().get::<TraceId>().copied())
}

/// The panic line: after its UTC time, `thread '<name>' panicked at
/// <file>:<line>:<column>:`, and the message on the next line, the form the
/// harness's defect check matches ([`verbatim_log::states_a_panic`]). The
/// runtime's own line has the thread's id after its name, which the check does
/// not match, so every process installs a hook that writes this one.
#[must_use]
pub(crate) fn panic_line(info: &std::panic::PanicHookInfo<'_>) -> Vec<u8> {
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

/// [`write_panic_line`] for the keyboard hook's thread: one `WriteFile` on
/// the standard error handle, past std's lock on standard error, which the
/// writer's thread holds while it writes, so a panic in the hook's
/// procedure never waits for that thread while every key waits for the
/// procedure (`books/dev/src/explanation/design/containment.md`, "A panic on
/// the hook's thread"; Claude, 2026-12-20). A line longer than `u32::MAX`
/// bytes, or a missing handle, writes nothing.
pub(crate) fn write_panic_line_unlocked(info: &std::panic::PanicHookInfo<'_>) {
    use windows::Win32::Storage::FileSystem::WriteFile;
    use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
    let line = panic_line(info);
    // SAFETY: reads the process's handle table, with no preconditions.
    let Ok(handle) = (unsafe { GetStdHandle(STD_ERROR_HANDLE) }) else {
        return;
    };
    if handle.is_invalid() {
        return;
    }
    // SAFETY: `line` is an owned buffer that outlives the synchronous
    // write; no count or overlapped structure is asked for.
    let _ = unsafe { WriteFile(handle, Some(&line), None, None) };
}

/// Has every panic write its line ([`write_panic_line`]) and then go on as
/// it would, unwinding its thread: the panic hook of a process whose panics
/// need nothing more, the guardian and the synthesizer host. Called first in
/// `main`.
pub fn write_panics() {
    std::panic::set_hook(Box::new(write_panic_line));
}

#[cfg(test)]
#[path = "log_tests.rs"]
mod tests;
