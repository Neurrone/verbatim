//! The recorder: world capture with no speech, no Core and no keyboard hook,
//! run beside another screen reader (`docs/design/rewrite/design.md`, "World
//! capture").

use std::fs::File;
use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use clap::Parser;
use verbatim_capture::capture::{Arrival, Capture};
use verbatim_capture::clock::Clock;
use verbatim_capture::hooks::{Heard, Hook, Sink, spawn_hook_thread};
use verbatim_capture::markers::{Markers, Told};
use verbatim_capture::uia::listen;
use verbatim_process::child::end_without_detach;
use verbatim_process::scheduling::ThreadPriority;
use verbatim_world::format::Line;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{EVENT_MAX, EVENT_MIN};

/// How often the focused text is read while a step runs: as often as the
/// faster of the two readers polls a caret or a console.
const SAMPLED_EVERY: Duration = Duration::from_millis(5);

#[derive(Parser)]
#[command(about = "Records what Windows and the applications answer and raise")]
enum Cli {
    /// Records a world. The driver's lines come on standard input, whose end
    /// ends the recording. It prints `{"ready":{"origin":...,"frequency":...}}`,
    /// the clock its times are on, once it records.
    Record {
        /// The world's file.
        #[arg(long)]
        output: PathBuf,
        /// The recorder's commit, for the world's header.
        #[arg(long)]
        commit: String,
        /// Record for this long with no driver, sampling throughout.
        #[arg(long)]
        seconds: Option<u64>,
    },
    /// Says why these recordings may not join the corpus.
    Check {
        /// The worlds.
        #[arg(required = true)]
        worlds: Vec<PathBuf>,
    },
}

/// What the capture thread waits for.
enum Message {
    Arrived(Arrival),
    Told(String),
    Fault(String),
    End,
}

fn main() -> ExitCode {
    let result = match Cli::parse() {
        Cli::Record {
            output,
            commit,
            seconds,
        } => {
            let recorded = record(&output, commit, seconds);
            let checked = recorded.and_then(|()| check(&output));
            // UI Automation's detach code can hang or crash a client.
            match checked {
                Ok(()) => end_without_detach(0),
                Err(error) => {
                    verbatim_process::report_error!("{error}");
                    end_without_detach(1)
                }
            }
        }
        Cli::Check { worlds } => worlds.iter().try_for_each(|world| check(world)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            verbatim_process::report_error!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Refuses a recording that may not join the corpus.
fn check(path: &Path) -> Result<(), String> {
    let name = path.display();
    let world = std::fs::read_to_string(path).map_err(|error| format!("{name}: {error}"))?;
    let found = verbatim_world::private(&world).map_err(|error| format!("{name}: {error}"))?;
    if found.is_empty() {
        return Ok(());
    }
    let found = found
        .iter()
        .map(|(line, what)| format!("{name}:{line}: {what}"));
    Err(found.collect::<Vec<_>>().join("\n"))
}

fn record(output: &Path, commit: String, seconds: Option<u64>) -> Result<(), String> {
    let refused = |error: windows::core::Error| format!("the recorder could not start: {error}");
    // SAFETY: made before any window or screen coordinate is asked for.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
        .map_err(refused)?;
    let clock = Clock::start();
    let (messages, waiting) = mpsc::channel();
    let (mut capture, header) = Capture::start(clock, commit).map_err(refused)?;
    let file = File::create(output).map_err(|error| format!("{}: {error}", output.display()))?;
    let mut recording = Recording {
        file: BufWriter::new(file),
        markers: Markers::default(),
    };
    recording.write(&header)?;
    hear(&capture, clock, &messages)?;
    recording.write(&capture.round(Vec::new()))?;
    let ready = serde_json::json!({"ready": clock});
    println!("{ready}");
    thread::spawn(move || drive(seconds, &messages));
    let mut ended = false;
    while !ended {
        let sampling = seconds.is_some() || recording.markers.open;
        let first = if sampling {
            waiting.recv_timeout(SAMPLED_EVERY)
        } else {
            waiting.recv().map_err(mpsc::RecvTimeoutError::from)
        };
        let mut arrived = Vec::new();
        for message in first.into_iter().chain(waiting.try_iter()) {
            match message {
                Message::Arrived(arrival) => arrived.push(arrival),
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
    if let Err(error) = capture.uia().stop() {
        capture.faults.push(format!("the events: {error}"));
    }
    let acts = recording.markers.settle();
    recording.write(&acts)?;
    if capture.faults.is_empty() {
        Ok(())
    } else {
        Err(format!("not recorded: {}", capture.faults.join("; ")))
    }
}

/// Asks for every event of every application.
fn hear(capture: &Capture, clock: Clock, to: &mpsc::Sender<Message>) -> Result<(), String> {
    let hook = Hook {
        first: EVENT_MIN,
        last: EVENT_MAX,
        pid: 0,
    };
    let sender = to.clone();
    let sink = move || -> Sink {
        Box::new(move |heard| {
            let arrival = match heard {
                Heard::Event(event) => Arrival::Win(clock.now(), event),
                Heard::Clipboard => Arrival::Clipboard(clock.now()),
            };
            // It fails only once the recording has ended.
            let _ = sender.send(Message::Arrived(arrival));
        })
    };
    spawn_hook_thread(ThreadPriority::Highest, vec![hook], true, sink)?;
    let sender = to.clone();
    let sink = Arc::new(move |raised: windows::core::Result<_>| {
        let message = match raised {
            Ok(raised) => Message::Arrived(Arrival::Uia(raised)),
            Err(error) => Message::Fault(format!("an event's sender: {error}")),
        };
        let _ = sender.send(message);
    });
    listen(capture.uia(), clock, sink)
        .map_err(|error| format!("UI Automation refused its events: {error}"))
}

/// Passes on the driver's lines until they end, or waits `seconds`.
fn drive(seconds: Option<u64>, to: &mpsc::Sender<Message>) {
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
}

/// The file with its markers.
struct Recording {
    file: BufWriter<File>,
    markers: Markers,
}

impl Recording {
    fn round(&mut self, capture: &mut Capture, arrived: &mut Vec<Arrival>) -> Result<(), String> {
        if arrived.is_empty() {
            return Ok(());
        }
        let lines = capture.round(std::mem::take(arrived));
        self.write(&lines)
    }

    fn told(&mut self, capture: &mut Capture, line: &str) -> Result<(), String> {
        let told: Told =
            serde_json::from_str(line).map_err(|error| format!("the driver's line: {error}"))?;
        let lines = match told {
            Told::Marker(line) => self.markers.told(*line)?,
            Told::Helper { helper } => {
                let process = capture.helped(helper);
                vec![process.ok_or_else(|| format!("process {helper} cannot be read"))?]
            }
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
