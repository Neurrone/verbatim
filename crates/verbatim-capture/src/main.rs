//! The recorder: the world reader with no speech, no Core and no keyboard
//! hook, run beside another screen reader
//! (`books/dev/src/reference/crates/verbatim-capture.md`).

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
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
    )
)]
// Its Windows calls are made here until the shared safe wrappers take them
// (`docs/design/lints-and-unsafe.md`, section 5, "Safe wrappers"), which is
// open work in the skeleton phase.
#![allow(unsafe_code)]

use std::fs::File;
use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use clap::Parser;
use verbatim_capture::capture::{Arrival, Capture};
use verbatim_capture::clock::Clock;
use verbatim_capture::desktop::{Machine, header};
use verbatim_capture::hooks::{Heard, Hook, RawEvent, Sink, spawn_hook_thread};
use verbatim_capture::markers::{Markers, Told};
use verbatim_capture::msaa::Live;
use verbatim_capture::uia::{Raised, Uia, listen};
use verbatim_process::child::end_without_detach;
use verbatim_process::scheduling::ThreadPriority;
use verbatim_world::format::{Line, WorldTime};
use windows::Win32::UI::Accessibility::IUIAutomationElement;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{EVENT_MAX, EVENT_MIN};

/// How often the focused text is read while a step runs: as often as the
/// faster of the two readers polls a caret or a console.
const SAMPLED_EVERY: Duration = Duration::from_millis(5);

/// How long the recording may take to end once it is told to: an application
/// that does not answer holds an MSAA call for as long as it likes.
const DEADLINE: Duration = Duration::from_secs(60);

#[derive(Parser)]
/// Records what Windows and the applications answer and raise.
///
/// The driver's lines come on standard input, whose end ends the recording. It
/// prints `{"ready":{"origin":...,"frequency":...}}`, the clock its times are
/// on, once it records.
struct Cli {
    /// The world's file.
    #[arg(long)]
    output: PathBuf,
    /// The recorder's commit, for the world's header.
    #[arg(long)]
    commit: String,
    /// Record nothing, so that what a reader says beside a recording can be
    /// compared with what it says alone.
    #[arg(long)]
    nothing: bool,
    /// Record for this long with no driver, sampling throughout.
    #[arg(long)]
    seconds: Option<u64>,
}

/// What the capture thread waits for.
enum Message {
    Raised(Raised),
    Win(WorldTime, RawEvent),
    Clipboard(WorldTime),
    Told(String),
    Fault(String),
    End,
}

fn main() {
    let cli = Cli::parse();
    if cli.nothing {
        match Clock::start() {
            Ok(clock) => println!("{}", serde_json::json!({"ready": clock})),
            Err(fault) => {
                verbatim_process::report_error!("the recorder could not start: {fault}");
                end_without_detach(1);
            }
        }
        std::io::stdin().lock().lines().for_each(drop);
        return;
    }
    let recorded = record(&cli.output, cli.commit, cli.seconds);
    if let Err(error) = &recorded {
        verbatim_process::report_error!("{error}");
    }
    // UI Automation's detach code can hang or crash a client.
    end_without_detach(u32::from(recorded.is_err()));
}

fn record(output: &Path, commit: String, seconds: Option<u64>) -> Result<(), String> {
    let refused = |error: windows::core::Error| format!("the recorder could not start: {error}");
    // SAFETY: made before any window or screen coordinate is asked for.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
        .map_err(refused)?;
    let clock = Clock::start().map_err(|fault| format!("the recorder could not start: {fault}"))?;
    // Dropped last of all here, which the other end waits for.
    let (_running, ended) = mpsc::channel();
    let (messages, waiting) = mpsc::channel();
    let tree = Uia::new(clock).map_err(refused)?;
    let root = tree.root();
    let root =
        root.map_err(|failure| format!("the desktop's element does not answer: {failure:?}"))?;
    let mut header = header(commit, &clock).map_err(refused)?;
    header.custom_properties = tree.custom_properties.clone();
    header.custom_annotations = tree.custom_annotations.clone();
    let msaa = Live::new(clock).map_err(refused)?;
    let mut capture = Capture::new(tree, msaa, Machine::new(clock), &root);
    header.defaults = capture.defaults().clone();
    let file = File::create(output).map_err(|error| format!("{}: {error}", output.display()))?;
    let mut recording = Recording {
        file: BufWriter::new(file),
        markers: Markers::default(),
    };
    recording.write(&[Line::Header(Box::new(header))])?;
    hear(&mut capture.tree, clock, &messages)?;
    recording.write(&capture.start())?;
    let ready = serde_json::json!({"ready": clock});
    println!("{ready}");
    thread::spawn(move || drive(seconds, &messages, &ended));
    let mut ended = false;
    while !ended {
        // Nothing is sampled while a key is held: the application is not
        // asked then.
        let sampling = seconds.is_some() || recording.markers.open && !capture.holding();
        let first = if sampling {
            waiting.recv_timeout(SAMPLED_EVERY)
        } else {
            waiting.recv().map_err(mpsc::RecvTimeoutError::from)
        };
        let mut arrived = Vec::new();
        for message in first.into_iter().chain(waiting.try_iter()) {
            match message {
                Message::Raised(raised) => match capture.tree.arrived(raised) {
                    Ok(arrival) => arrived.push(arrival),
                    Err(fault) => capture.faults.push(fault),
                },
                Message::Win(t, event) => arrived.push(Arrival::Win(t, event)),
                Message::Clipboard(t) => arrived.push(Arrival::Clipboard(t)),
                Message::Told(line) => {
                    // What came before the marker belongs to the step before.
                    recording.round(&mut capture, &mut arrived)?;
                    recording.told(&mut capture, &line)?;
                }
                Message::Fault(fault) => capture.faults.push(fault),
                Message::End => ended = true,
            }
        }
        recording.round(&mut capture, &mut arrived)?;
        recording.write(&capture.sample())?;
    }
    let acts = recording.markers.settle();
    recording.write(&acts)?;
    recording.write(&capture.end())?;
    if let Err(error) = capture.tree.stop() {
        capture.faults.push(format!("the events: {error}"));
    }
    if capture.faults.is_empty() {
        Ok(())
    } else {
        Err(format!("not recorded: {}", capture.faults.join("; ")))
    }
}

/// Asks for every `WinEvent` of every application, and for UI Automation's
/// events as NVDA asks for them ([`listen`]).
fn hear(uia: &mut Uia, clock: Clock, to: &mpsc::Sender<Message>) -> Result<(), String> {
    let hook = Hook {
        first: EVENT_MIN,
        last: EVENT_MAX,
        pid: 0,
    };
    let sender = to.clone();
    let sink = move || -> Sink {
        Box::new(move |heard| {
            let message = match heard {
                Heard::Event(event) => Message::Win(clock.now(), event),
                Heard::Clipboard => Message::Clipboard(clock.now()),
            };
            // It fails only once the recording has ended.
            let _ = sender.send(message);
        })
    };
    spawn_hook_thread(ThreadPriority::Highest, vec![hook], true, sink)?;
    let sender = to.clone();
    let sink = Arc::new(move |raised: windows::core::Result<_>| {
        let message = match raised {
            Ok(raised) => Message::Raised(raised),
            Err(error) => Message::Fault(format!("an event's sender: {error}")),
        };
        let _ = sender.send(message);
    });
    listen(uia, clock, sink).map_err(|error| format!("UI Automation refused its events: {error}"))
}

/// Passes on the driver's lines until they end, or waits `seconds`, then ends
/// the process if the recording does not end in time.
#[expect(
    clippy::disallowed_methods,
    reason = "paces a recording without a driver, which records for the seconds asked"
)]
fn drive(seconds: Option<u64>, to: &mpsc::Sender<Message>, ended: &mpsc::Receiver<()>) {
    if let Some(seconds) = seconds {
        thread::sleep(Duration::from_secs(seconds));
    } else {
        for line in std::io::stdin().lock().lines() {
            let message = match line {
                Ok(line) => Message::Told(line),
                Err(error) => Message::Fault(format!("the driver's line: {error}")),
            };
            let _ = to.send(message);
        }
    }
    let _ = to.send(Message::End);
    if ended.recv_timeout(DEADLINE) == Err(mpsc::RecvTimeoutError::Timeout) {
        verbatim_process::report_error!("not recorded to its end: an application did not answer");
        end_without_detach(1);
    }
}

/// What capture reads this machine by.
type Recorder = Capture<Uia, Live, Machine>;

/// The file with its markers.
struct Recording {
    file: BufWriter<File>,
    markers: Markers,
}

impl Recording {
    fn round(
        &mut self,
        capture: &mut Recorder,
        arrived: &mut Vec<Arrival<IUIAutomationElement>>,
    ) -> Result<(), String> {
        if arrived.is_empty() {
            return Ok(());
        }
        let lines = capture.round(std::mem::take(arrived));
        self.write(&lines)
    }

    fn told(&mut self, capture: &mut Recorder, line: &str) -> Result<(), String> {
        let told: Told =
            serde_json::from_str(line).map_err(|error| format!("the driver's line: {error}"))?;
        let lines = match told {
            Told::Marker(line) => {
                let ended = matches!(*line, Line::End(_));
                if let Line::Step(step) = &*line
                    && step.reads_nothing()
                {
                    capture.hold(step.n);
                }
                let line = match *line {
                    Line::Act(act) => Line::Act(capture.act(act)),
                    line @ (Line::Header(_)
                    | Line::Process(_)
                    | Line::Window(_)
                    | Line::Foreground(_)
                    | Line::Thread(_)
                    | Line::Desktop(_)
                    | Line::Element(_)
                    | Line::Focus(_)
                    | Line::Gone(_)
                    | Line::Msaa(_)
                    | Line::Text(_)
                    | Line::Message(_)
                    | Line::Event(_)
                    | Line::Key(_)
                    | Line::Step(_)
                    | Line::End(_)
                    | Line::Resumed(_)
                    | Line::Reader(_)
                    | Line::Say(_)
                    | Line::Speech(_)
                    | Line::Clipboard(_)) => line,
                };
                let mut lines = self.markers.told(line)?;
                if ended {
                    lines.extend(capture.step_ended());
                }
                lines
            }
            // One that has exited since has no line.
            Told::Helper { helper } => capture.helped(helper).into_iter().collect(),
        };
        self.write(&lines)
    }

    fn write(&mut self, lines: &[Line]) -> Result<(), String> {
        for line in lines {
            self.markers.saw(line);
            let written = serde_json::to_writer(&mut self.file, line);
            written.map_err(|error| format!("the world could not be written: {error}"))?;
            let ended = self.file.write_all(b"\n");
            ended.map_err(|error| format!("the world could not be written: {error}"))?;
        }
        self.file
            .flush()
            .map_err(|error| format!("the world could not be written: {error}"))
    }
}
