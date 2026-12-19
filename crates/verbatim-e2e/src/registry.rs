//! The scenario registry: every live scenario as one named definition,
//! [`ScenarioDef`], made from a scenario file
//! (`docs/design/rewrite/scenarios.md`, "The scenario file").
//!
//! One identifier, [`ScenarioDef::name`], the scenario file's stem, is used
//! everywhere a scenario needs naming: the test in `tests/e2e.rs` wrapping
//! it (so `cargo test -p verbatim-e2e --test e2e <name> -- --exact` selects
//! exactly one scenario), `cargo xtask e2e <name>`, and the per-scenario
//! artifacts directory ([`crate::artifacts::scenario_dir`]).
//!
//! [`run`] has `Scenario::clean_up` close everything the scenario opened,
//! by process id or window, failing the run when something will not close,
//! and `Scenario`'s `Drop` impl does the same after a panic.
//!
//! Every scenario is in the end-to-end suite, which CI's `e2e` job and
//! `cargo test -p verbatim-e2e` run.
//!
//! A scenario that is local-only cannot hold on GitHub's Windows Server
//! runner, for the reason its file gives, with what would let it run there
//! again, such as Windows 11 Notepad, or a fault of the runner's that
//! Verbatim accepts; it is the one record of a scenario taken off GitHub's
//! runs. Every other run includes it; GitHub's `e2e` job sets
//! [`SKIP_LOCAL_ONLY_ENV`] and leaves it out of its groups (`cargo xtask
//! e2e-plan` reads the files), and [`run_named`] fails a local-only
//! scenario that runs anyway with the variable set, so a skip is never
//! reported as a pass. The skip comes from that setting alone, never from
//! detecting the machine.
//!
//! In compare mode ([`crate::compare`]), an exploration tool,
//! [`run_named`] runs a scenario against NVDA instead, with [`run`]'s
//! order, and writes its report. Every entry says whether compare mode
//! can run it, its [`Compare`]: a scenario file refuses it, since its file
//! drives NVDA's recording runs instead.

use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};

use verbatim_log::{Category, Selection};
use verbatim_scenario::files::Found;
use verbatim_scenario::scenario::{Check, Start};

use crate::artifacts::{self, OutpostCrash, RunResult, ScenarioSummary};
use crate::compare::{self, ReportHeader};
use crate::scenario::{
    Opened, Scenario, launch_evidence_of, write_launch_evidence, write_start_failure,
};
use crate::scenario_file::Walked;
use crate::speech::{FailurePoint, SpeechFailure};
use crate::{nvda_run, scenario_file};

/// Environment variable that, set to `1`, says the run is not on a Windows
/// 11 desktop, so the local-only scenarios ([`ScenarioDef::local_only`])
/// must not run: GitHub's `e2e` job sets it and leaves them out of the
/// scenarios it names, and one that runs anyway fails rather than
/// reporting a pass. Unset, empty, or `0` runs them. Nothing detects the
/// machine.
pub const SKIP_LOCAL_ONLY_ENV: &str = "VERBATIM_E2E_SKIP_LOCAL_ONLY";

/// Whether `def` is skipped on a run whose [`SKIP_LOCAL_ONLY_ENV`] holds
/// `setting` (`None` when it is unset): only a local-only scenario is ever
/// skipped, and only when the setting is `1`.
///
/// # Errors
///
/// Returns an error naming the variable when `setting` is anything but
/// unset, empty, `0`, or `1`, so a mistyped setting fails the run rather
/// than silently running or skipping.
pub fn skips(def: &ScenarioDef, setting: Option<&str>) -> Result<bool, String> {
    let skip_local_only = match setting.unwrap_or("") {
        "" | "0" => false,
        "1" => true,
        other => {
            return Err(format!(
                "{SKIP_LOCAL_ONLY_ENV} is {other:?}; set it to 1 to skip the local-only scenarios, or 0 or nothing to run them"
            ));
        }
    };
    Ok(skip_local_only && def.local_only.is_some())
}

/// Whether compare mode ([`crate::compare`]) can run a scenario against
/// NVDA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compare {
    /// Compare mode runs it.
    Runs,
    /// Compare mode refuses it, for this reason: it needs Verbatim itself,
    /// such as Verbatim's own menu, or NVDA's speech for it could not be
    /// compared, such as a progress bar's tones, which the transcript
    /// add-on does not record.
    Refused(&'static str),
}

/// One named scenario, made from its file. See this module's own doc
/// comment for why [`name`](Self::name) is the single identifier used
/// everywhere.
#[derive(Debug, Clone, Copy)]
pub struct ScenarioDef {
    /// Selects this scenario: its test's name
    /// (`cargo test -p verbatim-e2e --test e2e <name> -- --exact`), its
    /// name on `cargo xtask e2e`, its artifacts directory name, and its
    /// recording file name prefix.
    pub name: &'static str,
    /// Whether compare mode can run it.
    pub compare: Compare,
    /// Why this scenario cannot hold on GitHub's Windows Server runner,
    /// such as needing Windows 11 Notepad's spell checker, with what would
    /// let it run there again; `None` for most. Every other run includes
    /// it; a run with [`SKIP_LOCAL_ONLY_ENV`] set to `1`, as GitHub's `e2e`
    /// job sets it, skips it ([`skips`]).
    pub local_only: Option<&'static str>,
    /// What its file says.
    pub found: &'static Found,
}

impl ScenarioDef {
    /// The scenario of a file.
    #[must_use]
    pub fn of_file(found: &'static Found) -> Self {
        let scenario = &found.scenario;
        Self {
            name: &scenario.name,
            compare: Compare::Refused(
                "its file drives NVDA's recording runs (cargo xtask scenario nvda)",
            ),
            local_only: scenario.local_only.as_deref(),
            found,
        }
    }

    /// Whether its reader starts as its body's first step (`start body`).
    fn starts_in_body(&self) -> bool {
        self.found.scenario.start == Start::InBody
    }

    /// Whether its logs are to hold the last thing said's one trace.
    fn is_traced(&self) -> bool {
        self.found.scenario.check == Some(Check::Traced)
    }

    /// The lines Verbatim logs unless [`crate::scenario::LOG_ENV`] says
    /// otherwise: the events' routine detail for `check traced`, none for
    /// those of every other run.
    fn lines(&self) -> Option<Selection> {
        self.is_traced().then_some(Selection::DebugOf {
            first: Category::Events,
            rest: Vec::new(),
        })
    }

    /// What its start opens before the reader starts: a `start body`
    /// scenario's text box.
    fn opened(&self) -> io::Result<Option<Opened>> {
        scenario_file::opened(self.found)
    }

    fn set_up(&self, scenario: &mut Scenario) -> io::Result<scenario_file::Live> {
        scenario_file::Live::set_up(self.found, scenario)
    }
}

/// Every scenario: those of the scenario files.
pub fn every() -> impl Iterator<Item = ScenarioDef> {
    scenario_file::walked().iter().map(ScenarioDef::of_file)
}

/// Looks up a scenario by [`ScenarioDef::name`].
#[must_use]
pub fn find(name: &str) -> Option<ScenarioDef> {
    every().find(|def| def.name == name)
}

/// The speech every scenario starts with: Verbatim's start sound, heard in
/// full, then, for a recorded run on the rewrite, the recording's
/// announcement of its level, heard in full before the focus, as ruled
/// (`books/dev/src/explanation/design/recording.md`, "Enabling a recording"), which
/// NVDA has none of (NVDA's `core.py` 739). The announcement of the
/// desktop, which has the focus once every window is minimized
/// (`Scenario::launch`), follows; no scenario asserts it
/// ([`Scenario::desktop_speech`] gives it, unused).
#[must_use]
pub fn startup_speech(scenario: &Scenario) -> Vec<crate::speech::Expected> {
    let mut speech = vec![crate::speech::heard("sound: start")];
    speech.extend(scenario.recording_announcement().map(crate::speech::heard));
    speech
}

/// Hears the reader's start, before setup: Verbatim's start speech, and
/// the desktop.
fn hear_start(mode: Mode, scenario: &mut Scenario) {
    if mode == Mode::Verbatim {
        let expected = startup_speech(scenario);
        scenario.speech().expect_sequence(&expected);
    }
    // The desktop's announcement is not heard: the desktop is only waited
    // for in front.
    crate::scenarios::desktop_in_front(scenario);
}

/// Looks up `name` and runs it: the body of every scenario's `#[test]` in
/// `crates/verbatim-e2e/tests/e2e.rs`. Those tests are `#[ignore]`d, so a
/// workspace test run lists them as ignored rather than running them, and
/// the end-to-end job runs them with `--ignored`.
///
/// # Panics
///
/// Panics if `name` is not registered; if [`crate::ENDPOINT_ENV`] is unset,
/// since a live scenario that cannot reach an agent has not passed; if the
/// scenario is local-only and [`SKIP_LOCAL_ONLY_ENV`] is `1`, since such a
/// run leaves it out of the scenarios it names instead; if [`compare::ENV`] names another scenario,
/// as a harness error naming both ([`compare::selects`]); and if the
/// scenario itself fails.
pub fn run_named(name: &str) {
    let Some(def) = find(name) else {
        panic!(
            "no scenario named {name:?} is registered; known scenarios: {}",
            every().map(|def| def.name).collect::<Vec<_>>().join(", ")
        );
    };
    let setting = std::env::var(SKIP_LOCAL_ONLY_ENV).ok();
    match skips(&def, setting.as_deref()) {
        Ok(true) => panic!(
            "{name:?} runs only on a Windows 11 desktop, and {SKIP_LOCAL_ONLY_ENV} is 1: such a run leaves the local-only scenarios out of the scenarios it names rather than running them"
        ),
        Ok(false) => {}
        Err(error) => panic!("{error}"),
    }
    assert!(
        crate::endpoint().is_some(),
        "{} is not set: a live scenario needs a running agent (books/dev/src/how-to/e2e.md)",
        crate::ENDPOINT_ENV
    );
    if let Some(run) = nvda_run::asked() {
        let _run_lock = hold_run_lock(def.name);
        nvda_run::record(def.found, run).unwrap_or_else(|error| panic!("{name}: {error}"));
        return;
    }
    let comparing = compare::selects(name, std::env::var(compare::ENV).ok().as_deref())
        .unwrap_or_else(|error| panic!("{error}"));
    run(
        &def,
        if comparing {
            Mode::Compare
        } else {
            Mode::Verbatim
        },
    );
}

/// Takes the workspace's run lock, `target/e2e-run.lock`, for one run of
/// the scenario `name`, from before it clears its artifacts until it has
/// archived them; the lock is released when the returned file is dropped,
/// or when this process ends however it ends. Panics, before the run
/// touches anything, when another test process holds it: two runs at once
/// share the desktop, the stage and the artifacts, and a second run
/// started while a first was saving its recording deleted the first's
/// artifacts folder under it. The in-process lock (`Scenario`'s) does not
/// cover this, since each `cargo test` is its own process.
fn hold_run_lock(name: &str) -> std::fs::File {
    let folder = crate::scenario::workspace_root().join("target");
    let path = folder.join("e2e-run.lock");
    // `target` is missing when cargo builds elsewhere (`CARGO_TARGET_DIR`).
    let file = std::fs::create_dir_all(&folder)
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)
        })
        .unwrap_or_else(|error| {
            panic!(
                "scenario {name:?}: could not open the run lock {}: {error}",
                path.display()
            )
        });
    match file.try_lock() {
        Ok(()) => file,
        Err(std::fs::TryLockError::WouldBlock) => panic!(
            "scenario {name:?}: another scenario run in this workspace holds {}; scenarios run one at a time, so wait for that run's test process to exit",
            path.display()
        ),
        Err(std::fs::TryLockError::Error(error)) => panic!(
            "scenario {name:?}: could not take the run lock {}: {error}",
            path.display()
        ),
    }
}

/// What a run of a scenario runs against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// A Verbatim the run launches, every assertion checked.
    Verbatim,
    /// NVDA, in compare mode ([`crate::compare`]): asserting nothing, and
    /// writing what the scenario expects Verbatim to say beside what NVDA
    /// said as `compare.txt` in the run's artifacts, and printing it.
    Compare,
}

/// Runs one scenario in `mode` and fails it, after collecting everything,
/// if anything went wrong.
///
/// The order: refuse, in compare mode, a scenario it cannot run, giving
/// why ([`Compare::Refused`]); start from the
/// minimized desktop, launching Verbatim, or with NVDA's transcript
/// connected ([`Scenario::compare_with`]); assert Verbatim's startup speech
/// ([`startup_speech`]), or hear NVDA's desktop as an ordinary step; run
/// setup and the body, which ends by asserting that nothing more was said;
/// release any key still held. Against Verbatim: check that none of
/// Verbatim's own processes exited unexpectedly; quit Verbatim and check it exited with
/// code 0 and its outposts shut down cleanly; take the speech Verbatim
/// sent, until the speech connection ends after a clean quit, or what has
/// arrived after a failed one. In compare mode, take the steps instead.
/// Then close everything the scenario opened; collect the logs, latency
/// report, crash dumps, and the run's recording, or
/// write the comparison's report; write the summary and archive the run.
/// Each step after the body runs whatever happened before it, and every
/// problem it meets is a failure of the run, reported together with the
/// body's own. In compare mode none of the checks on Verbatim runs, so it
/// passes unless the harness itself fails, never on what was said.
fn run(def: &ScenarioDef, mode: Mode) {
    if mode == Mode::Compare
        && let Compare::Refused(why) = def.compare
    {
        panic!(
            "scenario {:?} cannot be compared with NVDA: {why}",
            def.name
        );
    }
    let _run_lock = hold_run_lock(def.name);
    let dir = artifacts::scenario_dir(&artifacts::artifacts_root(), def.name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap_or_else(|error| {
            panic!(
                "scenario {:?}: could not clear the previous run's artifacts in {}: {error}",
                def.name,
                dir.display()
            )
        });
    }

    let started = def.opened().and_then(|before| match mode {
        Mode::Verbatim => Scenario::launch_with(None, before, def.lines()),
        Mode::Compare => Scenario::compare_with(None, before),
    });
    let mut scenario = started.unwrap_or_else(|error| {
        record_launch_evidence(&dir, &error);
        panic!("scenario {:?}: starting the run failed: {error}", def.name)
    });
    let mut foreground = vec![format!("before setup: {}", scenario.foreground_report())];
    let mut problems: Vec<String> = Vec::new();

    let body_outcome = caught(|| {
        // A scenario that starts the reader in its body hears its start
        // there.
        if !def.starts_in_body() {
            hear_start(mode, &mut scenario);
        }
        let mut created = def
            .set_up(&mut scenario)
            .unwrap_or_else(|error| panic!("scenario {:?}: setup failed: {error}", def.name));
        let walked = created.walk(&mut scenario);
        scenario.expect_nothing_more();
        walked
    });
    // When the body ended, so the recording's check can tell that the video
    // reaches it: on the performance counter, which the run's recording
    // places on its clock (`books/dev/src/explanation/design/recording.md`, "The recording process").
    let body_end = verbatim_process::clock::counter();
    let last_said = FailurePoint::now(scenario.timeline()).trace;
    // Where the body failed, with what it failed with: a failed speech
    // assertion records its own point, and any other failure's is the
    // step under way now, before the teardown adds to the timeline.
    let body_failure = body_outcome.as_ref().err().map(|payload| {
        payload.downcast_ref::<SpeechFailure>().map_or_else(
            || {
                (
                    panic_message(payload.as_ref()),
                    FailurePoint::now(scenario.timeline()),
                )
            },
            |failure| (failure.message.clone(), failure.point.clone()),
        )
    });
    let dumps_verbatim = body_outcome
        .as_ref()
        .err()
        .and_then(|payload| payload.downcast_ref::<SpeechFailure>())
        .is_some_and(wants_verbatim_dump);
    // An application that stopped responding is asked what it waits on
    // at once, before anything else, while it may still hang; then the
    // machine's load is read, for every failure, since a window wait or a
    // speech wait that ran out on a stalled runner looks like any other;
    // then the processes are dumped, within one deadline: Verbatim when a
    // wait for its speech ran out or a window not responding is its own,
    // and any other application with a window not responding.
    let body_failure = body_failure.map(|(message, point)| {
        let mut message = message;
        if let Some(note) = scenario.record_not_responding_wait_chains() {
            message = format!("{message}\n{note}");
        }
        if let Some(note) = scenario.record_runner_load() {
            message = format!("{message}\n{note}");
        }
        for note in scenario.record_dumps(dumps_verbatim) {
            message = format!("{message}\n{note}");
        }
        (message, point)
    });
    // A key the body held, as Control through a tab switcher, is released
    // first, whether the body passed or failed, so nothing after it runs
    // with a modifier down.
    problems.extend(scenario.release_held_keys());

    let steps = match mode {
        Mode::Compare => Some(scenario.speech().take_steps()),
        Mode::Verbatim => {
            problems.extend(check_and_quit(&mut scenario));
            None
        }
    };
    problems.extend(scenario.clean_up());
    problems.extend(scenario.collect_run_artifacts(&dir));
    if def.is_traced() && mode == Mode::Verbatim && body_outcome.is_ok() {
        problems.extend(artifacts::untraced(&dir, last_said));
    }
    let outpost_crashes = if let Some(steps) = &steps {
        problems.extend(write_comparison(def, &scenario, &dir, steps));
        None
    } else {
        verbatim_artifacts(&mut scenario, &dir, body_end, &mut problems)
    };
    foreground.push(format!("after cleanup: {}", scenario.cleanup_report()));
    let optional_utterances: Vec<String> = scenario
        .speech()
        .optional_outcomes()
        .iter()
        .map(ToString::to_string)
        .collect();
    // Every utterance of the run with its event's time, the rows
    // `latency.csv` holds.
    let latency = (mode == Mode::Verbatim).then(|| scenario.speech().latency_rows());
    // The failure's report, made once the logs holding its step's trace
    // and the flight recorder are collected, reads the timeline after the
    // scenario is gone.
    let timeline = scenario.timeline().clone();
    drop(scenario);
    if let Err(error) = write_foreground(&dir, &foreground) {
        problems.push(format!("could not write the foreground record: {error}"));
    }

    let first_error = body_failure
        .as_ref()
        .map(|(message, _)| message.as_str())
        .or_else(|| problems.first().map(String::as_str));
    let walked = body_outcome.as_ref().ok().copied();
    let result = match (first_error, walked) {
        (Some(error), _) => RunResult::failed(error),
        (None, Some(Walked::NoSnapshot)) => RunResult::NoSnapshot,
        (None, Some(Walked::HeldToSnapshot)) => RunResult::Pass,
        // A failed body always has its failure, taken above.
        (None, None) => RunResult::failed("the body failed"),
    };
    report_outpost_crashes(def.name, outpost_crashes.as_deref());
    report_optional_utterances(def.name, &optional_utterances);
    let mut summary = ScenarioSummary::new(def.name, result.clone(), latency.as_deref());
    summary.outpost_crashes = outpost_crashes;
    summary.optional_utterances = optional_utterances;
    if let Err(error) = summary.write(&dir) {
        problems.push(format!("could not write the run summary: {error}"));
    }
    if let Err(error) =
        artifacts::archive_run(&artifacts::artifacts_root(), def.name, &dir, &result)
    {
        problems.push(format!("could not archive the run's artifacts: {error}"));
    }
    println!(
        "scenario {:?}: {}",
        def.name,
        match (mode, body_outcome.is_ok() && problems.is_empty()) {
            (Mode::Verbatim, true) => result.word(),
            (Mode::Verbatim, false) => "fail",
            (Mode::Compare, true) => "compared with NVDA",
            (Mode::Compare, false) => "harness error in its comparison with NVDA",
        }
    );
    let problems = problems.join("\n");
    let failure = match body_failure {
        Some((message, point)) if problems.is_empty() => Some((message, point)),
        Some((message, point)) => Some((
            format!(
                "{message}\n\nscenario {:?} also failed after its body:\n{problems}",
                def.name
            ),
            point,
        )),
        None if problems.is_empty() => None,
        None => Some((
            format!("scenario {:?} failed after its body:\n{problems}", def.name),
            FailurePoint::now(&timeline),
        )),
    };
    // Every failure is reported in full, with the inputs around it: the
    // panic carries the whole report, which the panic hook prints here,
    // once; the `failures:` section only points to it.
    if let Some((message, point)) = failure {
        let lines = artifacts::failure_lines(&dir, point.trace).map_err(|error| error.to_string());
        panic!(
            "{}",
            point.report(
                &message,
                &timeline,
                lines.as_deref().map_err(String::as_str)
            )
        );
    }
}

/// Against Verbatim, after the body: checks that none of its own processes
/// exited unexpectedly;
/// quits it, checking its outposts shut down cleanly; and takes its speech
/// until the speech connection ends, the evidence that every frame it sent
/// has been taken, so `latency.csv` and the summary cover the run's last
/// utterance, or, after a failed quit, which may leave the connection open,
/// what has arrived. Returns the problems it met.
fn check_and_quit(scenario: &mut Scenario) -> Vec<String> {
    let mut problems = Vec::new();
    match scenario.unexpected_exits() {
        Ok(exits) => problems.extend(exits.into_iter().map(|exit| {
            format!(
                "Verbatim's process {} (pid {}) exited unexpectedly: exit code {:?}{}",
                exit.image,
                exit.pid,
                exit.exit_code,
                if exit.abnormal {
                    ", abnormally (a crash)"
                } else {
                    ""
                }
            )
        })),
        Err(error) => problems.push(format!("could not read Verbatim's process exits: {error}")),
    }
    match scenario.quit_verbatim() {
        Ok(()) => {
            match scenario.outposts_shut_down_cleanly() {
                Ok(found) => problems.extend(found),
                Err(error) => problems.push(format!(
                    "could not check that Verbatim's outposts shut down cleanly: {error}"
                )),
            }
            if let Err(problem) = scenario.speech().take_until_the_end() {
                problems.push(problem);
            }
        }
        Err(error) => {
            problems.push(format!("quitting Verbatim failed: {error}"));
            scenario.speech().take_remaining();
        }
    }
    problems
}

/// Against Verbatim, once its artifacts are collected: reads which
/// outposts crashed, saves the recording, and checks that no Windows
/// Terminal window the run did not open appeared, adding each problem to
/// `problems`. Returns the outposts that crashed, when they could be read.
fn verbatim_artifacts(
    scenario: &mut Scenario,
    dir: &std::path::Path,
    body_end_counter: i64,
    problems: &mut Vec<String>,
) -> Option<Vec<OutpostCrash>> {
    let outpost_crashes = match scenario.outpost_crashes(dir) {
        Ok(crashes) => Some(crashes),
        Err(error) => {
            problems.push(format!("could not read which outposts crashed: {error}"));
            None
        }
    };
    if let Err(error) = scenario.finish_recording(dir, body_end_counter) {
        problems.push(format!("the recording could not be saved: {error}"));
    }
    match scenario.foreign_terminal_windows() {
        Ok(windows) => problems.extend(windows.into_iter().map(|window| {
            format!(
                "a Windows Terminal window the run did not open appeared: {:?} (pid {}, class {})",
                window.title, window.pid, window.class
            )
        })),
        Err(error) => problems.push(format!(
            "could not check for Windows Terminal windows the run did not open: {error}"
        )),
    }
    outpost_crashes
}

/// In compare mode, writes the report of `steps` as `compare.txt` in
/// `dir` and prints it. Returns the problems it met.
fn write_comparison(
    def: &ScenarioDef,
    scenario: &Scenario,
    dir: &std::path::Path,
    steps: &[compare::CompareStep],
) -> Vec<String> {
    let (nvda_version, quiet) = scenario
        .nvda_run()
        .map(|(version, quiet)| (version.to_owned(), quiet))
        .expect("compare mode runs against NVDA");
    let (pin, pin_matches) =
        compare::submodule_pin(&crate::scenario::workspace_root(), &nvda_version);
    let header = ReportHeader {
        scenario: def.name.to_owned(),
        date: artifacts::utc_date(std::time::SystemTime::now()),
        nvda_version,
        pin,
        pin_matches,
        quiet,
    };
    // The run's token in the harness's window titles written as its
    // label, so a report names it in the same way on both sides and in
    // every run.
    let report = compare::substituted(
        &compare::render_report(&header, steps),
        &[("run".to_owned(), crate::scenario::run_token().to_owned())],
    );
    // Written to the handle itself, past the test harness's capture, so
    // the report shows for a run that passes.
    let _ = io::stdout().write_all(format!("{report}\n").as_bytes());
    match std::fs::write(dir.join(compare::REPORT_FILE_NAME), &report) {
        Ok(()) => Vec::new(),
        Err(error) => vec![format!("could not write the comparison: {error}")],
    }
}

thread_local! {
    /// How many [`caught`] calls this thread is inside.
    static CAUGHT_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Whether a body that failed with `failure` dumps Verbatim: when a wait
/// for its speech ran out, the one failure where Verbatim may be stuck,
/// and not when its speech differed.
fn wants_verbatim_dump(failure: &SpeechFailure) -> bool {
    failure.waited_out
}

/// Runs a scenario's setup, body or teardown, catching a panic, whose
/// message the scenario's report then carries; while it runs,
/// [`panic_is_reported_later`] is true on this thread, so the suite's panic
/// hook does not print that message a first time.
fn caught<R>(part: impl FnOnce() -> R) -> std::thread::Result<R> {
    CAUGHT_DEPTH.with(|depth| depth.set(depth.get() + 1));
    let result = panic::catch_unwind(AssertUnwindSafe(part));
    CAUGHT_DEPTH.with(|depth| depth.set(depth.get() - 1));
    result
}

/// Whether a panic on this thread now is caught by a scenario and its
/// message printed in the scenario's report, for the suite's panic hook.
#[must_use]
pub fn panic_is_reported_later() -> bool {
    CAUGHT_DEPTH.with(std::cell::Cell::get) > 0
}

/// The scenarios this test process has run, and the outpost crashes they
/// saw, for [`report_outpost_crashes`]'s running total. The suite runs
/// every scenario in one test process, so the total on its last scenario's
/// line is the suite's.
static OUTPOST_CRASH_TOTALS: Mutex<(usize, usize)> = Mutex::new((0, 0));

/// Writes one line to stderr after each scenario: the outpost crashes it
/// saw, each with its pid, exit code and dump, and the running total of
/// crashes and scenarios in this test process, so a run's crash frequency
/// is known. It is written to the stderr handle itself rather than with
/// `eprintln!`, which the test harness captures and shows only for a
/// failed test, so the line appears for a passing scenario too.
fn report_outpost_crashes(name: &str, crashes: Option<&[OutpostCrash]>) {
    let (total, scenarios) = {
        let mut totals = OUTPOST_CRASH_TOTALS
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        totals.0 += crashes.map_or(0, <[OutpostCrash]>::len);
        totals.1 += 1;
        *totals
    };
    let seen = crashes.map_or_else(
        || "could not be read".to_owned(),
        |crashes| {
            std::iter::once(crashes.len().to_string())
                .chain(crashes.iter().map(ToString::to_string))
                .collect::<Vec<_>>()
                .join("; ")
        },
    );
    let line = format!(
        "scenario {name:?}: outpost crashes: {seen}; in this test run so far: {total} in {scenarios} scenario(s)\n"
    );
    let _ = io::stderr().write_all(line.as_bytes());
}

/// Writes one line to stderr for each optional utterance the scenario
/// asserted (`crate::speech::optional`), saying what became of it: absent,
/// heard in full, or cut off, and how many times when repeated, so a
/// change in how often the application causes it stays visible. Like
/// [`report_outpost_crashes`], it writes to the stderr handle itself, so
/// the lines appear for a passing scenario too.
fn report_optional_utterances(name: &str, outcomes: &[String]) {
    let mut lines = String::new();
    for outcome in outcomes {
        let _ = writeln!(lines, "scenario {name:?}: optional utterance {outcome}");
    }
    let _ = io::stderr().write_all(lines.as_bytes());
}

/// The message a panic carried, for reporting it beside other problems:
/// its text, or a failed speech assertion's message.
#[must_use]
pub fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
        })
        .or_else(|| {
            payload
                .downcast_ref::<SpeechFailure>()
                .map(|failure| failure.message.clone())
        })
        .unwrap_or_else(|| "(a panic with no message)".to_owned())
}

/// Writes what a failed launch's error carries, recorded when its
/// document's window did not open or take the foreground in time (the wait
/// chains, the machine's load, and the launched process's facts and
/// minidump), or when Verbatim did not become ready (its stderr log), to
/// the scenario's artifacts in `dir`; a launch fails before there is a
/// scenario to collect them.
fn record_launch_evidence(dir: &std::path::Path, error: &io::Error) {
    if let Some(evidence) = launch_evidence_of(error)
        && let Err(write) = write_launch_evidence(dir, std::slice::from_ref(evidence))
    {
        eprintln!("could not write what was recorded of the launch: {write}");
    }
    if let Err(write) = write_start_failure(dir, error) {
        eprintln!("could not write Verbatim's stderr log from the failed start: {write}");
    }
}

/// Records what held the foreground before setup and after cleanup.
fn write_foreground(dir: &std::path::Path, lines: &[String]) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("foreground.txt"), lines.join("\n") + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waited_out_failure_dumps_verbatim_and_a_mismatch_does_not() {
        let failure = |waited_out| SpeechFailure {
            message: String::new(),
            point: FailurePoint::now(&crate::timeline::Timeline::new()),
            waited_out,
        };
        assert!(wants_verbatim_dump(&failure(true)));
        assert!(!wants_verbatim_dump(&failure(false)));
    }

    /// The scenarios of the files, each with its local-only reason
    /// replaced by `local_only`'s.
    fn fixture(local_only: [Option<&'static str>; 2]) -> Vec<ScenarioDef> {
        every()
            .take(2)
            .zip(local_only)
            .map(|(def, local_only)| ScenarioDef { local_only, ..def })
            .collect()
    }

    #[test]
    fn find_locates_a_real_registered_scenario() {
        assert!(find("verbatim_menu_exit").is_some());
        assert!(find("no_such_scenario").is_none());
    }

    #[test]
    fn the_skip_setting_skips_exactly_the_local_only_scenarios() {
        let scenarios = fixture([None, Some("a reason")]);
        let skipped: Vec<bool> = scenarios
            .iter()
            .map(|def| skips(def, Some("1")).expect("1 is a valid setting"))
            .collect();
        assert_eq!(skipped, vec![false, true]);
    }

    #[test]
    fn every_scenario_runs_when_the_skip_setting_is_unset_empty_or_0() {
        let scenarios = fixture([None, Some("a reason")]);
        for setting in [None, Some(""), Some("0")] {
            for def in &scenarios {
                assert_eq!(skips(def, setting), Ok(false), "{setting:?} {}", def.name);
            }
        }
    }

    #[test]
    fn an_unrecognized_skip_setting_is_an_error() {
        let scenarios = fixture([None, None]);
        let error = skips(&scenarios[0], Some("yes")).expect_err("yes is not a valid setting");
        assert!(error.contains(SKIP_LOCAL_ONLY_ENV), "{error}");
    }

    #[test]
    fn no_two_scenarios_share_a_name() {
        let mut names = std::collections::HashSet::new();
        let shared: Vec<_> = every().filter(|def| !names.insert(def.name)).collect();
        assert!(shared.is_empty(), "{shared:?}");
    }
}
