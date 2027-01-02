//! A run's start: its desktop cleared, its reader launched and connected, its
//! document opened, and what a start that fails says.

mod desktop;
mod failure;

use std::env::VarError;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use verbatim_agent::protocol::{AbandonedWindows, EventOutcome};
use verbatim_control::client::{Client as ControlClient, ok_or_error};
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_log::{NoSelection, Selection, VERBATIM_LOG};
use verbatim_process_record::recording::trace::TEST_RING_BYTES;
use verbatim_scenario::scenario::SettingsFile;

use super::collected::crash_dumps;
use super::documents::{
    Opened, close_notepad_tabs, close_opened, is_notepad, open_document, open_in_front,
};
use super::dumps::ToDump;
use super::foreground::{describe_window, describe_windows};
use super::images::{
    Images, REWRITE, VERBATIM_EXE_ENV, build_default_source_binaries, launch_logs_dir,
    stage_binaries, stage_directory, verbatim_exe_path, verbatim_stderr_log_path,
};
use super::names::is_harness_window;
use super::reload::remove_modules;
use super::settings::{
    Given, hold, run_settings, stage_theme, write_remote_settings, write_settings,
};
use super::trace_dumps::{DUMPED_RING_BYTES, dumps_folder_entries};
use super::verbatim_run::end_with_its_recording;
use super::{
    CLOSE_TIMEOUT, DOCUMENT_MARKER, HARNESS_FILE_EXTENSION, LOG_ENV, MINIMIZE_TIMEOUT,
    READY_TIMEOUT, RECORDED_READY_TIMEOUT, REMOTE_ENV, Reader, STDERR_FILE_NAME, ScenarioRun,
    VerbatimRun, VerbatimState, harness_marker, is_audible, is_remote,
};
use crate::agent_client::AgentClient;
use crate::cut_short::RunLock;
use crate::run_recording::{Level, RunFolder};
use crate::speech::SpeechCollector;
use crate::timeline::Timeline;
use crate::{ENDPOINT_ENV, endpoint};
pub(super) use desktop::{minimize_failure, settings_prelaunch};
pub(super) use failure::{StartFailure, with_cleanup};

/// The wait for Verbatim's readiness, with `folder` recorded or not.
pub(super) fn ready_timeout(folder: Option<&RunFolder>) -> Duration {
    match folder {
        Some(_) => RECORDED_READY_TIMEOUT,
        None => READY_TIMEOUT,
    }
}

/// The `RUST_LOG` Verbatim is launched with: the lines `given`, [`LOG_ENV`]'s
/// value, asks for, or `unset` when there is none, with every line the run
/// is judged by.
///
/// # Errors
///
/// `given` is no [`Selection`].
fn launch_filter(given: Result<String, VarError>, unset: Selection) -> io::Result<String> {
    let selection = match given {
        Ok(given) => given
            .parse()
            .map_err(|why: NoSelection| io::Error::other(format!("{LOG_ENV}: {why}")))?,
        Err(VarError::NotPresent) => unset,
        Err(VarError::NotUnicode(given)) => {
            let why = NoSelection::Level(given.to_string_lossy().into_owned());
            return Err(io::Error::other(format!("{LOG_ENV} is not Unicode: {why}")));
        }
    };
    Ok(selection.filter_with_judged())
}

/// How [`ScenarioRun::launch`] launches a program, which had no window open
/// before, and brings its window forward: at cleanup every window of the
/// process that owned it is closed, and that process must exit.
/// [`Launch::titled`] gives the defaults; a caller changes a field
/// with struct update syntax.
#[derive(Clone, Copy, Debug)]
pub struct Launch<'a> {
    /// The text the window's title holds.
    pub title: &'a str,
    /// How the program is started.
    pub start: Start,
    /// A file the program writes once it has written what it writes as it
    /// starts: the window is brought forward only once it exists, so that
    /// is on screen before the window is announced.
    pub ready: Option<&'a str>,
    /// For a shell that titles its tab: the file that lets it, written once
    /// the window is titled "<title> settling", after which the window
    /// comes forward titled exactly `title`.
    pub settled: Option<&'a str>,
    /// Whether the window must be the launched process's own: for a
    /// program that could hand its command line to an instance already
    /// running, such as Windows Terminal.
    pub owns_window: bool,
}

impl<'a> Launch<'a> {
    /// A program the scenario starts, minimized and inactive, whose window
    /// is titled with `title` and whose process must exit at cleanup.
    #[must_use]
    pub fn titled(title: &'a str) -> Self {
        Self {
            title,
            start: Start::Minimized,
            ready: None,
            settled: None,
            owns_window: false,
        }
    }
}

/// How [`ScenarioRun::launch`] starts a program.
#[derive(Clone, Copy, Debug)]
pub enum Start {
    /// Its first window minimized and inactive.
    Minimized,
    /// Its first window as the program opens it, allowed the foreground, for
    /// a program that gives its content the focus only as its window opens
    /// active, as Edge does. It is brought forward all the same.
    AsItOpens,
    /// A console program, its console window titled with the title from its
    /// first frame.
    Console,
}

/// What a run's Verbatim keeps of what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeping {
    /// What [`crate::run_recording::RECORD_ENV`] asks: a recording at its
    /// level, or at `off` a trace on rings of normal use's size.
    AsAsked,
    /// A trace on small rings
    /// ([`DUMPED_RING_BYTES`](super::trace_dumps::DUMPED_RING_BYTES)),
    /// whatever level is asked, since a recorded run writes no dump: for a
    /// scenario's `check dump`, whose dump wraps Core's ring.
    SmallTrace,
}

/// The speech of a reader other than Verbatim, and the run's timeline.
type OtherReader = (SpeechCollector, Timeline);

/// What a start made once the windows it starts with were recorded, for
/// [`ScenarioRun::start`] to make the scenario of.
struct Started {
    reader: Reader,
    ignored: Vec<u32>,
    speech: SpeechCollector,
    timeline: Timeline,
    stderr_log_path: String,
    run_folder: Option<RunFolder>,
    dumps_before: Option<Vec<String>>,
    trace_dumps_before: Option<super::trace_dumps::Entries>,
}

impl ScenarioRun {
    /// Launches a fresh Verbatim with the fixed settings and the theme in the
    /// folder `theme`, or the default one, from the desktop every scenario starts from, with what
    /// `before` opens ([`Opened`]) when there is one, logging `lines`, or
    /// its reader's level's when there are none, unless [`LOG_ENV`] says
    /// otherwise, and keeping what `keeping` says.
    ///
    /// In order: closes the Notepad harness tabs an earlier run left, as
    /// tabs, and ends every process the agent launched for an earlier run
    /// that is still running, by its own handle; deletes the recording
    /// an earlier run left on the stage, and names the run in `run_lock`
    /// ([`RunLock::clear_stage`]; both runner-direct mode); stages the binaries and
    /// writes the settings (runner-direct mode); closes any window an
    /// earlier run left open: those of a scenario abandoned before its
    /// cleanup by handle, the rest by their harness title (a Notepad harness
    /// tab as a tab), and deletes the harness files it left; records the
    /// windows the scenario starts with, for its cleanup; opens a document
    /// ([`Opened::Document`]), and closes it again if the launch fails after; minimizes every
    /// window, as Show Desktop does, and waits until they are and the
    /// desktop is in front; brings a text box to the front, its box focused
    /// ([`Opened::InFront`]), closed again if the launch fails after; starts
    /// the recording, when recording; creates the
    /// event Verbatim sets when it is ready, launches it, and waits for the
    /// event; then opens the command connection and the speech connection.
    /// The first speech subscription receives the speech Verbatim queued
    /// before it, so its startup speech is asserted like any other.
    ///
    /// # Errors
    ///
    /// Returns an error if the endpoint is unset, building or staging
    /// fails, the agent cannot be reached, the desktop cannot be brought to
    /// its starting state, an earlier run's leftovers cannot be cleaned up,
    /// the recording cannot start, or Verbatim does not become ready.
    pub fn launch_with(
        given: Given<'_>,
        before: Option<Opened>,
        lines: Option<Selection>,
        keeping: Keeping,
        run_lock: &mut RunLock,
    ) -> io::Result<Self> {
        Self::start(given, before, &REWRITE, (lines, keeping), None, run_lock)
    }

    /// [`ScenarioRun::launch_with`] for NVDA's reference run ([`crate::nvda_run`]),
    /// which starts its NVDA once the desktop is in its starting state and
    /// takes its speech itself.
    ///
    /// # Errors
    ///
    /// As [`ScenarioRun::launch_with`], before Verbatim's launch.
    pub(crate) fn recording_with(
        before: Option<Opened>,
        run_lock: &mut RunLock,
    ) -> io::Result<Self> {
        let given = Given {
            theme: None,
            settings: &[],
            file: SettingsFile::Own,
        };
        Self::start(
            given,
            before,
            &REWRITE,
            (None, Keeping::AsAsked),
            Some(connect_nothing),
            run_lock,
        )
    }

    /// The agent, for what only a scenario file's run asks of it.
    pub(crate) fn agent(&mut self) -> &mut AgentClient {
        &mut self.agent
    }

    /// [`ScenarioRun::launch_with`], or a run against another reader when
    /// `other` connects to its speech.
    fn start(
        given: Given<'_>,
        before: Option<Opened>,
        images: &'static Images,
        (lines, keeping): (Option<Selection>, Keeping),
        other: Option<fn(&mut AgentClient) -> io::Result<OtherReader>>,
        run_lock: &mut RunLock,
    ) -> io::Result<Self> {
        let agent_addr =
            endpoint().ok_or_else(|| io::Error::other(format!("{ENDPOINT_ENV} is not set")))?;

        // An earlier run that ended without its cleanup can have left its
        // Verbatim running from the stage, which staging would then fail to
        // overwrite: everything the agent launched is ended first. A Notepad
        // an earlier run left has its harness tabs closed as tabs before
        // that: Windows 11 Notepad ended by its handle keeps its tabs, and
        // opens them again next time, with their documents, which are kept
        // until their tabs close.
        let unset = lines.unwrap_or(Selection::Level(images.level));
        let remote = is_remote();
        let verbatim_exe = verbatim_exe_path().with_file_name(images.launched);
        let mut agent = AgentClient::connect(&agent_addr)?;
        refuse_beside_nvda(other.is_none(), || agent.nvda_running())?;
        if other.is_none() {
            let launched_in = if remote {
                let folder = verbatim_exe.parent();
                folder.unwrap_or(Path::new("")).to_path_buf()
            } else {
                stage_directory()
            };
            refuse_beside_verbatim(&launched_in, || agent.running_verbatim())?;
        }
        close_notepad_tabs(&mut agent)?;
        let ended = agent.end_launched(CLOSE_TIMEOUT)?;
        if ended > 0 {
            println!("ended {ended} process(es) an earlier run left running");
        }
        // Only now does no recording process of an earlier run hold its
        // folder. The stage of a remote run is the other machine's, so its
        // lock never names it.
        if !remote {
            run_lock.clear_stage(&stage_directory())?;
        }
        // Windows Terminal windows are watched from here on: one opened
        // before the run is not the run's (`ScenarioRun::foreign_terminal_windows`).
        let _ = agent.take_foreign_terminal_windows()?;

        if other.is_some() && remote {
            return Err(io::Error::other(format!(
                "NVDA runs on this machine, where its speech is read on 127.0.0.1; unset {REMOTE_ENV}"
            )));
        }
        if !remote && std::env::var_os(VERBATIM_EXE_ENV).is_none() {
            build_default_source_binaries(images)?;
        }
        if !remote && !verbatim_exe.is_file() {
            return Err(io::Error::other(format!(
                "{} not found at {}: run `cargo verbatim-build` first (or set {VERBATIM_EXE_ENV} to override its folder, or {REMOTE_ENV} if it lives on the agent's machine)",
                images.launched,
                verbatim_exe.display()
            )));
        }
        let (launch_exe, launch_dir, settings_held) = if remote {
            let exe_dir = verbatim_exe
                .parent()
                .ok_or_else(|| io::Error::other("verbatim.exe path has no parent directory"))?
                .to_path_buf();
            (verbatim_exe, exe_dir, None)
        } else {
            let source_dir = verbatim_exe
                .parent()
                .ok_or_else(|| io::Error::other("verbatim.exe path has no parent directory"))?;
            let stage_dir = stage_binaries(source_dir, images)?;
            write_settings(&stage_dir, &run_settings(given.theme, given.settings)?)?;
            stage_theme(&stage_dir, given.theme)?;
            let held = hold(&stage_dir, given.file)?;
            (stage_dir.join(images.launched), stage_dir, held)
        };
        let exe_str = launch_exe
            .to_str()
            .ok_or_else(|| io::Error::other("verbatim.exe path is not valid UTF-8"))?
            .to_owned();
        let run_dir = launch_dir
            .to_str()
            .ok_or_else(|| io::Error::other("verbatim.exe directory is not valid UTF-8"))?
            .to_owned();
        let stderr_path = verbatim_stderr_log_path(&launch_dir)?;

        if remote {
            write_remote_settings(&mut agent, &run_dir, given)?;
        }
        // Leftovers are closed first, while a window of theirs is still where
        // it was, not minimized.
        sweep_leftovers(&mut agent, &run_dir)?;
        // The windows the scenario starts with, recorded before it opens
        // anything, its document included, so cleanup can prove that every
        // window it opened has gone whatever the window's title has become.
        // Minimizing, which comes after, changes no window's identity.
        agent.record_windows()?;
        let (document, in_front) = match before {
            Some(Opened::Document(document)) => (Some(document), None),
            Some(Opened::InFront(text_box)) => (None, Some(text_box)),
            None => (None, None),
        };
        // The text box's files, which cleanup deletes with the scenario's
        // other harness folders.
        let in_front = in_front.map(|text_box| {
            let folder = format!(r"{run_dir}\{}", harness_marker(&text_box.name));
            (text_box, folder)
        });
        // What the start opens, its document's Notepad first, is closed by
        // one path when a later step fails ([`close_opened`]), so a failed
        // start leaves nothing it launched running.
        let mut opened = Vec::new();
        let started = (|| {
            if let Some(document) = document {
                open_document(&mut agent, &run_dir, &document, &mut opened)?;
            }
            let nvda = other.map(|connect| connect(&mut agent)).transpose()?;
            let (taskbar, outcome, desktop) = agent.minimize_all(MINIMIZE_TIMEOUT)?;
            if let Some(failure) = minimize_failure(&taskbar, outcome, &desktop) {
                return Err(io::Error::other(failure));
            }
            if let Some((text_box, folder)) = &in_front {
                open_in_front(&mut agent, &run_dir, folder, text_box, &mut opened)?;
            }
            if let Some((speech, timeline)) = nvda {
                return Ok(Started {
                    reader: Reader::Nvda,
                    ignored: Vec::new(),
                    speech,
                    timeline,
                    stderr_log_path: String::new(),
                    run_folder: None,
                    dumps_before: None,
                    trace_dumps_before: None,
                });
            }
            let dumps_before = crash_dumps(&mut agent, images);
            let trace_dumps_before = dumps_folder_entries(&mut agent, &run_dir)?;

            let ready_event = ready_event_name();
            agent.create_event(&ready_event)?;
            // A run is recorded by Verbatim, in a folder the launch names.
            let level = match keeping {
                Keeping::AsAsked => crate::run_recording::level(),
                Keeping::SmallTrace => Level::Off,
            };
            let folder = RunFolder::before_launch(&mut agent, &run_dir, level)?;
            let mut env: Vec<(String, String)> =
                vec![(READY_EVENT_ENV.to_owned(), ready_event.clone())];
            if !is_audible() {
                env.push(("VERBATIM_TEST_AUDIO".to_owned(), "null".to_owned()));
            }
            let filter = launch_filter(std::env::var(LOG_ENV), unset)?;
            env.push(("RUST_LOG".to_owned(), filter));
            if keeping == Keeping::SmallTrace {
                env.push((TEST_RING_BYTES.to_owned(), DUMPED_RING_BYTES.to_owned()));
            }
            let launched =
                agent.launch_verbatim(&exe_str, folder.as_ref(), &run_dir, &env, &stderr_path);
            let (verbatim_pid, ignored) = match launched {
                Ok((launched, ignored)) => (launched.pid, ignored),
                Err(error) => return Err(error),
            };
            let waited = ready_timeout(folder.as_ref());
            let ready = agent.wait_for_event(&ready_event, verbatim_pid, waited);
            let connected = match ready {
                // The status check is part of connecting, so that its failure
                // takes the cleanup below as every other start failure does.
                Ok(EventOutcome::Signalled) => {
                    connect(&agent_addr, images.bound).and_then(|mut connected| {
                        require_ready(&mut connected.0)?;
                        Ok(connected)
                    })
                }
                Ok(EventOutcome::Exited { exit_code }) => Err(io::Error::other(format!(
                    "Verbatim exited ({exit_code:?}) before it was ready; see \
                     {STDERR_FILE_NAME} and {VERBATIM_LOG} in the scenario's artifacts"
                ))),
                Ok(EventOutcome::JobProcessFailed(exit)) => Err(io::Error::other(format!(
                    "Verbatim's {} (pid {}) exited before Verbatim was ready, with exit code \
                     {:?}{}; see {STDERR_FILE_NAME} and {VERBATIM_LOG} in the scenario's artifacts",
                    exit.image,
                    exit.pid,
                    exit.exit_code,
                    if exit.abnormal { ", abnormally" } else { "" }
                ))),
                Ok(EventOutcome::TimedOut) => Err(io::Error::other(format!(
                    "Verbatim did not say it was ready within {waited:?}, and was still \
                     running when the wait ended; see {STDERR_FILE_NAME} and {VERBATIM_LOG} in \
                     the scenario's artifacts"
                ))),
                Err(error) => Err(error),
            };
            let (control, speech, timeline) = match connected {
                Ok(connected) => connected,
                Err(error) => {
                    // The recording holds what failed, to its last second.
                    let ended = end_with_its_recording(&mut agent, verbatim_pid, folder.as_ref());
                    let mut error = with_cleanup(error, "ending Verbatim", ended);
                    // Read once Verbatim is ended, so they hold all it wrote; the
                    // runner writes them to the scenario's artifacts
                    // ([`write_start_failure`]), as no scenario is made to
                    // collect them. One that cannot be read, such as the
                    // launch's log of a guardian that refused to start, is
                    // said in the error.
                    let launch_log = format!(
                        r"{}\{VERBATIM_LOG}",
                        launch_logs_dir(&run_dir, verbatim_pid)
                    );
                    let mut logs = Vec::new();
                    for (name, path) in [
                        (STDERR_FILE_NAME, &stderr_path),
                        (VERBATIM_LOG, &launch_log),
                    ] {
                        match agent.read_whole_file(path) {
                            Ok(bytes) => logs.push((name, bytes)),
                            Err(read) => {
                                error = with_cleanup(error, &format!("reading {path}"), Err(read));
                            }
                        }
                    }
                    return Err(StartFailure::error(&error, logs));
                }
            };
            Ok(Started {
                reader: Reader::Verbatim(VerbatimRun {
                    pid: verbatim_pid,
                    state: VerbatimState::Connected(control),
                    ready_event,
                    level,
                }),
                ignored,
                speech,
                timeline,
                stderr_log_path: stderr_path,
                run_folder: folder,
                dumps_before,
                trace_dumps_before: Some(trace_dumps_before),
            })
        })();
        let started = match started {
            Ok(started) => started,
            Err(error) => {
                let closed = close_opened(&mut agent, &opened);
                return Err(with_cleanup(error, "closing what the start opened", closed));
            }
        };
        Ok(Self {
            agent,
            reader: started.reader,
            images,
            ignored: started.ignored,
            speech: started.speech,
            timeline: started.timeline,
            launched: opened,
            started: Vec::new(),
            folders: in_front.into_iter().map(|(_, folder)| folder).collect(),
            stderr_log_path: started.stderr_log_path,
            run_dir,
            _settings_held: settings_held,
            run_folder: started.run_folder,
            last_input: None,
            keys_down: Vec::new(),
            expected_exits: Vec::new(),
            dumps_before: started.dumps_before,
            dumps_collected: Vec::new(),
            trace_dumps_before: started.trace_dumps_before,
            asked_dumps: Vec::new(),
            cleaned_up: false,
            launch_evidence: Vec::new(),
            not_responding_chains: None,
            verbatim_dumps: Vec::new(),
            not_responding_dumps: Vec::new(),
            to_dump: ToDump::default(),
            runner_load: None,
            restarts: Vec::new(),
            reader_crashes: Vec::new(),
        })
    }
}

/// The variable naming the event Verbatim sets once it is ready for input;
/// read by `verbatim-core-shell`.
const READY_EVENT_ENV: &str = "VERBATIM_READY_EVENT";

/// A name for this launch's readiness event, unique to this test process
/// and launch.
fn ready_event_name() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!(
        r"Local\verbatim-e2e-ready-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Cleans up what an earlier run that ended without its own cleanup left
/// behind: every process the agent launched that is still running is ended
/// by its own handle; every window an abandoned scenario opened and left
/// ([`AgentClient::close_abandoned_windows`]) is reported and closed by its
/// handle; a Notepad tab of a harness document is closed as a tab; any other
/// window titled with a name the harness makes ([`is_harness_window`]) is
/// reported and left open; the modules a
/// `reload` step wrote are removed ([`remove_modules`]); and the harness files and folders left
/// in `directory` are deleted, but not Notepad's documents
/// ([`HARNESS_FILE_EXTENSION`]).
///
/// # Errors
///
/// Returns an error naming anything that could not be cleaned up.
fn sweep_leftovers(agent: &mut AgentClient, directory: &str) -> io::Result<()> {
    // Tabs first, as tabs: a Notepad ended by its handle keeps them for its
    // next session, without their documents, which are deleted below.
    close_notepad_tabs(agent)?;
    let ended = agent.end_launched(CLOSE_TIMEOUT)?;
    if ended > 0 {
        println!("ended {ended} process(es) an earlier run left running");
    }
    // The windows an earlier scenario opened and still had open when its
    // test process ended before its cleanup, or when its cleanup found
    // them open, whatever their titles have become. The agent closes only
    // windows that it knows that scenario opened, never the owner's own
    // (`scenario_windows` in the agent says why that is safe).
    let AbandonedWindows {
        found,
        remaining,
        others,
    } = agent.close_abandoned_windows(CLOSE_TIMEOUT)?;
    for window in &others {
        eprintln!(
            "a window opened while an earlier scenario ran, which that scenario did not open, \
             is left open: {}",
            describe_window(window)
        );
    }
    for window in &found {
        eprintln!(
            "an earlier scenario ended before its cleanup proved it left no window open; \
             closing the window it left: {}",
            describe_window(window)
        );
    }
    if !remaining.is_empty() {
        return Err(io::Error::other(format!(
            "window(s) an earlier scenario left open did not close within {CLOSE_TIMEOUT:?}: {}",
            describe_windows(&remaining)
        )));
    }
    // What is left with the harness's title has no process or handle the
    // agent knows: it ended every process it launched above and closed every
    // window an abandoned scenario it watched opened. So these are the windows
    // of a run whose agent has since restarted, and a title alone does not say
    // that a window is the harness's: they are left open, and no scenario takes
    // one for its own, since each run's names are its own.
    // Notepad's were closed above, as tabs.
    for window in agent.foreground_info()?.windows {
        if is_harness_window(&window.title) && !is_notepad(&window.image) {
            eprintln!(
                "a window titled with an earlier run's harness name is left open, close it \
                 yourself: {}",
                describe_window(&window)
            );
        }
    }
    remove_modules(agent, directory)?;
    for name in agent.list_files(directory)?.iter().filter(|name| {
        name.starts_with(DOCUMENT_MARKER)
            && Path::new(name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case(HARNESS_FILE_EXTENSION))
    }) {
        agent.delete_file(&format!(r"{directory}\{name}"))?;
    }
    for name in agent
        .list_folders(directory)?
        .iter()
        .filter(|name| name.starts_with(DOCUMENT_MARKER))
    {
        agent.delete_folder(&format!(r"{directory}\{name}"))?;
    }
    Ok(())
}

/// The error NVDA's reference run gives for what needs Verbatim: there is
/// no Verbatim to `what`.
pub(super) fn no_verbatim(what: &str) -> io::Error {
    io::Error::other(format!(
        "NVDA's reference run launches no Verbatim, so there is no Verbatim to {what}"
    ))
}

/// The speech of NVDA's reference run, which the run takes itself.
fn connect_nothing(_agent: &mut AgentClient) -> io::Result<OtherReader> {
    let timeline = Timeline::new();
    let speech = crate::nvda_run::no_speech(timeline.clone())?;
    Ok((speech, timeline))
}

/// Connects to a just-launched, ready Verbatim: the command connection,
/// then a second one subscribed to its speech, whose waits last at most
/// `bound`.
pub(super) fn connect(
    agent_addr: &str,
    bound: Duration,
) -> io::Result<(ControlClient, SpeechCollector, Timeline)> {
    let timeline = Timeline::new();
    let (control, speech) = connect_with(agent_addr, timeline.clone(), bound)?;
    Ok((control, speech, timeline))
}

/// [`connect`], its speech pushed to `timeline`.
pub(super) fn connect_with(
    agent_addr: &str,
    timeline: Timeline,
    bound: Duration,
) -> io::Result<(ControlClient, SpeechCollector)> {
    let control = AgentClient::connect(agent_addr)?.open_control_tunnel()?;
    let speech_tunnel = AgentClient::connect(agent_addr)?.open_control_tunnel()?;
    let speech = SpeechCollector::subscribe(speech_tunnel, timeline, bound)
        .map_err(|error| io::Error::other(format!("could not subscribe to speech: {error}")))?;
    Ok((control, speech))
}

/// Refuses a run that launches Verbatim while NVDA runs in the agent's
/// session (Dickson's decision, 2026-12-18), before the run touches the
/// desktop: the two would both speak and take the keys, and NVDA's UI
/// Automation calls would run beside the run's. `nvda_running` is asked
/// only for such a run; a run against NVDA, comparing or recording, is
/// neither asked about nor refused, and NVDA is never stopped.
fn refuse_beside_nvda(
    launches_verbatim: bool,
    nvda_running: impl FnOnce() -> io::Result<bool>,
) -> io::Result<()> {
    if launches_verbatim && nvda_running()? {
        return Err(io::Error::other(
            "NVDA is running, and a run of Verbatim does not start beside it. Exit NVDA, then run the command again.",
        ));
    }
    Ok(())
}

/// [`refuse_beside_verbatim`] for a command that runs scenarios on this
/// machine, before it builds anything: each scenario asks again as it starts.
///
/// # Errors
///
/// A Verbatim that is not an earlier run's is running, or which one is could
/// not be read.
pub fn refuse_beside_the_users_verbatim() -> io::Result<()> {
    refuse_beside_verbatim(
        &stage_directory(),
        verbatim_agent::session::running_verbatim,
    )
}

/// Refuses a run that launches the Verbatim in the folder `launched_in` while
/// one from any other folder runs, whose program `running` gives: one Verbatim
/// runs in a session, and the launch would end the other (ADR 0010, "The
/// guardian"), leaving its user with no speech. One from that same folder is an
/// earlier run's, which this run ends or takes over from, since nobody else
/// starts a Verbatim there.
fn refuse_beside_verbatim(
    launched_in: &Path,
    running: impl FnOnce() -> io::Result<Option<PathBuf>>,
) -> io::Result<()> {
    let Some(program) = running()? else {
        return Ok(());
    };
    if program
        .parent()
        .is_some_and(|folder| folder.as_os_str().eq_ignore_ascii_case(launched_in))
    {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "Verbatim is running, from {}, and a run of another Verbatim would end it. Exit it, then run the command again.",
        program.display()
    )))
}

/// Fails unless `control`'s Verbatim says it is ready.
pub(super) fn require_ready(control: &mut ControlClient) -> io::Result<()> {
    let status = ok_or_error(control.request(Request::Status)?)?;
    if matches!(
        status,
        Frame::Reply {
            payload: ReplyPayload::Status(ref info),
            ..
        } if info.ready
    ) {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "Verbatim set its readiness event but its status is not ready: {status:?}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use verbatim_log::Level;

    use std::path::{Path, PathBuf};

    use super::{Selection, VarError, launch_filter, refuse_beside_nvda, refuse_beside_verbatim};

    /// Verbatim is launched with the lines asked for, or its reader's
    /// level's, and the judged lines.
    #[test]
    fn a_launch_writes_the_lines_asked_for_and_those_it_is_judged_by() {
        let filter = |level| Selection::Level(level).filter_with_judged();
        let unset = launch_filter(
            Err(VarError::NotPresent),
            Selection::Level(Level::InputOutput),
        )
        .unwrap();
        assert_eq!(unset, filter(Level::InputOutput));
        let given =
            launch_filter(Ok("info".to_owned()), Selection::Level(Level::InputOutput)).unwrap();
        assert_eq!(given, filter(Level::Info));
    }

    /// A value that names no level fails the launch, naming the variable and
    /// what it takes.
    #[test]
    fn a_value_that_names_no_level_fails_the_launch() {
        for given in [
            Ok(String::new()),
            Ok("loud".to_owned()),
            Err(VarError::NotUnicode("info".into())),
        ] {
            let refused = launch_filter(given, Selection::Level(Level::InputOutput)).unwrap_err();
            let said = refused.to_string();
            assert!(said.starts_with("VERBATIM_E2E_LOG"), "{said}");
            assert!(said.contains("debug_warning, input_output"), "{said}");
        }
    }

    /// A run of Verbatim is refused while NVDA runs, and starts when it
    /// does not; a run against NVDA never asks.
    #[test]
    fn a_verbatim_run_is_refused_beside_nvda_and_a_run_against_nvda_is_not() {
        let refused = refuse_beside_nvda(true, || Ok(true)).unwrap_err();
        assert!(
            refused.to_string().starts_with("NVDA is running"),
            "{refused}"
        );
        refuse_beside_nvda(true, || Ok(false)).unwrap();
        refuse_beside_nvda(false, || panic!("a run against NVDA asked whether it runs")).unwrap();
    }

    /// A run is refused beside a Verbatim from another folder, naming it, and
    /// not beside an earlier run's, from the folder it launches its own in.
    #[test]
    fn a_run_is_refused_beside_a_verbatim_that_is_not_an_earlier_runs() {
        let beside = |program: Option<&str>| {
            let launched_in = Path::new(r"F:\verbatim\target\e2e-stage");
            refuse_beside_verbatim(launched_in, || Ok(program.map(PathBuf::from)))
        };
        beside(None).unwrap();
        beside(Some(r"f:\Verbatim\target\e2e-stage\verbatim-guardian.exe")).unwrap();
        for users in [
            r"F:\verbatim\target\debug\verbatim-guardian.exe",
            r"F:\other\target\e2e-stage\verbatim-guardian.exe",
        ] {
            let refused = beside(Some(users)).unwrap_err().to_string();
            assert!(refused.starts_with("Verbatim is running"), "{refused}");
            assert!(refused.contains(users), "{refused}");
        }
    }
}
