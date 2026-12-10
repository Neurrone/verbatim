//! One of NVDA's runs of a scenario file (`docs/design/rewrite/scenarios.md`):
//! the recorder starts, then the pinned NVDA, the scenario's steps run with
//! each one's marker told to the recorder, and both exit. Its world and NVDA's
//! speech are left in its artifacts, and [`keep`] takes the two recorded runs'
//! into the scenario's folder, unless the recorder changed what NVDA said.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_process::instance;
use verbatim_scenario::files::{self, Found};
use verbatim_scenario::scenario::{Reference, Scenario as File, Step};
use verbatim_scenario::speech::{self, Both, Steps};
use verbatim_world::format::{Line as WorldLine, Reader, ReaderEvent, StepEnd, WorldTime};

use crate::nvda_capture::{self, Nvda};
use crate::recorder::{Clock, Recorder};
use crate::scenario::{Scenario, workspace_root};
use crate::speech::{FrameSource, RequestSink, SpeechCollector};
use crate::timeline::Timeline;
use crate::{artifacts, compare, scenario_file};

/// The environment variable that makes a scenario file's test one of NVDA's
/// runs, one of [`RUNS`].
pub const ENV: &str = "VERBATIM_E2E_NVDA_RUN";

/// The environment variable that names the commit the recorder was built
/// from.
pub const COMMIT_ENV: &str = "VERBATIM_E2E_RECORDER_COMMIT";

/// The runs in their order. In those alone, the recorder reads nothing. One
/// comes before each recorded run, so that a busy machine slows both kinds.
pub const RUNS: [&str; 4] = [ALONE[0], RECORDED[0], ALONE[1], RECORDED[1]];

const ALONE: [&str; 2] = ["alone-1", "alone-2"];
const RECORDED: [&str; 2] = ["1", "2"];

/// Which of NVDA's runs is asked for.
///
/// # Panics
///
/// Panics if it is none of them.
#[must_use]
pub fn asked() -> Option<&'static str> {
    let asked = std::env::var(ENV).ok()?;
    let run = RUNS.into_iter().find(|run| *run == asked);
    Some(run.unwrap_or_else(|| panic!("{ENV} is {asked:?}, not one of {RUNS:?}")))
}

/// Where NVDA's run `run` of `name` leaves what it makes: beside the live
/// run's, which each live run empties.
fn artifacts_of(name: &str, run: &str) -> PathBuf {
    artifacts::scenario_dir(&artifacts::artifacts_root(), &format!("{name}-nvda-{run}"))
}

const WORLD: &str = "world.jsonl";

/// How long NVDA says nothing after it has handled a step for the step to be
/// over, by the step's last verb and its evidence's kind: the longest gap measured
/// for them, and never under [`SHORTEST`].
const SETTLE: &[(&str, &str, Duration)] = &[];

/// NVDA's multi-press timeout, so that a key is not taken as a double press.
const SHORTEST: Duration = Duration::from_millis(500);

/// How long for a kind not yet measured, whose run prints its gap.
const UNMEASURED: Duration = Duration::from_secs(10);

/// A run under way: it owns NVDA and then the recorder, so dropping it asks
/// NVDA to exit and then ends the recorder within a bound, without waiting
/// for NVDA, which may still be telling the recorder things as it ends, on
/// a path that has failed already; the run's cleanup ends NVDA if it does
/// not exit.
struct Run {
    nvda: Nvda,
    recorder: Recorder,
    clock: Clock,
    /// [`UNMEASURED`], but in this module's tests.
    unmeasured: Duration,
    /// Where in NVDA's log the next step's speech starts.
    from: usize,
}

impl Run {
    fn now(&self) -> io::Result<WorldTime> {
        self.clock.at(verbatim_process::clock::counter())
    }

    fn tell_reader(&self, event: ReaderEvent) -> io::Result<()> {
        let reader = reader(self.clock, event)?;
        self.recorder.input.tell(&reader)
    }

    /// Waits until NVDA has said something that holds `text`, and then all it
    /// says.
    fn hear(&mut self, text: &str) -> io::Result<()> {
        self.nvda.hear(self.from, text)?;
        self.settle()
    }

    /// Waits until NVDA has said all it says of what is not a step.
    fn settle(&mut self) -> io::Result<()> {
        self.nvda.settle(self.from, None, self.unmeasured)?;
        self.from = self.nvda.log.0.len();
        Ok(())
    }

    /// Fails when NVDA has said more since the last step ended.
    fn refuse_late_speech(&mut self) -> io::Result<()> {
        self.nvda.take_arrived()?;
        let late = self.nvda.log.speech(self.from..self.nvda.log.0.len());
        if late.is_empty() {
            return Ok(());
        }
        Err(io::Error::other(format!(
            "NVDA said {late:?} after the step before had ended, so its settle time is too short"
        )))
    }

    /// Does one step by `act`, and waits until NVDA has handled it. Answers
    /// its range of NVDA's log.
    fn step(
        &mut self,
        step: &Step,
        act: &mut dyn FnMut(&Step, &mut Nvda) -> io::Result<()>,
    ) -> io::Result<Range<usize>> {
        self.refuse_late_speech()?;
        let from = self.from;
        let marker = WorldLine::Step(step.marker(self.now()?));
        self.recorder.input.tell(&marker)?;
        act(step, &mut self.nvda)?;
        let evidence_t = self.now()?;
        let verb = step.then.last().unwrap_or(&step.action).verb();
        let kind = step.until.kind();
        let measured = SETTLE
            .iter()
            .find(|known| (known.0, known.1) == (verb, kind));
        let quiet = measured.map_or(self.unmeasured, |known| known.2.max(SHORTEST));
        let settled = self.nvda.settle(from, Some(step), quiet);
        // First, since a key that NVDA ignored is why it would not settle.
        let keys = self
            .nvda
            .log
            .keys(from..self.nvda.log.0.len(), self.clock)?;
        let settled = settled?;
        let handled_t = self.clock.at(settled.handled)?;
        if measured.is_none() {
            let spoke = self.clock.at(settled.spoke)?.0.saturating_sub(handled_t.0) / 1_000;
            println!(
                "settle time of {verb} until {kind}: NVDA last spoke {spoke} ms after it handled the step"
            );
        }
        self.from = self.nvda.log.0.len();
        for key in keys {
            self.recorder.input.tell(&key)?;
        }
        self.recorder.input.tell(&WorldLine::End(StepEnd {
            t: self.now()?,
            n: step.n,
            evidence_t,
            handled_t,
        }))?;
        Ok(from..self.from)
    }

    /// Walks the scenario's steps, each done by what `open` answers once it
    /// has opened the fixtures, and ends both processes. It leaves NVDA's log
    /// and its speech in `dir`.
    fn record<A: FnMut(&Step, &mut Nvda) -> io::Result<()>>(
        mut self,
        scenario: &File,
        dir: &Path,
        open: impl FnOnce(&mut Self) -> io::Result<A>,
    ) -> io::Result<()> {
        let walked = self.walk(scenario, open);
        fs::write(dir.join("log.txt"), format!("{:#?}", self.nvda.log.0))?;
        let ranges = walked?;
        self.nvda.exit()?;
        self.tell_reader(ReaderEvent::Exited)?;
        let said = ranges.into_iter().map(|range| self.nvda.log.speech(range));
        let both = said.map(|said| Both([said.clone(), said]));
        let said = scenario.headings().into_iter().zip(both).collect();
        fs::write(
            dir.join(files::NVDA),
            speech::write_nvda(&scenario.name, &said),
        )?;
        self.recorder.finish()
    }

    /// Answers where in NVDA's log each step's speech is.
    fn walk<A: FnMut(&Step, &mut Nvda) -> io::Result<()>>(
        &mut self,
        scenario: &File,
        open: impl FnOnce(&mut Self) -> io::Result<A>,
    ) -> io::Result<Vec<Range<usize>>> {
        self.settle()?;
        let mut act = open(self)?;
        let steps = scenario.steps.iter();
        let ranges = steps
            .map(|step| self.step(step, &mut act))
            .collect::<io::Result<_>>()?;
        // The last step's late speech has no next step to be found by.
        self.nvda.settle(self.from, None, self.unmeasured)?;
        self.refuse_late_speech()?;
        Ok(ranges)
    }
}

/// The world's line for what happens to NVDA now.
fn reader(clock: Clock, event: ReaderEvent) -> io::Result<WorldLine> {
    Ok(WorldLine::Reader(Reader {
        t: clock.at(verbatim_process::clock::counter())?,
        reader: "nvda".to_owned(),
        event,
    }))
}

/// Runs `found`'s scenario with NVDA, as `run` of [`RUNS`].
///
/// # Errors
///
/// Returns an error when the run made no recording that may be kept.
pub fn record(found: &'static Found, run: &str) -> io::Result<()> {
    if let Reference::None(why) = &found.scenario.reference {
        return Err(io::Error::other(format!(
            "NVDA runs no reference none scenario: {why}"
        )));
    }
    let dir = artifacts_of(&found.scenario.name, run);
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)?;
    let mut scenario =
        Scenario::recording_with(scenario_file::document(found)?, found.scenario.reader)?;
    let recorded = recorded(found, &mut scenario, run, &dir);
    // Whatever happened, what shows why is kept and the desktop is cleared.
    let mut problems = scenario.clean_up();
    if let Err(error) = fs::write(dir.join("timeline.txt"), scenario.timeline().render()) {
        problems.push(format!("the timeline: {error}"));
    }
    match (recorded, problems.is_empty()) {
        (Ok(()), true) => Ok(()),
        (Ok(()), false) => Err(io::Error::other(problems.join("\n"))),
        (Err(error), true) => Err(error),
        // What the cleanup had to end is reported beside why the run failed.
        (Err(error), false) => Err(io::Error::other(format!(
            "{error}\nthen the cleanup: {}",
            problems.join("\n")
        ))),
    }
}

/// The lock keys, by the names the agent and a person know them.
const LOCKS: [(&str, &str); 3] = [
    ("capslock", "Caps Lock"),
    ("numlock", "Num Lock"),
    ("scrolllock", "Scroll Lock"),
];

/// What keeps a recording from starting.
#[derive(Default)]
struct Preflight {
    /// An NVDA runs, which the recording's would end.
    nvda: bool,
    /// A Verbatim runs, whose reads and held keys the world would hold.
    verbatim: bool,
    /// The lock keys that are on. A world has every one off until a key line
    /// says otherwise.
    locks: Vec<&'static str>,
}

impl Preflight {
    fn read(scenario: &mut Scenario) -> io::Result<Self> {
        let mut locks = Vec::new();
        for (key, name) in LOCKS {
            if scenario.key_toggled(key)? {
                locks.push(name);
            }
        }
        Ok(Self {
            nvda: nvda_capture::is_running()?,
            verbatim: instance::is_running()?,
            locks,
        })
    }

    /// Refuses the recording, saying all there is to do, one thing to a line.
    fn check(&self) -> io::Result<()> {
        let running = [(self.nvda, "NVDA"), (self.verbatim, "Verbatim")];
        let running = running.iter().filter(|(running, _)| *running);
        let mut wrong: Vec<String> = running
            .map(|(_, reader)| format!("{reader} is running. Exit it."))
            .collect();
        wrong.extend(
            self.locks
                .iter()
                .map(|key| format!("{key} is on. Turn it off.")),
        );
        if wrong.is_empty() {
            return Ok(());
        }
        Err(io::Error::other(format!(
            "the recording did not start.\n{}\nThen run the command again.",
            wrong.join("\n")
        )))
    }
}

fn recorded(
    found: &'static Found,
    scenario: &mut Scenario,
    run: &str,
    dir: &Path,
) -> io::Result<()> {
    Preflight::read(scenario)?.check()?;
    let commit = std::env::var(COMMIT_ENV).map_err(|error| {
        io::Error::other(format!(
            "{COMMIT_ENV}: {error}. cargo xtask scenario nvda sets it, so record with that."
        ))
    })?;
    let mut command = recorder();
    command
        .args(["--commit", &commit, "--output"])
        .arg(dir.join(WORLD));
    if ALONE.contains(&run) {
        command.arg("--nothing");
    }
    let (recorder, clock) = Recorder::start(&mut command)?;
    recorder.input.tell(&reader(clock, ReaderEvent::Started)?)?;
    let timeline = scenario.timeline().clone();
    let nvda = Nvda::start(
        &dir.join("nvda"),
        |command, args| {
            let slave = scenario.launch_unwindowed(command, args)?;
            // Checked on every run, since cleanup ends NVDA only through
            // the slave's job.
            scenario
                .wait_for_job_process(slave, nvda_capture::IMAGE, nvda_capture::JOIN)
                .map(|_| ())
                .map_err(|error| {
                    io::Error::other(format!(
                        "NVDA did not start in its slave's job, through which the run's cleanup ends it: {error}"
                    ))
                })
        },
        recorder.input.clone(),
        clock,
        timeline,
    )?;
    let run = Run {
        nvda,
        recorder,
        clock,
        unmeasured: UNMEASURED,
        from: 0,
    };
    let version = &run.nvda.version;
    if let (pin, Some(false) | None) = compare::submodule_pin(&workspace_root(), version) {
        return Err(io::Error::other(format!(
            "the installed NVDA is {version}, but recordings are made with {pin}. Install that build, then run the command again."
        )));
    }
    run.tell_reader(ReaderEvent::Ready)?;
    run.record(&found.scenario, dir, |run| {
        let windows = scenario_file::open(
            found,
            scenario_file::Opener::Nvda,
            scenario,
            &mut |_, text| run.hear(text),
        )?;
        Ok(move |step: &Step, nvda: &mut Nvda| {
            let mut from = nvda.log.0.len();
            windows.step(step, scenario, &mut |_| {
                from = nvda.speaking(from)?;
                Ok(())
            })
        })
    })
}

/// The recorder's program, as `cargo xtask scenario nvda` built it.
fn recorder() -> Command {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| workspace_root().join("target"), PathBuf::from);
    Command::new(target.join(r"debug\verbatim-recorder.exe"))
}

/// Takes both recorded runs' worlds and speech into the scenario's folder.
///
/// # Errors
///
/// Returns an error if a run left none, if NVDA said something that it did
/// not say alone, or if a file cannot be written.
pub fn keep(found: &Found) -> io::Result<()> {
    let of = |run| artifacts_of(&found.scenario.name, run);
    let (alone, runs) = (ALONE.map(of), RECORDED.map(of));
    keep_runs(&found.scenario, &alone, &runs, &found.folder())
}

/// What NVDA said in each step of a run.
fn said(run: &Path) -> io::Result<Steps<Both>> {
    let text = fs::read_to_string(run.join(files::NVDA))?;
    speech::parse_nvda(&text).map_err(io::Error::other)
}

/// Fails for the steps in which NVDA said beside the recorder what it said in
/// neither run alone.
fn check_undisturbed(alone: &[PathBuf; 2], run: &Path) -> io::Result<()> {
    let [one, two] = [said(&alone[0])?, said(&alone[1])?];
    let mut wrong = String::new();
    let steps = said(run)?.into_iter().zip(one.into_iter().zip(two));
    for ((heading, Both([recorded, _])), ((_, Both([one, _])), (_, Both([two, _])))) in steps {
        let as_recorded = |alone: &Vec<speech::Line>| {
            let mut pairs = alone.iter().zip(&recorded);
            alone.len() == recorded.len() && pairs.all(|(one, other)| one.says_as(other))
        };
        if !as_recorded(&one) && !as_recorded(&two) {
            let [recorded, one, two] = [&recorded, &one, &two].map(|lines| speech::listed(lines));
            let _ = write!(
                wrong,
                "\n{heading}\nrecorded\n{recorded}alone\n{one}alone again\n{two}"
            );
        }
    }
    if wrong.is_empty() {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "the recorder changed what NVDA says, so the recording is not kept{wrong}"
    )))
}

/// Takes the files of `runs` into `folder`, `nvda.txt` last, without which
/// the folder is not whole.
fn keep_runs(
    scenario: &File,
    alone: &[PathBuf; 2],
    runs: &[PathBuf; 2],
    folder: &Path,
) -> io::Result<()> {
    for run in runs {
        check_undisturbed(alone, run)?;
    }
    let both = said(&runs[0])?.into_iter().zip(said(&runs[1])?);
    let both = both
        .map(|((heading, Both([one, _])), (_, Both([two, _])))| (heading, Both([one, two])))
        .collect();
    fs::create_dir_all(folder)?;
    let nvda = folder.join(files::NVDA);
    if nvda.exists() {
        fs::remove_file(&nvda)?;
    }
    for (run, world) in runs.iter().zip(files::WORLDS) {
        fs::copy(run.join(WORLD), folder.join(world))?;
    }
    fs::write(nvda, speech::write_nvda(&scenario.name, &both))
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

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write as _};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::os::windows::process::CommandExt as _;
    use std::thread;

    use verbatim_capture::markers::{Markers, Told};
    use verbatim_scenario::scenario::Evidence;
    use verbatim_world::World;

    use verbatim_test_temp::TempFolder;

    use super::*;

    /// The capture's end of a connection, as NVDA's plugin has it.
    struct Plugin(TcpStream);

    impl Plugin {
        fn send(&mut self, line: &str) {
            writeln!(self.0, "{line}").expect("the runner reads");
        }

        /// Says `text`, to its end.
        fn say(&mut self, number: u32, text: &str) {
            self.send(&format!(r#"[2,"say",[{number},"{text}"]]"#));
            self.send(&format!(r#"[3,"said",{number}]"#));
        }
    }

    /// A run whose recorder is a program that keeps every line it is told in
    /// `folder`'s world, and whose NVDA answers the runner's numbers by
    /// `answer` and exits when it is told no more.
    fn run(
        folder: &TempFolder,
        mut answer: impl FnMut(&mut Plugin, u64) -> String + Send + 'static,
    ) -> (Run, Plugin) {
        let mut command = Command::new("cmd");
        command.raw_arg(format!(
            r#"/d /s /c "echo {{"ready":{{"origin":0,"frequency":1000000}}}}& findstr "^" > "{}"""#,
            folder.join(WORLD).display()
        ));
        let (recorder, clock) = Recorder::start(&mut command).expect("a recorder");
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = listener.local_addr().expect("an address");
        let mut plugin = Plugin(TcpStream::connect(address).expect("connects"));
        let (stream, _) = listener.accept().expect("accepts");
        let mut answering = Plugin(plugin.0.try_clone().expect("a copy"));
        thread::spawn(move || {
            let asked = BufReader::new(answering.0.try_clone().expect("a copy"));
            for number in asked.lines().map_while(Result::ok) {
                let number = number.parse().expect("a number");
                let answer = answer(&mut answering, number);
                answering.send(&answer);
            }
            answering.0.shutdown(Shutdown::Both).expect("ends");
        });
        plugin.send(r#"[1,"helper",4242]"#);
        plugin.send(r#"[1,"ready","2026.1"]"#);
        let nvda = Nvda::connected(
            stream,
            Duration::from_secs(20),
            recorder.input.clone(),
            clock,
            Timeline::new(),
        );
        let run = Run {
            nvda: nvda.expect("it is ready"),
            recorder,
            clock,
            unmeasured: Duration::ZERO,
            from: 0,
        };
        (run, plugin)
    }

    fn quiet(number: u64) -> String {
        format!(r#"[4,"answer",[{number},false]]"#)
    }

    fn scenario(name: &str) -> &'static Found {
        let mut walked = scenario_file::walked().iter();
        let found = walked.find(|found| found.scenario.name == name);
        found.expect("the scenario's file")
    }

    #[test]
    fn a_recording_is_refused_with_all_there_is_to_do() {
        assert!(Preflight::default().check().is_ok());
        let all = Preflight {
            nvda: true,
            verbatim: true,
            locks: vec!["Num Lock"],
        };
        assert_eq!(
            all.check().expect_err("refused").to_string(),
            "the recording did not start.\n\
             NVDA is running. Exit it.\n\
             Verbatim is running. Exit it.\n\
             Num Lock is on. Turn it off.\n\
             Then run the command again."
        );
    }

    const ONE_STEP: &str = "body\npress a\n  until handled";
    const KEY: &str = r#"[1,"key",[65,30,16,"a",null,2]]"#;

    /// `explorer_focus` from its first wait to the files it leaves, with
    /// every line it writes read as the recorder reads it.
    #[test]
    fn a_scenario_is_recorded_from_its_fixtures_to_its_files() {
        let scenario = &scenario("explorer_focus").scenario;
        let runs = [
            TempFolder::new("e2e-nvda-run-walk-1"),
            TempFolder::new("e2e-nvda-run-walk-2"),
        ];
        for folder in &runs {
            let (run, mut plugin) = run(folder, |_, number| quiet(number));
            run.tell_reader(ReaderEvent::Ready).expect("told");
            let recorded = run.record(scenario, folder, |run| {
                plugin.say(1, "Inner not selected 1 of 4");
                run.hear("Inner")?;
                Ok(move |step: &Step, _: &mut Nvda| {
                    plugin.send(r#"[1,"key",[40,80,17,"",null,2]]"#);
                    plugin.send(r#"[4,"act",{"set_focus":{"element":"42.1"}}]"#);
                    let Evidence::Focus(name) = &step.until else {
                        panic!("a focus");
                    };
                    plugin.say(step.n + 1, &format!("{name} {}", step.n));
                    plugin.send(&format!(r#"[5,"event",["gainFocus","{name}"]]"#));
                    Ok(())
                })
            });
            recorded.expect("recorded");
        }

        let told = fs::read_to_string(runs[0].join(WORLD)).expect("the recorder's lines");
        let mut markers = Markers::default();
        let mut world = include_str!("../../verbatim-world/tests/worlds/notepad.jsonl")
            .lines()
            .next()
            .expect("a header")
            .to_owned();
        let mut helpers = Vec::new();
        for line in told.lines() {
            match serde_json::from_str(line).unwrap_or_else(|error| panic!("{line}: {error}")) {
                Told::Helper { helper } => helpers.push(helper),
                Told::Marker(line) => {
                    for line in markers.told(*line).expect("a line the driver may write") {
                        world.push('\n');
                        world.push_str(&serde_json::to_string(&line).expect("a line"));
                    }
                }
            }
        }
        assert_eq!(helpers, [4242]);
        let kinds = ["step", "key", "act", "end", "reader"].map(|kind| {
            let start = format!("{{\"{kind}\":");
            world
                .lines()
                .filter(|line| line.starts_with(&start))
                .count()
        });
        assert_eq!(kinds, [6, 6, 6, 6, 2]);
        let steps = World::load(&world)
            .expect("a world")
            .steps()
            .cloned()
            .collect::<Vec<_>>();
        let expected = scenario.steps.iter().zip(&steps);
        let expected: Vec<_> = expected.map(|(step, told)| step.marker(told.t)).collect();
        assert_eq!(steps, expected);

        let kept = TempFolder::new("e2e-nvda-run-walk-kept");
        let folders = [runs[0].to_path_buf(), runs[1].to_path_buf()];
        let other = said_in("walk-other", "step 1: press downarrow", &["beta"]);
        let disturbed = [other.to_path_buf(), other.to_path_buf()];
        let error = keep_runs(scenario, &disturbed, &folders, &kept).expect_err("other words");
        assert_eq!(
            error.to_string(),
            "the recorder changed what NVDA says, so the recording is not kept\n\
             step 1: press downarrow\nrecorded\n  say alpha 1\nalone\n  say beta\nalone again\n  say beta\n"
        );
        assert!(!kept.join(files::NVDA).exists());
        // NVDA alone can differ between its own runs.
        let alone = [other.to_path_buf(), folders[0].clone()];
        keep_runs(scenario, &alone, &folders, &kept).expect("kept");
        let said = fs::read_to_string(kept.join(files::NVDA)).expect("the speech");
        assert!(
            said.starts_with("# NVDA's speech for explorer_focus.\n\nstep 1: press downarrow\nsay alpha 1\n\nstep 2: press downarrow\nsay beta 2\n"),
            "{said}"
        );
        for world in files::WORLDS {
            assert!(kept.join(world).exists());
        }
    }

    /// A run of one step in which NVDA said each of `said`.
    fn said_in(name: &str, heading: &str, said: &[&str]) -> TempFolder {
        let folder = TempFolder::new(&format!("e2e-nvda-run-{name}"));
        let said = said.iter().map(|one| speech::Line::Say((*one).to_owned()));
        let said: Vec<_> = said.collect();
        let steps = vec![(heading.to_owned(), Both([said.clone(), said]))];
        let written = speech::write_nvda(name, &steps);
        fs::write(folder.join(files::NVDA), written).expect("written");
        folder
    }

    /// NVDA drops a focus's speech that has expired and says nothing of it.
    #[test]
    fn speech_that_nvda_drops_is_cut_off_and_ends_the_step() {
        let folder = TempFolder::new("e2e-nvda-run-dropped");
        let scenario = File::parse("x", ONE_STEP).expect("parses");
        // The step's first answer has its speech pending, its second not.
        let (run, mut plugin) = run(&folder, |_, number| {
            format!(r#"[4,"answer",[{number},{}]]"#, number == 4)
        });
        let recorded = run.record(&scenario, &folder, |_| {
            Ok(move |_: &Step, _: &mut Nvda| {
                plugin.send(KEY);
                plugin.send(r#"[2,"say",[1,"Working on it..."]]"#);
                Ok(())
            })
        });
        recorded.expect("recorded");
        let said = fs::read_to_string(folder.join(files::NVDA)).expect("the speech");
        assert!(said.ends_with("press a\ncut Working on it...\n"), "{said}");
    }

    #[test]
    fn speech_after_the_last_step_refuses_the_recording() {
        let folder = TempFolder::new("e2e-nvda-run-late");
        let scenario = File::parse("x", ONE_STEP).expect("parses");
        // Numbers 1 and 2 settle the start, 3 and 4 the step, and 5 the end.
        let (run, mut plugin) = run(&folder, |plugin, number| {
            if number == 5 {
                plugin.say(1, "late");
            }
            quiet(number)
        });
        let recorded = run.record(&scenario, &folder, |_| {
            Ok(move |_: &Step, _: &mut Nvda| {
                plugin.send(KEY);
                Ok(())
            })
        });
        let error = recorded.expect_err("late speech").to_string();
        assert!(error.contains(r#"NVDA said [Say("late")]"#), "{error}");
    }

    #[test]
    fn a_step_goes_on_once_nvda_speaks_again() {
        let folder = TempFolder::new("e2e-nvda-run-then");
        let (mut run, mut plugin) = run(&folder, |_, number| quiet(number));
        plugin.send(r#"[2,"say",[1,"one"]]"#);
        let from = run.nvda.speaking(0).expect("it speaks");
        plugin.send(r#"[3,"say",[2,"two"]]"#);
        let end = run.nvda.speaking(from).expect("it speaks again");
        let said = run.nvda.log.speech(from..end);
        assert_eq!(said, [speech::Line::Cut("two".to_owned())]);
    }

    #[test]
    fn a_run_whose_nvda_ends_fails_at_once() {
        let folder = TempFolder::new("e2e-nvda-run-ended");
        let scenario = File::parse("x", ONE_STEP).expect("parses");
        let (run, plugin) = run(&folder, |_, number| quiet(number));
        let recorded = run.record(&scenario, &folder, |_| {
            Ok(move |_: &Step, _: &mut Nvda| plugin.0.shutdown(Shutdown::Both))
        });
        let error = recorded.expect_err("no NVDA").to_string();
        assert_eq!(error, "NVDA's process ended");
        assert!(folder.join("log.txt").exists());
    }

    #[test]
    fn an_nvda_that_does_not_exit_is_an_error() {
        // Only the error: that the cleanup ends NVDA through its launch's job
        // is the agent's `end_launch`, tested in `verbatim-agent`.
        let folder = TempFolder::new("e2e-nvda-run-quit");
        let (run, plugin) = run(&folder, |_, number| quiet(number));
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = listener.local_addr().expect("an address");
        // This one never hears that it is told no more.
        let mut deaf = Plugin(TcpStream::connect(address).expect("connects"));
        deaf.send(r#"[1,"ready","2026.1"]"#);
        let (stream, _) = listener.accept().expect("accepts");
        let input = run.recorder.input.clone();
        let mut nvda = Nvda::connected(stream, Duration::ZERO, input, run.clock, Timeline::new())
            .expect("it is ready");
        let error = nvda.exit().expect_err("it did not exit");
        assert_eq!(
            error.to_string(),
            "NVDA did not exit in 0ns, so it is ended with its launch at the run's cleanup"
        );
        deaf.0.shutdown(Shutdown::Both).expect("ends");
        drop(nvda);
        drop(run);
        drop(plugin);
    }
}
