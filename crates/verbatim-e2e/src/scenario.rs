//! [`ScenarioRun`]: the lifecycle owner for one live, agent-driven Verbatim run.
//!
//! A scenario launches Verbatim (and, on request, target applications)
//! through the M2 agent, drives it, and cleans up what it opened. Every
//! scenario starts from the same desktop: every window minimized, as the
//! taskbar's Show Desktop leaves it, whether or not the run is recorded.
//! Cleanup ([`ScenarioRun::clean_up`]) closes the windows the scenario opened
//! by the processes that own them when the scenario started that program,
//! and otherwise by the window's handle (a Windows 11 Notepad document by
//! closing its tab, never its window, since Notepad keeps the tabs of a
//! closed window for its next session; the Settings app's window by its
//! title, as [`Closing::ByTitle`] says why). It checks that the processes
//! that owned them have exited when the scenario started that program,
//! and that the process it launched has exited, ending it through the
//! agent's own handle when it has not, and fails the scenario when
//! anything will not close. It then proves nothing was left: every window
//! shown that was not open when the scenario started must have gone,
//! whatever its title has become. Nothing is ever ended by its image name
//! or its title.
//!
//! Configuration is always fixed and isolated, never the developer's own
//! live state. In runner-direct mode (the default; see [`REMOTE_ENV`]),
//! [`ScenarioRun::launch`] copies Verbatim's executables into
//! `target/e2e-stage` under the workspace root and writes
//! [`verbatim_config::Settings::for_e2e`]'s fixed settings there, then
//! launches that staged copy. In remote mode the same settings are written
//! through the agent beside the `verbatim.exe` [`VERBATIM_EXE_ENV`] names
//! on the agent's machine, where the developer copied the stage.
//!
//! The harness waits for evidence, never for time: Verbatim sets an event
//! the agent created when it is ready for input, windows are waited for on
//! window events, processes on their handles, files on folder changes, and
//! speech on the speech connection, each with a timeout that bounds only a
//! hang.
//!
//! In NVDA's reference runs ([`crate::nvda_run`]) no Verbatim is launched,
//! and what needs Verbatim itself, such as its status or its processes, is
//! an error.

mod cleanup;
mod collected;
mod controls;
mod documents;
mod dumps;
mod foreground;
mod images;
mod keys;
mod launch_evidence;
mod names;
mod programs;
mod reader_crash;
mod restart;
mod runner_load;
mod settings;
mod starting;
mod trace_dumps;
mod verbatim_run;
mod wait_chains;

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{ListPosition, WindowInfo};
use verbatim_control::client::{Client as ControlClient, ok_or_error};
use verbatim_control::protocol::{Frame, ReplyPayload, Request, StatusInfo};
use verbatim_scenario::held::Level as Recorded;
use verbatim_scenario::scenario::Step;

use crate::agent_client::AgentClient;
use crate::run_recording::{Mark, RunFolder};
use crate::speech::SpeechCollector;
use crate::timeline::Timeline;
use crate::{ENDPOINT_ENV, endpoint};
use cleanup::Closing;
pub use documents::{Document, Opened, TextBox};
pub(crate) use dumps::ProcessDump;
use dumps::ToDump;
use foreground::describe_foreground;
pub use images::{
    Images, REWRITE, SHARED_PACKAGES, VERBATIM_EXE_ENV, VERBATIM_STDERR_LOG_NAME, stage_directory,
};
pub(crate) use images::{build_dump_replay, workspace_root};
pub(crate) use launch_evidence::{
    LaunchEvidence, launch_evidence_of, launched_verbatim, write_launch_evidence,
    write_start_failure,
};
pub use names::{DOCUMENT_MARKER, harness_marker, run_token};
use starting::no_verbatim;
pub use starting::{Keeping, Launch, Start};

/// File names the artifact collectors write under, inside the directory
/// [`crate::artifacts::scenario_dir`] names.
const TIMELINE_FILE_NAME: &str = "timeline.txt";
/// What the guardian wrote to the standard error it was launched with, before
/// its launch's log was made.
const STDERR_FILE_NAME: &str = "stderr.log";
const LATENCY_FILE_NAME: &str = "latency.csv";
/// The wait chains recorded when a window did not open or take the
/// foreground in time
/// ([`window_wait_chains`](wait_chains::window_wait_chains)), one chain a line.
const WAIT_CHAINS_FILE_NAME: &str = "wait-chains.txt";
/// The wait chains recorded when a failed body had heard the
/// application-not-responding sound
/// ([`ScenarioRun::record_not_responding_wait_chains`]), one chain a line.
const NOT_RESPONDING_WAIT_CHAINS_FILE_NAME: &str = "not-responding-wait-chains.txt";

/// The start of the names of the files recording the launched process
/// when its window did not open or take the foreground in time
/// ([`LaunchEvidence`]): `launched-process-<pid>.txt`, its processor time
/// and modules, and `launched-process-<pid>.dmp`, its minidump.
const LAUNCHED_PROCESS_FILE_STEM: &str = "launched-process";

/// The stem of the files Verbatim's dump is kept in when a wait for speech
/// ran out ([`ScenarioRun::record_dumps`]).
const VERBATIM_DUMP_FILE_STEM: &str = "verbatim";

/// The stem of the files another application's dump is kept in when a
/// window of its own was not responding after the
/// application-not-responding sound
/// ([`ScenarioRun::record_not_responding_wait_chains`]).
const NOT_RESPONDING_DUMP_FILE_STEM: &str = "not-responding-process";

/// The machine's load as a failed body ended
/// ([`ScenarioRun::record_runner_load`]); the load as a launch's window wait
/// ran out is `runner-load-launched-<pid>.txt` ([`LaunchEvidence`]).
const RUNNER_LOAD_FILE_STEM: &str = "runner-load";

/// How long the processor and disk figures of the machine's load are
/// sampled over ([`describe_runner_load`](runner_load::describe_runner_load)).
const RUNNER_LOAD_INTERVAL: Duration = Duration::from_secs(1);

/// How long the agent may take to read the machine's load; a part not
/// read by then says so.
const RUNNER_LOAD_TIMEOUT: Duration = Duration::from_secs(5);

/// How long the agent may take to read a process's facts and write its
/// minidump, and how long all of a failed body's dumps may take together
/// ([`ScenarioRun::record_dumps`]): longer than the runner's stalls, which
/// have lasted up to 55 seconds, since a dump
/// given up within 10 seconds once named nothing. Only a failure waits for
/// it, and the e2e job's step limit leaves one such minute for it.
const PROCESS_DUMP_TIMEOUT: Duration = Duration::from_secs(60);

/// The least time a dump is started with: one whose turn comes with less
/// of [`ScenarioRun::record_dumps`]' deadline left is not started, since the
/// agent could not finish it.
const MIN_DUMP_TIME: Duration = Duration::from_secs(1);

/// How long a window the harness waits for is given to appear and take the
/// foreground, or to go: a bound on a hang, far above the few seconds an
/// application takes.
pub const WINDOW_TIMEOUT: Duration = Duration::from_secs(20);

/// What a window with a UI Automation provider answers `WM_GETOBJECT` for
/// `UiaRootObjectId` with ([`Launch::answers_uia`]).
const UIA_PROVIDER_ANSWER: i64 = 0x1_0000;

/// How long a window the harness asks to close, or the process that owned
/// it, is given to go.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(15);

/// How long minimizing every window may take.
const MINIMIZE_TIMEOUT: Duration = Duration::from_secs(15);

/// How long [`ScenarioRun::launch`] waits for Verbatim to say it is ready: kept
/// above the other hang bounds, since the first start after a build runs
/// freshly written executables, which the system scans before they run.
const READY_TIMEOUT: Duration = Duration::from_secs(30);

/// How long it waits for a recorded run on the rewrite, whose guardian
/// waits up to 35 s for its recording process before it starts Core.
const RECORDED_READY_TIMEOUT: Duration = Duration::from_secs(65);

/// How long [`ScenarioRun::quit_verbatim`] waits for the process to exit: a
/// bound on a hang, longer than the 21 seconds Verbatim gives an outpost to
/// shut down before it kills it, which it waits for before it exits.
const QUIT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long, once Verbatim has exited, every process of its job has to
/// have exited too: Verbatim waits for its outposts and the focus listener
/// before it exits, and its synthesizer host ends with its job at once.
const JOB_EMPTY_TIMEOUT: Duration = Duration::from_secs(15);

/// The folder Windows Error Reporting writes crash dumps of Verbatim's
/// processes into, once `vm\scripts\Enable-VerbatimCrashDumps.ps1` has
/// configured it (an elevated, one-time change) and the settings turn
/// `windows_crash_dumps` on. Without both there are no
/// dumps to collect, and a crash still fails the scenario.
pub const CRASH_DUMP_FOLDER: &str = r"C:\ProgramData\Verbatim\CrashDumps";

/// The extensions of the harness files the pre-launch sweep deletes: the
/// fixtures written at [`ScenarioRun::harness_file`] paths, and dumps. Not
/// `txt`, the documents a [`Document`] names: a Notepad ended holding a
/// harness tab, as the agent's jobs end it when the agent exits, opens the
/// tab again next time, and a document deleted before then shows a "Cannot
/// find the file" dialog that blocks closing it. A
/// document is deleted only once its tab has closed ([`close_launch`](cleanup::close_launch)); one
/// whose Notepad was ended stays until the run folder is cleared by hand.
const HARNESS_FILE_EXTENSIONS: [&str; 2] = ["json", "dmp"];

/// Environment variable marking a *remote* run: the agent, Verbatim, and
/// its configuration live on another machine, so [`VERBATIM_EXE_ENV`] names
/// a path in that machine's filesystem, not this one's. `cargo xtask e2e
/// --endpoint` sets it.
pub const REMOTE_ENV: &str = "VERBATIM_E2E_REMOTE";

/// Whether this is a remote run; see [`REMOTE_ENV`].
pub(crate) fn is_remote() -> bool {
    std::env::var(REMOTE_ENV).is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

/// Environment variable requesting an *audible* run: [`ScenarioRun::launch`]
/// does not set `VERBATIM_TEST_AUDIO=null`, so Verbatim speaks through the
/// real audio device instead of the silent real-time device a default run
/// uses. Both speak through eSpeak NG and take the same time, so every
/// assertion is the same either way.
pub const AUDIBLE_ENV: &str = "VERBATIM_E2E_AUDIBLE";

/// Whether this is an audible run; see [`AUDIBLE_ENV`].
#[must_use]
pub fn is_audible() -> bool {
    std::env::var(AUDIBLE_ENV).is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

/// Environment variable naming the lines the Verbatim a scenario launches
/// logs, a [`verbatim_log::Selection`]: a level as `settings.toml` names it,
/// and after `debug` the categories whose routine detail is switched on, such
/// as `debug,uia,speech`. [`ScenarioRun::launch`] makes Verbatim's `RUST_LOG`
/// from it, whatever this process's own holds. Unset, Verbatim logs at its
/// reader's level ([`Images`]). Any other value fails the launch. The lines a
/// run is judged by, defects and UI Automation fallbacks, are always added.
pub const LOG_ENV: &str = "VERBATIM_E2E_LOG";

/// One application a scenario launched, for cleanup.
struct Launched {
    /// The process the agent launched, which must have exited once its
    /// windows have closed, and is ended through the agent's own handle
    /// when it has not ([`end_launch`](cleanup::end_launch)).
    pid: u32,
    /// The title of its window, which names it in reports and for
    /// [`ScenarioRun::expect_exit_at_cleanup`]. `None` for a program with no
    /// window of the scenario's own, which is ended by its process id.
    title: Option<String>,
    /// The window it opened, found by its title as it appeared.
    window: Option<WindowInfo>,
    /// The processes that owned its windows, recorded as each was waited
    /// for: they must exit once the windows close, when `closing` is
    /// [`Closing::ByOwner`] or [`Closing::NotepadTabs`].
    owners: Vec<u32>,
    /// How its windows are closed.
    closing: Closing,
    /// The harness document it opened, deleted once its window has gone.
    document: Option<String>,
    /// Other processes that must exit once its windows close, such as the
    /// shell a terminal ran ([`ScenarioRun::expect_exit_at_cleanup`]).
    also_exit: Vec<u32>,
}

/// Owns the lifecycle of one live Verbatim instance driven through the M2
/// agent.
pub struct ScenarioRun {
    agent: AgentClient,
    /// What the scenario runs against: the Verbatim it launched, or NVDA.
    reader: Reader,
    /// The executables of the reader the scenario launches, staged in
    /// NVDA's reference runs too.
    images: &'static Images,
    /// The processes Verbatim was told to ignore entirely: the owner's own
    /// Windows Terminal and its console hosts. No outpost may be started
    /// for one ([`ScenarioRun::collect_run_artifacts`]).
    ignored: Vec<u32>,
    speech: SpeechCollector,
    timeline: Timeline,
    launched: Vec<Launched>,
    /// The processes the scenario started or brought a window of forward,
    /// as its cleanup closed them: each launch and the owners of its
    /// windows ([`ScenarioRun::cleanup_report`]).
    started: Vec<u32>,
    folders: Vec<String>,
    files: Vec<String>,
    stderr_log_path: String,
    run_dir: String,
    /// Each recorded launch's folder, by the guardian's process id, in
    /// launch order.
    run_folders: Vec<(u32, RunFolder)>,
    /// The number of the last key or character the scenario injected.
    last_input: Option<u64>,
    /// Processes of Verbatim's own that the scenario expects to exit, such
    /// as a synthesizer host it ends on purpose.
    expected_exits: Vec<u32>,
    /// The crash dumps that were already there when the scenario started.
    dumps_before: Option<Vec<String>>,
    /// The crash dumps written during the run that were copied into its
    /// artifacts, by file name.
    dumps_collected: Vec<String>,
    /// The entries of Verbatim's dumps folder when the scenario started;
    /// none in NVDA's reference run ([`trace_dumps`]).
    trace_dumps_before: Option<trace_dumps::Entries>,
    /// The dumps `check dump` asked Verbatim for, by name
    /// ([`ScenarioRun::ask_dump`]).
    asked_dumps: Vec<String>,
    /// Whether [`ScenarioRun::clean_up`] has run.
    cleaned_up: bool,
    /// The keys the scenario holds down ([`ScenarioRun::hold_key`]), in the
    /// order it pressed them, released at the latest by
    /// [`ScenarioRun::release_held_keys`].
    held: Vec<String>,
    /// What was recorded when a window the scenario launched did not open
    /// or take the foreground in time ([`LaunchEvidence`]), for the
    /// scenario's artifacts.
    launch_evidence: Vec<LaunchEvidence>,
    /// The wait chains recorded when the body failed after Verbatim had
    /// played the application-not-responding sound, one a line, for the
    /// scenario's artifacts ([`ScenarioRun::record_not_responding_wait_chains`]).
    not_responding_chains: Option<Vec<String>>,
    /// The process id and dump of each of Verbatim's processes dumped,
    /// recorded when a wait for speech ran out ([`ScenarioRun::record_dumps`]),
    /// for the scenario's artifacts.
    verbatim_dumps: Vec<(u32, ProcessDump)>,
    /// The dump of each other application with a window not responding
    /// after the application-not-responding sound, by process id
    /// ([`ScenarioRun::record_not_responding_wait_chains`]), for the
    /// scenario's artifacts.
    not_responding_dumps: Vec<(u32, ProcessDump)>,
    /// The processes the application-not-responding sound calls to be
    /// dumped, noted with the wait chains and dumped once the machine's
    /// load is read ([`ScenarioRun::record_dumps`]).
    to_dump: ToDump,
    /// The machine's load, recorded when the body failed
    /// ([`ScenarioRun::record_runner_load`]), one fact a line, for the
    /// scenario's artifacts.
    runner_load: Option<Vec<String>>,
    /// Each Verbatim a second start replaced, by its process id, with the
    /// path of its stderr log, whose artifacts are collected with the
    /// run's.
    replaced: Vec<(u32, String)>,
    /// Each fault a `fault` step raised, with the restart that answered
    /// it, in order ([`ScenarioRun::inject_fault`]).
    restarts: Vec<restart::Restart>,
    /// Each crash a `fault` step raised in Verbatim's readers, in order
    /// ([`ScenarioRun::crash_readers`]).
    reader_crashes: Vec<reader_crash::ReaderCrashed>,
}

/// What a scenario runs against.
enum Reader {
    /// A Verbatim the harness launched.
    Verbatim(VerbatimRun),
    /// NVDA, in one of its reference runs, which launches no Verbatim.
    Nvda,
}

/// The Verbatim a scenario runs against.
struct VerbatimRun {
    /// Its process id: after a second start
    /// ([`ScenarioRun::replace_verbatim`]), the second's.
    pid: u32,
    /// Where it is in its life.
    state: VerbatimState,
    /// The executable it was launched from, for a second start.
    exe: String,
    /// The environment it was launched with, but for its readiness event,
    /// for a second start.
    env: Vec<(String, String)>,
    /// The name of the readiness event it was launched with, which each
    /// Core its guardian starts sets once it is ready: after a fault, the
    /// evidence that the Core started in the faulted one's place is ready
    /// ([`ScenarioRun::inject_fault`]).
    ready_event: String,
    /// The level its recording was asked at, for a second start's folder.
    level: crate::run_recording::Level,
}

/// Where the scenario's Verbatim is in its life.
enum VerbatimState {
    /// Running, with its command connection.
    Connected(ControlClient),
    /// A second start whose start has not finished, so with no command
    /// connection ([`ScenarioRun::replace_verbatim`]).
    Unconnected,
    /// Asked to quit, or ended by its process id: nothing more is asked of
    /// it.
    Quit,
    /// Exited at a step ([`ScenarioRun::send_keys_exiting`],
    /// [`ScenarioRun::reader_exit`]), with this exit code: nothing is left to
    /// ask it.
    Exited {
        /// Its exit code, which the agent reads from its process.
        exit_code: Option<i32>,
    },
}

impl ScenarioRun {
    /// Whether the scenario is one of NVDA's reference runs
    /// ([`crate::nvda_run`]), which launches no Verbatim.
    #[must_use]
    pub fn is_nvda_run(&self) -> bool {
        matches!(self.reader, Reader::Nvda)
    }

    /// Verbatim's process id, or, in NVDA's reference run, an error saying
    /// there is no Verbatim to `what`.
    fn pid(&self, what: &str) -> io::Result<u32> {
        self.verbatim_pid().ok_or_else(|| no_verbatim(what))
    }

    fn verbatim_pid(&self) -> Option<u32> {
        match &self.reader {
            Reader::Verbatim(run) => Some(run.pid),
            Reader::Nvda => None,
        }
    }

    /// The command connection to Verbatim, or, in NVDA's reference run, an
    /// error saying there is no Verbatim to `what`.
    fn control_client(&mut self, what: &str) -> io::Result<&mut ControlClient> {
        match &mut self.reader {
            Reader::Verbatim(VerbatimRun {
                state: VerbatimState::Connected(control),
                ..
            }) => Ok(control),
            Reader::Verbatim(_) => Err(io::Error::other(format!(
                "Verbatim has no command connection, as it quit, exited or did not finish its start, to {what}"
            ))),
            Reader::Nvda => Err(no_verbatim(what)),
        }
    }

    /// Marks `step`, about to be done, in the current launch's recording. A
    /// run that records nothing, as NVDA's are, has no folder, and nothing
    /// is done.
    pub(crate) fn mark_step(&mut self, step: &Step) -> io::Result<()> {
        match self.run_folders.last() {
            Some((_, folder)) => folder.mark(&mut self.agent, Mark::Step(step)),
            None => Ok(()),
        }
    }

    /// Marks the end of the last step in the current launch's recording, as
    /// [`Self::mark_step`] marks a step.
    pub(crate) fn mark_end(&mut self) -> io::Result<()> {
        match self.run_folders.last() {
            Some((_, folder)) => folder.mark(&mut self.agent, Mark::End),
            None => Ok(()),
        }
    }

    /// Opens one more connection to Verbatim's control plane, subscribed to
    /// each entry of Core's queue as its job starts, and to the ends of
    /// outposts: for a scenario that waits for something no speech shows. Events from before the call are not on it. It reads
    /// with the poll interval
    /// ([`crate::agent_client::CONTROL_POLL_INTERVAL`]), so its reader can
    /// check its own deadline.
    ///
    /// # Errors
    ///
    /// Returns an error if the agent cannot be reached, the tunnel cannot
    /// be opened, the subscription is refused, or the read timeout cannot
    /// be set.
    pub fn subscribe_events(&mut self) -> io::Result<ControlClient> {
        if self.is_nvda_run() {
            return Err(no_verbatim("subscribe to the events of (subscribe_events)"));
        }
        let agent_addr =
            endpoint().ok_or_else(|| io::Error::other(format!("{ENDPOINT_ENV} is not set")))?;
        let mut events =
            AgentClient::connect(&agent_addr).and_then(AgentClient::open_control_tunnel)?;
        ok_or_error(events.request(Request::SubscribeEvents)?)?;
        events.set_read_timeout(Some(crate::agent_client::CONTROL_POLL_INTERVAL))?;
        Ok(events)
    }

    /// Verbatim's status: its synthesizer, its outposts, and whether it is
    /// ready.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or is answered otherwise.
    pub fn status(&mut self) -> io::Result<StatusInfo> {
        let control = self.control_client("ask for its status (status)")?;
        match ok_or_error(control.request(Request::Status)?)? {
            Frame::Reply {
                payload: ReplyPayload::Status(status),
                ..
            } => Ok(status),
            other @ (Frame::Reply { .. }
            | Frame::Error { .. }
            | Frame::JobStarted { .. }
            | Frame::SpeechQueued { .. }
            | Frame::SpeechStarted { .. }
            | Frame::SpeechEnded { .. }
            | Frame::OutpostEnded { .. }
            | Frame::Sound { .. }
            | Frame::SpeechPaused { .. }) => Err(io::Error::other(format!(
                "unexpected reply to Status: {other:?}"
            ))),
        }
    }

    /// The dedicated speech-collector connection.
    pub fn speech(&mut self) -> &mut SpeechCollector {
        &mut self.speech
    }

    /// The scenario's timeline of injected input and speech.
    #[must_use]
    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Has cleanup wait, once the window titled `title` that the scenario
    /// opened has closed, for process `pid` to exit too, failing the
    /// scenario if it does not: for a process the window ran, such as a
    /// terminal's shell, which holds the harness folder open until it exits.
    /// The window is the one whose title `title` contains, so a Windows
    /// Terminal tab titled with its window's first tab's title and more
    /// names that window.
    ///
    /// # Panics
    ///
    /// Panics if the scenario opened no window so titled.
    pub fn expect_exit_at_cleanup(&mut self, title: &str, pid: u32) {
        let launched = self
            .launched
            .iter_mut()
            .find(|launched| {
                launched
                    .title
                    .as_deref()
                    .is_some_and(|launched| title.contains(launched))
            })
            .unwrap_or_else(|| panic!("the scenario opened no window titled {title:?}"));
        launched.also_exit.push(pid);
    }

    /// Fails unless no visible window, cloaked ones aside, is titled with
    /// `title`: for a scenario that launches a program whose window has a
    /// title not of this run's own, so the window is the scenario's.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or such a window is open.
    pub fn require_absent(&mut self, title: &str) -> io::Result<()> {
        let info = self.agent.foreground_info()?;
        // A cloaked window is not shown: a suspended app keeps its window
        // so, as the Settings app does once its window is closed.
        if info
            .windows
            .iter()
            .any(|window| !window.cloaked && window.title.contains(title))
        {
            return Err(io::Error::other(format!(
                "a window titled {title:?} is already open, so the scenario's would not be its own: {}",
                describe_foreground(&info)
            )));
        }
        Ok(())
    }

    /// What Verbatim says as the desktop takes the focus, the state every
    /// scenario starts from: the desktop's list of icons, then the icon that
    /// has the focus, whose name, position, and selection the agent reads
    /// through MSAA, independently of Verbatim, since they belong
    /// to the machine. The desktop's window, Program Manager, is not spoken:
    /// NVDA's captures of 2026-10-11 (NVDA alpha-57645, on this project's
    /// development machine), starting with the desktop focused and after
    /// Escape from Verbatim's settings dialog, both said "Desktop list" and
    /// the item alone, as every capture of 2026-10-12 with alpha-58022 did, and Dickson confirms NVDA never says "Program
    /// Manager". The window must be the desktop's, which its title tells.
    ///
    /// # Errors
    ///
    /// Returns an error if the foreground is not the desktop, or the agent
    /// cannot read the focus or the focused item's position.
    pub fn desktop_speech(&mut self) -> io::Result<Vec<String>> {
        let info = self.agent.foreground_info()?;
        if info
            .foreground
            .as_ref()
            .is_none_or(|window| window.title != DESKTOP_TITLE)
        {
            return Err(io::Error::other(format!(
                "the desktop is not in the foreground: {}",
                describe_foreground(&info)
            )));
        }
        let focus = self.agent.focused_element()?;
        let ListPosition::At {
            position,
            count: size,
        } = focus.position
        else {
            return Err(io::Error::other(format!(
                "the desktop item's position could not be read: {}; the focused object is named {:?}",
                focus.position.describe(),
                focus.name
            )));
        };
        let state = match focus.selected {
            Some(false) => " not selected",
            _ => "",
        };
        Ok(vec![
            "Desktop list".to_owned(),
            format!("{}{state} {position} of {size}", focus.name),
        ])
    }

    /// What a recorded run says of its recording at each start, after the
    /// start sound; nothing for
    /// an unrecorded one.
    #[must_use]
    pub fn recording_announcement(&self) -> Option<&'static str> {
        self.recorded().map(Recorded::announcement)
    }

    /// The level the run's Verbatim records at; none for a traced one, and
    /// in NVDA's reference run the level asked ([`crate::run_recording::level`]).
    pub(crate) fn recorded(&self) -> Option<Recorded> {
        match &self.reader {
            Reader::Verbatim(run) => run.level.recorded(),
            Reader::Nvda => crate::run_recording::level().recorded(),
        }
    }

    /// The Windows Terminal windows shown during the run by a process the
    /// agent did not launch, which must be none: the terminal scenarios use
    /// the harness's portable copy, which the agent launches, and every
    /// other program the harness starts has no console window, so nothing
    /// the run does may reach the user's own Windows Terminal.
    ///
    /// # Errors
    ///
    /// Returns an error if the agent cannot be asked.
    pub fn foreign_terminal_windows(&mut self) -> io::Result<Vec<WindowInfo>> {
        self.agent.take_foreign_terminal_windows()
    }
}

/// The class of Windows 11 Notepad's top-level window.
const NOTEPAD_CLASS: &str = "Notepad";

/// The desktop window's title.
pub(crate) const DESKTOP_TITLE: &str = "Program Manager";

/// The class of the desktop's window, Program Manager: the one window a
/// scenario starts with shown and not minimized.
const DESKTOP_CLASS: &str = "Progman";

#[cfg(test)]
mod tests {
    use verbatim_test_temp::TempFolder;

    use super::*;

    pub(super) fn temp_dir(name: &str) -> TempFolder {
        TempFolder::new(&format!("e2e-scenario-{name}"))
    }

    pub(super) fn window(title: &str, image: &str, pid: u32) -> WindowInfo {
        WindowInfo {
            window: 1,
            pid,
            title: title.to_owned(),
            class: "Class".to_owned(),
            image: image.to_owned(),
            cloaked: false,
            minimized: true,
            hung: false,
            no_activate: false,
            hidden: false,
            root_owner: 1,
        }
    }
}
