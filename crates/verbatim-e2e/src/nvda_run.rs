//! One of NVDA's runs of a scenario file (`docs/design/rewrite/scenarios.md`):
//! the pinned NVDA starts, alone, the scenario's steps run, and it exits.
//! NVDA's speech is left in its artifacts, and [`keep`] takes the two runs'
//! into the scenario's folder as `nvda.txt`.

use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_process::instance;
use verbatim_scenario::files::{self, Found};
use verbatim_scenario::scenario::{Fixture, Reference, Scenario as File, Step};
use verbatim_scenario::speech::{self, Both, Steps};

use crate::nvda_capture::{self, Nvda};
use crate::scenario::{Scenario, workspace_root};
use crate::speech::{FrameSource, RequestSink, SpeechCollector};
use crate::timeline::Timeline;
use crate::{artifacts, compare, scenario_file};

/// The environment variable that makes a scenario file's test one of NVDA's
/// runs, one of [`RUNS`].
pub const ENV: &str = "VERBATIM_E2E_NVDA_RUN";

/// The runs in their order, each of NVDA alone: two, so that `nvda.txt`
/// holds where NVDA's own runs differ.
pub const RUNS: [&str; 2] = ["1", "2"];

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

/// The longest gap measured for each kind of wait, from NVDA having handled
/// what is waited for to the last it said of it. A step's kind is its last
/// verb and its evidence's kind; the others are the run's start, a fixture's
/// opening and the run's end.
///
/// Measured on 2026-12-17 with NVDA alpha-58022,732d1ce2, each wait lasting
/// [`UNMEASURED`], in 20 runs of `dialog_in_notepad`, 10 of
/// `switching_windows` and two of `explorer_focus`. The comments count the waits.
const SETTLE: &[(&str, Duration)] = &[
    (START, Duration::ZERO),                  // 32
    ("open notepad", Duration::ZERO),         // 30
    ("open explorer-folder", Duration::ZERO), // 12
    ("open text-box", Duration::ZERO),        // 10
    ("press until focus", Duration::ZERO),    // 72
    ("press until handled", Duration::ZERO),  // 20
    ("hold until handled", Duration::ZERO),   // 20
    ("hold until focus", Duration::ZERO),     // 10
    ("close until focus", Duration::ZERO),    // 10
    ("front until focus", Duration::ZERO),    // 10
    (END, Duration::ZERO),                    // 32
];

/// The wait for NVDA to have reported the focus as it starts.
const START: &str = "start";

/// The wait after the last step has ended, which has no next step to find
/// its late speech by.
const END: &str = "end";

/// NVDA's multi-press timeout, so that a key is not taken as a double press.
const SHORTEST: Duration = Duration::from_millis(500);

/// How long for a kind not yet measured, whose run prints its gap.
const UNMEASURED: Duration = Duration::from_secs(10);

/// How long NVDA says nothing for a wait of `kind` to be over, when it is
/// measured: its longest gap, and never under [`SHORTEST`].
fn measured(kind: &str) -> Option<Duration> {
    let known = SETTLE.iter().find(|known| known.0 == kind)?;
    Some(known.1.max(SHORTEST))
}

/// A run under way: it owns NVDA, so dropping it asks NVDA to exit without
/// waiting for it, on a path that has failed already; the run's cleanup
/// ends NVDA if it does not exit.
struct Run {
    nvda: Nvda,
    /// The longest a wait lasts: [`UNMEASURED`], but in this module's tests.
    longest: Duration,
    /// Where in NVDA's log the next step's speech starts.
    from: usize,
}

impl Run {
    /// Waits until NVDA has said something that holds `text` of `fixture`,
    /// which is opening, and then all it says.
    fn hear(&mut self, fixture: &Fixture, text: &str) -> io::Result<()> {
        self.nvda.hear(self.from, text)?;
        self.settle(&format!("open {}", fixture.name()), None)?;
        self.from = self.nvda.log.0.len();
        Ok(())
    }

    /// Waits until NVDA has handled `step`, or what is queued when there is
    /// none, and has then said all it says. `kind` is the wait's in
    /// [`SETTLE`].
    fn settle(&mut self, kind: &str, step: Option<&Step>) -> io::Result<()> {
        let measured = measured(kind);
        let quiet = measured.unwrap_or(UNMEASURED).min(self.longest);
        let settled = self.nvda.settle(self.from, step, quiet)?;
        if measured.is_none() {
            let spoke = millis(settled.handled, settled.spoke);
            println!(
                "settle time of {kind}: NVDA last spoke {spoke} ms after it handled what was waited for"
            );
        }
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
        act(step, &mut self.nvda)?;
        let verb = step.then.last().unwrap_or(&step.action).verb();
        let kind = format!("{verb} until {}", step.until.kind());
        let settled = self.settle(&kind, Some(step));
        // First, since a key that NVDA ignored is why it would not settle.
        self.nvda.log.check_keys(from..self.nvda.log.0.len())?;
        settled?;
        self.from = self.nvda.log.0.len();
        Ok(from..self.from)
    }

    /// Walks the scenario's steps, each done by what `open` answers once it
    /// has opened the fixtures, and ends NVDA. It leaves NVDA's log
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
        let said = ranges.into_iter().map(|range| self.nvda.log.speech(range));
        let both = said.map(|said| Both([said.clone(), said]));
        let said = scenario.headings().into_iter().zip(both).collect();
        fs::write(
            dir.join(files::NVDA),
            speech::write_nvda(&scenario.name, &said),
        )
    }

    /// Answers where in NVDA's log each step's speech is.
    fn walk<A: FnMut(&Step, &mut Nvda) -> io::Result<()>>(
        &mut self,
        scenario: &File,
        open: impl FnOnce(&mut Self) -> io::Result<A>,
    ) -> io::Result<Vec<Range<usize>>> {
        self.settle(START, None)?;
        self.from = self.nvda.log.0.len();
        let mut act = open(self)?;
        let steps = scenario.steps.iter();
        let ranges = steps
            .map(|step| self.step(step, &mut act))
            .collect::<io::Result<_>>()?;
        self.settle(END, None)?;
        self.refuse_late_speech()?;
        Ok(ranges)
    }
}

/// The milliseconds from the performance counter's `from` to its `to`, none
/// when `to` came first.
fn millis(from: i64, to: i64) -> u64 {
    let ticks = to.saturating_sub(from).max(0).unsigned_abs();
    ticks.saturating_mul(1_000) / verbatim_process::clock::frequency()
}

/// Runs `found`'s scenario with NVDA, as `run` of [`RUNS`].
///
/// # Errors
///
/// Returns an error when the run left no speech that may be kept.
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
    let mut scenario = Scenario::recording_with(scenario_file::opened(found)?)?;
    let ran = ran(found, &mut scenario, &dir);
    // Whatever happened, what shows why is kept and the desktop is cleared.
    let mut problems = scenario.clean_up();
    if let Err(error) = fs::write(dir.join("timeline.txt"), scenario.timeline().render()) {
        problems.push(format!("the timeline: {error}"));
    }
    match (ran, problems.is_empty()) {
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

/// What keeps a run from starting.
#[derive(Default)]
struct Preflight {
    /// An NVDA runs, which the run's would end.
    nvda: bool,
    /// A Verbatim runs, which would speak and take keys beside NVDA.
    verbatim: bool,
    /// The lock keys that are on, which the scenarios expect off.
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
            nvda: scenario.agent().nvda_running()?,
            verbatim: instance::is_running()?,
            locks,
        })
    }

    /// Refuses the run, saying all there is to do, one thing to a line.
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
            "NVDA's run did not start.\n{}\nThen run the command again.",
            wrong.join("\n")
        )))
    }
}

/// Runs NVDA through `found`'s steps, leaving its speech in `dir`.
fn ran(found: &'static Found, scenario: &mut Scenario, dir: &Path) -> io::Result<()> {
    Preflight::read(scenario)?.check()?;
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
        timeline,
    )?;
    let run = Run {
        nvda,
        longest: UNMEASURED,
        from: 0,
    };
    let version = &run.nvda.version;
    if let (pin, Some(false) | None) = compare::submodule_pin(&workspace_root(), version) {
        return Err(io::Error::other(format!(
            "the installed NVDA is {version}, but NVDA's runs are made with {pin}. Install that build, then run the command again."
        )));
    }
    run.record(&found.scenario, dir, |run| {
        let windows = scenario_file::open(
            found,
            scenario_file::Opener::Nvda,
            scenario,
            &mut |_, fixture, text| run.hear(fixture, text),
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

/// Takes both runs' speech into the scenario's folder.
///
/// # Errors
///
/// Returns an error if a run left none, or if a file cannot be written.
pub fn keep(found: &Found) -> io::Result<()> {
    let runs = RUNS.map(|run| artifacts_of(&found.scenario.name, run));
    keep_runs(&found.scenario, &runs, &found.folder())
}

/// What NVDA said in each step of a run.
fn said(run: &Path) -> io::Result<Steps<Both>> {
    let text = fs::read_to_string(run.join(files::NVDA))?;
    speech::parse_nvda(&text).map_err(io::Error::other)
}

/// Writes `nvda.txt` into `folder` from the speech of `runs`.
fn keep_runs(scenario: &File, runs: &[PathBuf; 2], folder: &Path) -> io::Result<()> {
    let both = said(&runs[0])?.into_iter().zip(said(&runs[1])?);
    let both = both
        .map(|((heading, Both([one, _])), (_, Both([two, _])))| (heading, Both([one, two])))
        .collect();
    fs::create_dir_all(folder)?;
    let nvda = folder.join(files::NVDA);
    if nvda.exists() {
        fs::remove_file(&nvda)?;
    }
    fs::write(nvda, speech::write_nvda(&scenario.name, &both))
}

/// The speech connection of NVDA's run, which hears nothing and is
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
    use std::thread;

    use verbatim_scenario::scenario::Evidence;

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

    /// A run whose NVDA answers the runner's numbers by `answer` and exits
    /// when it is told no more.
    fn run(mut answer: impl FnMut(&mut Plugin, u64) -> String + Send + 'static) -> (Run, Plugin) {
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
        plugin.send(r#"[1,"ready","2026.1"]"#);
        let nvda = Nvda::connected(stream, Duration::from_secs(20), Timeline::new());
        let run = Run {
            nvda: nvda.expect("it is ready"),
            longest: Duration::ZERO,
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
    fn a_run_is_refused_with_all_there_is_to_do() {
        assert!(Preflight::default().check().is_ok());
        let all = Preflight {
            nvda: true,
            verbatim: true,
            locks: vec!["Num Lock"],
        };
        assert_eq!(
            all.check().expect_err("refused").to_string(),
            "NVDA's run did not start.\n\
             NVDA is running. Exit it.\n\
             Verbatim is running. Exit it.\n\
             Num Lock is on. Turn it off.\n\
             Then run the command again."
        );
    }

    #[test]
    fn only_a_measured_kind_waits_less_than_the_long_wait() {
        for (kind, gap) in SETTLE {
            let quiet = measured(kind).expect("in the table");
            assert!(quiet >= SHORTEST.max(*gap) && quiet < UNMEASURED, "{kind}");
        }
        assert_eq!(measured("open windows-terminal"), None);
        assert_eq!(measured("type until caret"), None);
    }

    const ONE_STEP: &str = "body\npress a\n  until handled";
    const KEY: &str = r#"[1,"key",[65,30,16,"a",null,2]]"#;

    /// `explorer_focus` from its first wait to the speech it leaves.
    #[test]
    fn a_scenario_is_run_from_its_fixtures_to_its_speech() {
        let scenario = &scenario("explorer_focus").scenario;
        let runs = [
            TempFolder::new("e2e-nvda-run-walk-1"),
            TempFolder::new("e2e-nvda-run-walk-2"),
        ];
        for folder in &runs {
            let (run, mut plugin) = run(|_, number| quiet(number));
            let ran = run.record(scenario, folder, |run| {
                plugin.say(1, "Inner not selected 1 of 4");
                run.hear(&scenario.fixtures[0], "Inner")?;
                Ok(move |step: &Step, _: &mut Nvda| {
                    plugin.send(r#"[1,"key",[40,80,17,"",null,2]]"#);
                    let Evidence::Focus(name) = &step.until else {
                        panic!("a focus");
                    };
                    plugin.say(step.n + 1, &format!("{name} {}", step.n));
                    plugin.send(&format!(r#"[5,"event",["gainFocus","{name}"]]"#));
                    Ok(())
                })
            });
            ran.expect("ran");
        }

        let kept = TempFolder::new("e2e-nvda-run-walk-kept");
        let folders = [runs[0].to_path_buf(), runs[1].to_path_buf()];
        keep_runs(scenario, &folders, &kept).expect("kept");
        let said = fs::read_to_string(kept.join(files::NVDA)).expect("the speech");
        assert!(
            said.starts_with("# NVDA's speech for explorer_focus.\n\nstep 1: press downarrow\nsay alpha 1\n\nstep 2: press downarrow\nsay beta 2\n"),
            "{said}"
        );
    }

    /// NVDA drops a focus's speech that has expired and says nothing of it.
    #[test]
    fn speech_that_nvda_drops_is_cut_off_and_ends_the_step() {
        let folder = TempFolder::new("e2e-nvda-run-dropped");
        let scenario = File::parse("x", ONE_STEP).expect("parses");
        // The step's first answer has its speech pending, its second not.
        let (run, mut plugin) =
            run(|_, number| format!(r#"[4,"answer",[{number},{}]]"#, number == 4));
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
        let (run, mut plugin) = run(|plugin, number| {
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
        let (mut run, mut plugin) = run(|_, number| quiet(number));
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
        let (run, plugin) = run(|_, number| quiet(number));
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
        let (run, plugin) = run(|_, number| quiet(number));
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = listener.local_addr().expect("an address");
        // This one never hears that it is told no more.
        let mut deaf = Plugin(TcpStream::connect(address).expect("connects"));
        deaf.send(r#"[1,"ready","2026.1"]"#);
        let (stream, _) = listener.accept().expect("accepts");
        let mut nvda =
            Nvda::connected(stream, Duration::ZERO, Timeline::new()).expect("it is ready");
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
