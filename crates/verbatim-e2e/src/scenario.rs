//! [`Scenario`]: the lifecycle owner for one live, agent-driven Verbatim run.
//!
//! A scenario launches Verbatim (and, on request, target applications)
//! through the M2 agent, drives it, and cleans up what it opened. Every
//! scenario starts from the same desktop: every window minimized, as the
//! taskbar's Show Desktop leaves it, whether or not the run is recorded.
//! Cleanup ([`Scenario::clean_up`]) closes the windows the scenario opened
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
//! [`Scenario::launch`] copies Verbatim's executables into
//! `target/e2e-stage` under the workspace root and writes
//! [`verbatim_config::Settings::for_e2e`]'s fixed settings there, then
//! launches that staged copy. In remote mode the same settings are written
//! through the agent beside the `verbatim.exe` [`VERBATIM_EXE_ENV`] names
//! on the agent's machine, where the developer copied the stage
//! (`books/dev/src/how-to/e2e.md`, "Running against another machine").
//!
//! The harness waits for evidence, never for time: Verbatim sets an event
//! the agent created when it is ready for input, windows are waited for on
//! window events, processes on their handles, files on folder changes, and
//! speech on the speech connection, each with a timeout that bounds only a
//! hang.
//!
//! In compare mode ([`crate::compare`]) a scenario runs against NVDA
//! instead: no Verbatim is launched, its speech is NVDA's, read from the
//! transcript add-on ([`crate::nvda`]), and what needs Verbatim itself, such
//! as its status or its processes, is an error. A keyboard gesture is
//! pressed as keys, the Verbatim modifier as Insert, and whatever NVDA does
//! with them is what the step records.

mod cleanup;
mod collected;
mod controls;
mod documents;
mod dumps;
mod foreground;
mod images;
mod keys;
mod launch_evidence;
mod programs;
mod runner_load;
mod settings;
mod starting;
mod verbatim_run;
mod wait_chains;

use std::io;
use std::sync::OnceLock;
use std::time::Duration;

use verbatim_agent::protocol::{ListPosition, WindowInfo};
use verbatim_control::client::{Client as ControlClient, ok_or_error};
use verbatim_control::protocol::{Frame, ReplyPayload, Request, StatusInfo};

use crate::agent_client::AgentClient;
use crate::run_recording::RunFolder;
use crate::speech::SpeechCollector;
use crate::timeline::Timeline;
use crate::{ENDPOINT_ENV, endpoint};
use cleanup::Closing;
pub use documents::{Document, Opened, TextBox};
pub(crate) use dumps::ProcessDump;
use dumps::ToDump;
use foreground::describe_foreground;
pub(crate) use images::workspace_root;
pub use images::{
    Images, REWRITE, SHARED_PACKAGES, VERBATIM_EXE_ENV, VERBATIM_STDERR_LOG_NAME, stage_directory,
};
pub(crate) use launch_evidence::{
    LaunchEvidence, launch_evidence_of, write_launch_evidence, write_start_failure,
};
pub use starting::{Launch, Start};
use starting::{NvdaRun, no_verbatim};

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
/// ([`Scenario::record_not_responding_wait_chains`]), one chain a line.
const NOT_RESPONDING_WAIT_CHAINS_FILE_NAME: &str = "not-responding-wait-chains.txt";

/// The start of the names of the files recording the launched process
/// when its window did not open or take the foreground in time
/// ([`LaunchEvidence`]): `launched-process-<pid>.txt`, its processor time
/// and modules, and `launched-process-<pid>.dmp`, its minidump.
const LAUNCHED_PROCESS_FILE_STEM: &str = "launched-process";

/// The stem of the files Verbatim's dump is kept in when a wait for speech
/// ran out ([`Scenario::record_dumps`]).
const VERBATIM_DUMP_FILE_STEM: &str = "verbatim";

/// The stem of the files another application's dump is kept in when a
/// window of its own was not responding after the
/// application-not-responding sound
/// ([`Scenario::record_not_responding_wait_chains`]).
const NOT_RESPONDING_DUMP_FILE_STEM: &str = "not-responding-process";

/// The machine's load as a failed body ended
/// ([`Scenario::record_runner_load`]); the load as a launch's window wait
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
/// ([`Scenario::record_dumps`]): longer than the runner's stalls, which
/// have lasted up to 55 seconds (`docs/flaky-tests.md`), since a dump
/// given up within 10 seconds once named nothing. Only a failure waits for
/// it, and the e2e job's step limit leaves one such minute for it.
const PROCESS_DUMP_TIMEOUT: Duration = Duration::from_secs(60);

/// The least time a dump is started with: one whose turn comes with less
/// of [`Scenario::record_dumps`]' deadline left is not started, since the
/// agent could not finish it.
const MIN_DUMP_TIME: Duration = Duration::from_secs(1);

/// Text in the title of every window the harness opens on purpose: the
/// document a [`Document`] names is named with it, so
/// its window can be told from the user's own windows of the same
/// application and found by title (a Notepad harness tab closed as a tab),
/// as NVDA's system tests name their Notepad documents.
pub const DOCUMENT_MARKER: &str = "verbatim-e2e-";

/// How long a window the harness waits for is given to appear and take the
/// foreground, or to go: a bound on a hang.
pub const WINDOW_TIMEOUT: Duration = Duration::from_secs(30);

/// What a window with a UI Automation provider answers `WM_GETOBJECT` for
/// `UiaRootObjectId` with ([`Launch::answers_uia`]).
const UIA_PROVIDER_ANSWER: i64 = 0x1_0000;

/// How long a window the harness asks to close, or the process that owned
/// it, is given to go.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(15);

/// How long minimizing every window may take.
const MINIMIZE_TIMEOUT: Duration = Duration::from_secs(15);

/// How long [`Scenario::launch`] waits for Verbatim to say it is ready.
const READY_TIMEOUT: Duration = Duration::from_secs(30);

/// How long it waits for a recorded run on the rewrite, whose guardian
/// waits up to 35 s for its recording process before it starts Core
/// (`docs/design/recording.md`, section 7.3).
const RECORDED_READY_TIMEOUT: Duration = Duration::from_secs(65);

/// How long [`Scenario::quit_verbatim`] waits for the process to exit: a
/// bound on a hang, longer than the 21 seconds Verbatim gives an outpost to
/// shut down before it kills it, which it waits for before it exits.
const QUIT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long, once Verbatim has exited, every process of its job has to
/// have exited too: Verbatim waits for its outposts and the focus listener
/// before it exits, and its synthesizer host ends with its job at once.
const JOB_EMPTY_TIMEOUT: Duration = Duration::from_secs(15);

/// The folder Windows Error Reporting writes crash dumps of Verbatim's
/// processes into, once `vm\scripts\Enable-VerbatimCrashDumps.ps1` has
/// configured it (an elevated, one-time change). Without it there are no
/// dumps to collect, and a crash still fails the scenario.
pub const CRASH_DUMP_FOLDER: &str = r"C:\ProgramData\Verbatim\CrashDumps";

/// The extensions of the harness files the pre-launch sweep deletes: the
/// fixtures written at [`Scenario::harness_file`] paths, and dumps. Not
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
fn is_remote() -> bool {
    std::env::var(REMOTE_ENV).is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

/// Environment variable requesting an *audible* run: [`Scenario::launch`]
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
/// as `debug,uia,speech`. [`Scenario::launch`] makes Verbatim's `RUST_LOG`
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
    /// [`Scenario::expect_exit_at_cleanup`]. `None` for a program with no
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
    /// shell a terminal ran ([`Scenario::expect_exit_at_cleanup`]).
    also_exit: Vec<u32>,
}

/// Owns the lifecycle of one live Verbatim instance driven through the M2
/// agent.
pub struct Scenario {
    agent: AgentClient,
    /// What the scenario runs against: the Verbatim it launched, or NVDA.
    reader: Reader,
    /// The executables of the reader the scenario launches, staged in
    /// compare mode too.
    images: &'static Images,
    /// The processes Verbatim was told to ignore entirely: the owner's own
    /// Windows Terminal and its console hosts. No outpost may be started
    /// for one ([`Scenario::collect_run_artifacts`]).
    ignored: Vec<u32>,
    speech: SpeechCollector,
    timeline: Timeline,
    launched: Vec<Launched>,
    /// The processes the scenario started or brought a window of forward,
    /// as its cleanup closed them: each launch and the owners of its
    /// windows ([`Scenario::cleanup_report`]).
    started: Vec<u32>,
    folders: Vec<String>,
    files: Vec<String>,
    stderr_log_path: String,
    run_dir: String,
    /// Each recorded launch's folder, by the guardian's process id, in
    /// launch order (`docs/design/recording.md`, section 7.5).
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
    /// Whether [`Scenario::clean_up`] has run.
    cleaned_up: bool,
    /// The keys the scenario holds down ([`Scenario::hold_key`]), in the
    /// order it pressed them, released at the latest by
    /// [`Scenario::release_held_keys`].
    held: Vec<String>,
    /// What was recorded when a window the scenario launched did not open
    /// or take the foreground in time ([`LaunchEvidence`]), for the
    /// scenario's artifacts.
    launch_evidence: Vec<LaunchEvidence>,
    /// The wait chains recorded when the body failed after Verbatim had
    /// played the application-not-responding sound, one a line, for the
    /// scenario's artifacts ([`Scenario::record_not_responding_wait_chains`]).
    not_responding_chains: Option<Vec<String>>,
    /// The process id and dump of each of Verbatim's processes dumped,
    /// recorded when a wait for speech ran out ([`Scenario::record_dumps`]),
    /// for the scenario's artifacts.
    verbatim_dumps: Vec<(u32, ProcessDump)>,
    /// The dump of each other application with a window not responding
    /// after the application-not-responding sound, by process id
    /// ([`Scenario::record_not_responding_wait_chains`]), for the
    /// scenario's artifacts.
    not_responding_dumps: Vec<(u32, ProcessDump)>,
    /// The processes the application-not-responding sound calls to be
    /// dumped, noted with the wait chains and dumped once the machine's
    /// load is read ([`Scenario::record_dumps`]).
    to_dump: ToDump,
    /// The machine's load, recorded when the body failed
    /// ([`Scenario::record_runner_load`]), one fact a line, for the
    /// scenario's artifacts.
    runner_load: Option<Vec<String>>,
    /// Each Verbatim a second start replaced, by its process id, with the
    /// path of its stderr log, whose artifacts are collected with the
    /// run's.
    replaced: Vec<(u32, String)>,
}

/// What a scenario runs against.
enum Reader {
    /// A Verbatim the harness launched.
    Verbatim(VerbatimRun),
    /// NVDA, in compare mode, which launches no Verbatim.
    Nvda(NvdaRun),
}

/// The Verbatim a scenario runs against.
struct VerbatimRun {
    /// Its process id: after a second start
    /// ([`Scenario::replace_verbatim`]), the second's.
    pid: u32,
    /// Where it is in its life.
    state: VerbatimState,
    /// The executable it was launched from, for a second start.
    exe: String,
    /// The environment it was launched with, but for its readiness event,
    /// for a second start.
    env: Vec<(String, String)>,
    /// The level its recording was asked at, for a second start's folder.
    level: crate::run_recording::Level,
}

/// Where the scenario's Verbatim is in its life.
enum VerbatimState {
    /// Running, with its command connection.
    Connected(ControlClient),
    /// A second start whose start has not finished, so with no command
    /// connection ([`Scenario::replace_verbatim`]).
    Unconnected,
    /// Asked to quit, or ended by its process id: nothing more is asked of
    /// it.
    Quit,
    /// Exited at a step ([`Scenario::send_keys_exiting`],
    /// [`Scenario::reader_exit`]), with this exit code: nothing is left to
    /// ask it.
    Exited {
        /// Its exit code, which the agent reads from its process.
        exit_code: Option<i32>,
    },
}

impl Scenario {
    /// Whether the scenario runs against NVDA, in compare mode
    /// ([`crate::compare`]).
    #[must_use]
    pub fn is_comparing(&self) -> bool {
        matches!(self.reader, Reader::Nvda(_))
    }

    /// In compare mode, NVDA's version, as the transcript add-on's `Hello`
    /// gives it, and the quiet period each step waits for.
    #[must_use]
    pub fn nvda_run(&self) -> Option<(&str, crate::compare::QuietPeriod)> {
        match &self.reader {
            Reader::Nvda(run) => Some((run.version.as_str(), run.quiet)),
            Reader::Verbatim(_) => None,
        }
    }

    /// Declares that the step under way, begun by the last input,
    /// deliberately differs from NVDA, as the parity ledger's entry headed
    /// `entry` in `file` (such as `docs/parity/review.md`) records: a note
    /// on the timeline, which compare mode judges the step against
    /// ([`crate::compare::Verdict`]). A unit test checks that every entry
    /// a scenario names is a heading in its file.
    pub fn deviates_from_nvda(&self, file: &str, entry: &str) {
        self.timeline.push_deviation(file, entry);
    }

    /// In compare mode, closes the step under way, as an input does, and
    /// starts one whose input is an action of the harness's that changes
    /// what is in front, such as launching a window or bringing one
    /// forward, of `kind`, acting on `detail`, recorded on the timeline: so
    /// what NVDA says about the window is not counted with the step
    /// before. The report names the step by the action's kind, which is the
    /// same in every run, and gives its detail, such as a title or a
    /// process id, on a line of its own. A normal run is unchanged by it.
    ///
    /// # Panics
    ///
    /// Panics, in compare mode, as
    /// [`SpeechCollector::require_all_asserted`] does.
    pub(crate) fn begin_action(&mut self, kind: &str, detail: &str) {
        if self.is_comparing() {
            self.speech.require_all_asserted(&format!("before {kind}"));
            self.timeline.push_action(kind, detail);
        }
    }

    /// [`Scenario::begin_action`] for an action that opens a window or
    /// page, such as a launch: in compare mode, the first wait for NVDA's
    /// speech after it starts its quiet period at NVDA's first entry, as
    /// NVDA can take longer than the quiet period to speak what opened.
    pub(crate) fn begin_opening_action(&mut self, kind: &str, detail: &str) {
        self.begin_action(kind, detail);
        if self.is_comparing() {
            self.speech.await_first_entry();
        }
    }

    /// Verbatim's process id, or, in compare mode, an error saying there is
    /// no Verbatim to `what`.
    fn pid(&self, what: &str) -> io::Result<u32> {
        self.verbatim_pid().ok_or_else(|| no_verbatim(what))
    }

    fn verbatim_pid(&self) -> Option<u32> {
        match &self.reader {
            Reader::Verbatim(run) => Some(run.pid),
            Reader::Nvda(_) => None,
        }
    }

    /// The command connection to Verbatim, or, in compare mode, an error
    /// saying there is no Verbatim to `what`.
    fn control_client(&mut self, what: &str) -> io::Result<&mut ControlClient> {
        match &mut self.reader {
            Reader::Verbatim(VerbatimRun {
                state: VerbatimState::Connected(control),
                ..
            }) => Ok(control),
            Reader::Verbatim(_) => Err(io::Error::other(format!(
                "Verbatim has no command connection, as it quit, exited or did not finish its start, to {what}"
            ))),
            Reader::Nvda(_) => Err(no_verbatim(what)),
        }
    }

    /// Opens one more connection to Verbatim's control plane, subscribed to
    /// the normalized events Core receives and to the inputs it has
    /// handled: for a scenario that waits for an application event no
    /// speech shows. Events from before the call are not on it. It reads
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
        if self.is_comparing() {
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
            | Frame::Event { .. }
            | Frame::Speech { .. }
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
    /// start sound (`docs/design/recording.md`, section 7.6); nothing for
    /// an unrecorded one.
    #[must_use]
    pub fn recording_announcement(&self) -> Option<&'static str> {
        match crate::run_recording::level() {
            crate::run_recording::Level::Off => None,
            crate::run_recording::Level::Detailed => Some("Recording enabled"),
            crate::run_recording::Level::Video => {
                Some("Recording with screen and audio capture enabled")
            }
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

/// The text naming a harness document, folder, or window `name` in this
/// run: the shared [`DOCUMENT_MARKER`], `name`, and a token unique to this
/// run of the test binary. A document of a fixed name would let an
/// application restore state saved by an earlier run, as Windows 11 Notepad
/// restores a file's last selection, which a failed run can leave anywhere;
/// a new name has none. A window titled with it is found by that title,
/// and closed by that title by the next launch's sweep when nothing else
/// identifies it ([`sweep_leftovers`](starting::sweep_leftovers)).
#[must_use]
pub fn harness_marker(name: &str) -> String {
    format!("{DOCUMENT_MARKER}{name}-{}", run_token())
}

/// The token unique to this run of the test binary that every
/// [`harness_marker`] ends with.
#[must_use]
pub fn run_token() -> &'static str {
    static TOKEN: OnceLock<String> = OnceLock::new();
    TOKEN.get_or_init(document_token)
}

/// A token unique to this run of the test binary: the milliseconds since the Unix epoch, in
/// base 36, so a harness document's name stays short.
fn document_token() -> String {
    let mut value = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let mut digits = Vec::new();
    loop {
        let digit = u8::try_from(value % 36).unwrap_or(0);
        digits.push(char::from_digit(u32::from(digit), 36).unwrap_or('0'));
        value /= 36;
        if value == 0 {
            break;
        }
    }
    digits.iter().rev().collect()
}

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
