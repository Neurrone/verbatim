//! The recorder: world capture with no speech, no Core and no keyboard hook,
//! run beside another screen reader (`docs/design/rewrite/design.md`, "World
//! capture").

use std::collections::BTreeSet;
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
use verbatim_capture::desktop::{Machine, header, people};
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
    /// Says why these recordings may not join the corpus, and which other
    /// applications' text they hold. It changes nothing.
    Check {
        /// The worlds.
        #[arg(required = true)]
        worlds: Vec<PathBuf>,
    },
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

fn main() -> ExitCode {
    let result = match Cli::parse() {
        Cli::Record {
            output,
            commit,
            seconds,
        } => {
            // UI Automation's detach code can hang or crash a client.
            match record(&output, commit, seconds) {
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

/// Refuses a recording that may not join the corpus, once it has said whose
/// text it holds and every text of the desktop and the taskbar.
fn check(path: &Path) -> Result<(), String> {
    let name = path.display();
    let refused = |error: &dyn std::fmt::Display| format!("{name}: {error}");
    let world = std::fs::read_to_string(path).map_err(|error| refused(&error))?;
    let others = verbatim_world::others(&world).map_err(|error| refused(&error))?;
    for other in others {
        println!("{name}: holds text of {other}");
    }
    let shell = verbatim_world::shell_texts(&world).map_err(|error| refused(&error))?;
    let shell: BTreeSet<_> = shell
        .iter()
        .map(|text| (text.fixture, &text.text))
        .collect();
    for (fixture, text) in shell {
        let whose = if fixture { "" } else { ", a person's own" };
        println!("{name}: the desktop or the taskbar shows {text:?}{whose}");
    }
    let people = people().map_err(|error| refused(&error))?;
    let found = verbatim_world::private(&world, &people).map_err(|error| refused(&error))?;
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
    // Dropped last of all here, which the other end waits for.
    let (_running, ended) = mpsc::channel();
    let (messages, waiting) = mpsc::channel();
    let tree = Uia::new(clock).map_err(refused)?;
    let root = tree.root();
    let root = root.map_err(|_| "the desktop's element does not answer".to_owned())?;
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
    hear(&capture.tree, clock, &messages)?;
    recording.write(&capture.start())?;
    let ready = serde_json::json!({"ready": clock});
    println!("{ready}");
    thread::spawn(move || drive(seconds, &messages, &ended));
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

/// Asks for every event of every application.
fn hear(uia: &Uia, clock: Clock, to: &mpsc::Sender<Message>) -> Result<(), String> {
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
                let mut lines = self.markers.told(*line)?;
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
