//! One of NVDA's two recording runs of a scenario file
//! (`docs/design/rewrite/scenarios.md`): the recorder starts, then the pinned
//! NVDA, the scenario's steps run with each one's marker told to the
//! recorder, and both exit. Its world and NVDA's speech are left in its
//! artifacts, and [`keep`] takes both runs' into the scenario's folder.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_scenario::files::{self, Found};
use verbatim_scenario::scenario::{Action, Evidence, Marker, Reference};
use verbatim_scenario::speech::{self, Both, Units};
use verbatim_world::format::{Line as WorldLine, Reader, ReaderEvent, StepEnd, WorldTime};

use crate::nvda_capture::{Capture, Did, Entry};
use crate::recorder::{Input, Recorder};
use crate::scenario::{Scenario, workspace_root};
use crate::scenario_file as file;
use crate::speech::{FrameSource, RequestSink, SpeechCollector};
use crate::timeline::Timeline;
use crate::{artifacts, compare};

/// The environment variable that makes a scenario file's test one of NVDA's
/// runs: 1 or 2.
pub const ENV: &str = "VERBATIM_E2E_NVDA_RUN";

/// Which of NVDA's runs is asked for.
///
/// # Panics
///
/// Panics if it is neither.
#[must_use]
pub fn asked() -> Option<u8> {
    let run = std::env::var(ENV).ok()?;
    match run.as_str() {
        "1" => Some(1),
        "2" => Some(2),
        _ => panic!("{ENV} is {run:?}, not 1 or 2"),
    }
}

/// Where NVDA's run `run` of `name` leaves what it makes: beside the live
/// run's, which each live run empties.
fn artifacts_of(name: &str, run: u8) -> PathBuf {
    artifacts::scenario_dir(&artifacts::artifacts_root(), &format!("{name}-nvda-{run}"))
}

const WORLD: &str = "world.jsonl";

/// How long NVDA says nothing after it has handled a step for the step to be
/// over, by the step's verb and its evidence's kind: twice the longest gap
/// measured for them, and never under [`SHORTEST`].
const SETTLE: &[(&str, &str, Duration)] = &[];

const SHORTEST: Duration = Duration::from_millis(500);

/// How long for a kind not yet measured, whose run prints its gap.
const UNMEASURED: Duration = Duration::from_secs(10);

/// A run under way.
struct Run {
    recorder: Recorder,
    capture: Capture,
    /// Where in NVDA's log the next step's speech starts.
    from: usize,
}

/// A step that ended, as its range of NVDA's log.
type Range = std::ops::Range<usize>;

impl Run {
    fn now(&self) -> WorldTime {
        self.recorder.clock.at(verbatim_process::clock::counter())
    }

    fn reader(&mut self, event: ReaderEvent) -> io::Result<()> {
        let t = self.now();
        self.recorder.tell(&nvda(t, event))
    }

    /// Waits until NVDA has said all it says of what is not a step.
    fn settle(&mut self) -> io::Result<()> {
        self.capture.settle(self.from, None, UNMEASURED)?;
        self.from = self.capture.log.0.len();
        Ok(())
    }

    /// Does one step, and waits until NVDA has handled it.
    fn step(
        &mut self,
        scenario: &mut Scenario,
        (marker, action, until): (&Marker, &Action, Option<&Evidence>),
    ) -> io::Result<Range> {
        self.capture.take_arrived()?;
        let late = self.capture.log.speech(self.from..self.capture.log.0.len());
        if !late.is_empty() {
            return Err(io::Error::other(format!(
                "NVDA said {late:?} after the step before had ended, so its settle time is too short"
            )));
        }
        let from = self.from;
        let before = match until {
            Some(until) => file::before(until, scenario)?,
            None => None,
        };
        let t = self.now();
        self.recorder.tell(&marker.at(t))?;
        file::perform(action, scenario)?;
        if let Some(until) = until {
            file::held(until, before, scenario)?;
        }
        let evidence_t = self.now();
        let kind = marker.until.as_deref().unwrap_or("");
        let kind = kind.split(' ').next().unwrap_or("");
        let measured = SETTLE
            .iter()
            .find(|(verb, evidence, _)| *verb == marker.action && *evidence == kind)
            .map(|(_, _, quiet)| (*quiet).max(SHORTEST));
        let settled =
            self.capture
                .settle(from, Some((action, until)), measured.unwrap_or(UNMEASURED))?;
        let clock = self.recorder.clock;
        let handled_t = clock.at(settled.handled);
        if measured.is_none() {
            let spoke = clock.at(settled.spoke).0.saturating_sub(handled_t.0) / 1_000;
            println!(
                "settle time of {} until {kind}: NVDA last spoke {spoke} ms after it handled the step",
                marker.action
            );
        }
        self.from = self.capture.log.0.len();
        for key in self.capture.log.keys(from..self.from, clock) {
            self.recorder.tell(&key)?;
        }
        if kind == "next" {
            let said = self.capture.log.speech(from..self.from);
            if !said.is_empty() {
                return Err(io::Error::other(format!(
                    "{} says {said:?}, so it cannot end with the next step",
                    marker.heading()
                )));
            }
        } else {
            let end = StepEnd {
                t: self.now(),
                n: marker.n,
                evidence_t,
                handled_t,
            };
            self.recorder.tell(&WorldLine::End(end))?;
        }
        Ok(from..self.from)
    }

    /// Runs the scenario's fixtures and steps. Answers where the speech of
    /// each unit of its body is.
    fn walk(&mut self, found: &Found, scenario: &mut Scenario) -> io::Result<Vec<Range>> {
        self.settle()?;
        for fixture in &found.scenario.fixtures {
            file::open(found, fixture, scenario, &mut |_, text| {
                self.capture.hear(self.from, text)?;
                self.settle()
            })?;
        }
        let file = &found.scenario;
        let markers = file.markers();
        let mut markers = markers.iter();
        let mut next = || {
            markers
                .next()
                .ok_or_else(|| io::Error::other("a step has no marker"))
        };
        for step in &file.setup {
            self.step(scenario, (next()?, &step.action, step.until.as_ref()))?;
        }
        let mut units = Vec::new();
        for unit in &file.body {
            let from = self.from;
            for action in &unit.joined {
                self.step(scenario, (next()?, action, None))?;
            }
            let last = self.step(scenario, (next()?, &unit.action, Some(&unit.until)))?;
            units.push(from..last.end);
        }
        for step in &file.teardown {
            self.step(scenario, (next()?, &step.action, step.until.as_ref()))?;
        }
        Ok(units)
    }
}

fn nvda(t: WorldTime, event: ReaderEvent) -> WorldLine {
    WorldLine::Reader(Reader {
        t,
        reader: "nvda".to_owned(),
        event,
    })
}

/// Runs `found`'s scenario with NVDA, the `run`th time.
///
/// # Errors
///
/// Returns an error if the scenario has no NVDA reference, or when the run
/// made no recording that may be kept.
pub fn record(found: &'static Found, run: u8) -> io::Result<()> {
    let name = &found.scenario.name;
    if let Reference::None(reason) = &found.scenario.reference {
        return Err(io::Error::other(format!(
            "{name} has no NVDA run: {reason}"
        )));
    }
    let dir = artifacts_of(name, run);
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)?;
    let mut scenario = Scenario::recording_with(file::document(found)?)?;
    let recorded = recorded(found, &mut scenario, &dir);
    // Whatever happened, what shows why is kept and the desktop is cleared.
    let mut problems = scenario.clean_up();
    if let Err(error) = fs::write(dir.join("timeline.txt"), scenario.timeline().render()) {
        problems.push(format!("the timeline: {error}"));
    }
    recorded?;
    if problems.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(problems.join("\n")))
    }
}

fn recorded(
    found: &'static Found,
    scenario: &mut Scenario,
    dir: &std::path::Path,
) -> io::Result<()> {
    let file = &found.scenario;
    let program = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| workspace_root().join("target"), PathBuf::from)
        .join(r"debug\verbatim-recorder.exe");
    let recorder = Recorder::start(&program, &dir.join(WORLD), &commit()?)?;
    let started = recorder.clock.at(verbatim_process::clock::counter());
    recorder.tell(&nvda(started, ReaderEvent::Started))?;
    let timeline = scenario.timeline().clone();
    let heard = {
        let input: Input = recorder.input()?;
        // A helper's process line is the world's from when it registered.
        move |entry: &Entry| match entry.did {
            Did::Helper(helper) => input.tell(&serde_json::json!({ "helper": helper })),
            _ => Ok(()),
        }
    };
    let capture = Capture::start(&dir.join("nvda"), &file.settings, timeline, heard)?;
    let version = capture.version.clone();
    let mut run = Run {
        recorder,
        capture,
        from: 0,
    };
    if let (pin, Some(false) | None) = compare::submodule_pin(&workspace_root(), &version) {
        return Err(io::Error::other(format!(
            "the installed NVDA is {version}, not the pinned build {pin}"
        )));
    }
    run.reader(ReaderEvent::Ready)?;
    let walked = run.walk(found, scenario);
    fs::write(dir.join("log.txt"), format!("{:#?}", run.capture.log.0))?;
    let units = walked?;
    run.capture.exit()?;
    run.reader(ReaderEvent::Exited)?;
    let log = &run.capture.log;
    let said: Units<Both> = file
        .headings()
        .into_iter()
        .zip(units)
        .map(|(headings, range)| {
            let said = log.speech(range);
            (headings, Both([said.clone(), said]))
        })
        .collect();
    fs::write(dir.join(files::NVDA), speech::write_nvda(&file.name, &said))?;
    run.recorder.finish()
}

/// The commit the recorder was built from.
fn commit() -> io::Result<String> {
    use std::os::windows::process::CommandExt as _;
    let output = Command::new("git")
        .creation_flags(crate::CREATE_NO_WINDOW)
        .args(["rev-parse", "HEAD"])
        .current_dir(workspace_root())
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("git could not name the commit"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Takes both runs' worlds and speech into the scenario's folder.
///
/// # Errors
///
/// Returns an error if a run left none, or a file cannot be written.
pub fn keep(found: &Found) -> io::Result<()> {
    let name = &found.scenario.name;
    let folder = found.folder();
    fs::create_dir_all(&folder)?;
    let mut runs = Vec::new();
    for run in [1, 2] {
        let text = fs::read_to_string(artifacts_of(name, run).join(files::NVDA))?;
        runs.push(speech::parse_nvda(&text).map_err(io::Error::other)?);
    }
    let second = runs.pop().unwrap_or_default();
    let first = runs.pop().unwrap_or_default();
    let both: Units<Both> = first
        .into_iter()
        .zip(second)
        .map(|((headings, Both([one, _])), (_, Both([two, _])))| (headings, Both([one, two])))
        .collect();
    fs::write(folder.join(files::NVDA), speech::write_nvda(name, &both))?;
    for (run, world) in (1..).zip(files::WORLDS) {
        fs::copy(artifacts_of(name, run).join(WORLD), folder.join(world))?;
    }
    Ok(())
}

/// The speech connection of a recording run, which hears nothing and is
/// always idle: the run takes NVDA's speech from its capture.
pub(crate) fn no_speech(timeline: Timeline) -> io::Result<SpeechCollector> {
    let (answers, frames) = mpsc::channel();
    let idle = AlwaysIdle {
        answers: Some(answers),
        asked: 0,
    };
    SpeechCollector::comparing(Box::new(Answers(frames)), Box::new(idle), timeline)
}

struct Answers(mpsc::Receiver<Frame>);

impl FrameSource for Answers {
    fn next_frame(&mut self) -> io::Result<Frame> {
        self.0
            .recv()
            .map_err(|_| io::Error::from(io::ErrorKind::ConnectionAborted))
    }
}

struct AlwaysIdle {
    answers: Option<mpsc::Sender<Frame>>,
    asked: u64,
}

impl RequestSink for AlwaysIdle {
    fn send(&mut self, _request: Request) -> io::Result<u64> {
        self.asked += 1;
        let answer = Frame::Reply {
            to: self.asked,
            payload: ReplyPayload::Ok,
        };
        self.answers
            .as_ref()
            .and_then(|answers| answers.send(answer).ok())
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(self.asked)
    }

    fn shutdown(&mut self) -> io::Result<()> {
        self.answers = None;
        Ok(())
    }
}
