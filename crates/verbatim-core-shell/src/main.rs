//! `verbatim-core-rewrite.exe`: the rewrite's Core, its reducer served by
//! Core's shell (`books/dev/src/reference/crates/verbatim-core-shell.md`).
//! It runs only under its guardian, which starts it with `--guardian`, the
//! link's handles, and `--extensions-off` on its last restart
//! (`docs/design/guardian.md`, section 1); started any other way it tells
//! the user to run the guardian and ends. The main thread installs the
//! panic hook, takes the link and installs the exception filter, hands the
//! run's clock on, reads `settings.toml` once, chooses the log filter and
//! hands it to every child as `RUST_LOG`, parses the launch's log folder
//! the guardian made, starts the log's writer
//! (`docs/design/logging-latency.md`, section 3.1), holds the processes the
//! end-to-end harness names in `VERBATIM_IGNORE_PIDS`, makes the GUI's
//! channel, spawns Core's thread, waits once for Core's inbox, and then
//! runs the GUI, Verbatim's tray icon and exit-only menu, on this thread
//! for the process's life (`docs/design/protocol.md` 117; `docs/design/shell-tray-and-sounds.md`, section 4.3).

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

use std::ffi::OsString;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use verbatim_core_shell::first;
use verbatim_core_shell::harness::{self, Audio, Fault, ReadyEvent};
use verbatim_core_shell::keys::KeysStart;
use verbatim_core_shell::launch::Launcher;
use verbatim_core_shell::shell::{Item, Start, Unstarted, run_core};
use verbatim_core_shell::speech::SpeechStart;
use verbatim_core_shell::windows::{IgnoredProcesses, hold_ignored, system};
use verbatim_core_shell::{Lost, core_exit};
use verbatim_gui::LoopEnd;
use verbatim_live::Live;
use verbatim_live::core_shell::door::guardian::{self as crash, park_forever};
use verbatim_live::core_shell::door::guardian::{GuardianLink, LinkMiss};
use verbatim_live::core_shell::door::launch::OutpostOptions;
use verbatim_live::core_shell::door::launch::{CoreRecording, Refused};
use verbatim_live::core_shell::door::process::end_without_detach;
use verbatim_live::core_shell::door::process::{ProcessRead, read_process, this_process};
use verbatim_live::core_shell::door::run::report_error;
use verbatim_live::core_shell::door::run::{self as log, LogFolder};
use verbatim_log::Category;
use verbatim_model::TraceId;
use verbatim_protocol::peer::ProcessRun;
use verbatim_protocol::peer::end::CoreEnd;
use verbatim_recording::files::Disk;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::start::{CoreStart, Start as Read};
use verbatim_windows_calls::api::Recorded;

/// The guardian's executable, which a user runs (`docs/design/guardian.md`,
/// section 1), `verbatim-guardian.exe` while `verbatim-app` holds
/// `verbatim.exe` (Claude, 2026-12-09).
const GUARDIAN: &str = "verbatim-guardian";

fn main() -> ExitCode {
    verbatim_core_shell::core_exit::install_panic_hook();
    let arguments = match Live::arguments::<Arguments>() {
        Ok(arguments) => arguments,
        Err(malformed) => {
            report_error!("Verbatim's Core was given a malformed recording: {malformed}");
            end_without_detach(CoreEnd::StartFailed.code());
        }
    };
    let given = match &arguments.guardian {
        GuardianArgument::Absent => None,
        GuardianArgument::Given(value) => Some(value.as_str()),
        GuardianArgument::NoValue => {
            report_error!("Verbatim's Core was given --guardian with no value");
            end_without_detach(CoreEnd::StartFailed.code());
        }
    };
    #[expect(
        unsafe_code,
        reason = "the link's handles are taken once, before any thread starts"
    )]
    // SAFETY: the values are the handles the guardian made inheritable for
    // this process alone; nothing else in it owns them, and this is the
    // one take.
    let link = unsafe { GuardianLink::take(given) };
    let link = match link {
        Ok(link) => link,
        Err(LinkMiss::Missing) => {
            report_error!("Verbatim's Core runs only under its guardian: run {GUARDIAN}.exe");
            end_without_detach(CoreEnd::StartFailed.code());
        }
        Err(miss) => {
            report_error!("Verbatim's Core cannot take its guardian's link: {miss}");
            end_without_detach(CoreEnd::StartFailed.code());
        }
    };
    crash::install_exception_filter();
    #[expect(
        unsafe_code,
        reason = "the environment is changed before any thread starts"
    )]
    // SAFETY: first thing in `main`, before any thread starts: every
    // process Core launches reads the same clock.
    let handed = unsafe { verbatim_live::core_shell::door::run::hand_on() };
    if let Err(error) = handed {
        report_error!("Verbatim's Core cannot start: {error}");
        end_without_detach(CoreEnd::StartFailed.code());
    }
    let folder = match first::own_folder() {
        Ok(folder) => folder,
        Err(error) => {
            report_error!("Verbatim's Core cannot find its own folder: {error}");
            end_without_detach(CoreEnd::StartFailed.code());
        }
    };
    // Every read of Core's surroundings at its start, once, before its log's
    // writer: what its log's `process` line holds.
    let read = first::read_start(&arguments.line, &folder);
    let (settings, unread) = first::settings(&read, &folder);
    let chosen = log::Chosen::from_settings(&settings.log_level);
    #[expect(
        unsafe_code,
        reason = "the environment is changed before any thread starts"
    )]
    // SAFETY: no thread has started yet: the log's writer starts below.
    // Every child inherits Core's filter, so one setting governs every
    // process (`docs/design/logging-latency.md`, section 3.2).
    unsafe {
        std::env::set_var("RUST_LOG", chosen.text());
    };
    let logs = match LogFolder::parse(first::variable(&read, log::FOLDER_VARIABLE)) {
        Ok(logs) => logs,
        Err(miss) => {
            report_error!("Verbatim's Core cannot start: {miss}");
            end_without_detach(CoreEnd::StartFailed.code());
        }
    };
    let name = match arguments.log_name() {
        Ok(name) => name,
        Err(miss) => {
            report_error!("Verbatim's Core cannot start: {miss}");
            end_without_detach(CoreEnd::StartFailed.code());
        }
    };
    let (filter, recorder) = start_log(name, logs, chosen, (&arguments, &read));
    // Core's trace numbers stay below 2^32, the speech pipeline's own ids
    // above it, so the two never meet in a speech frame.
    TraceId::namespace(std::process::id());
    verbatim_log::info!(
        Category::Processes,
        version = env!("CARGO_PKG_VERSION"),
        filter,
        "Verbatim's Core starting"
    );
    if let Some(error) = unread {
        verbatim_log::warning!(
            Category::Processes,
            %error, "the settings file could not be read; the defaults are used"
        );
    }
    let ProcessRead::Running { created, .. } = read_process(this_process()) else {
        report_error!("Verbatim's Core cannot read its own process");
        end_without_detach(CoreEnd::StartFailed.code());
    };
    let own = ProcessRun {
        pid: this_process(),
        created,
    };
    let ignored = ignored(&read, recorder);
    let options = OutpostOptions {
        remote_operations: settings.uia.remote_operations,
    };
    let launcher = Launcher::beside(
        &folder,
        options,
        ignored.pids(),
        arguments.recording.clone(),
    );
    let keys = match KeysStart::new(&settings) {
        Ok(keys) => keys,
        Err(error) => {
            report_error!("Verbatim's Core cannot read its gestures: {error}");
            end_without_detach(CoreEnd::StartFailed.code());
        }
    };
    let audio = match Audio::parse(first::variable(&read, harness::TEST_AUDIO)) {
        Ok(audio) => audio,
        Err(error) => cannot_start(&error),
    };
    let fault = match Fault::parse(first::variable(&read, harness::TEST_FAULT)) {
        Ok(fault) => fault,
        Err(error) => cannot_start(&error),
    };
    if arguments.extensions_off {
        // The breaker's last restart (`docs/design/guardian.md`, section 8):
        // the rewrite has no extension host yet, so there is nothing to
        // leave off.
        verbatim_log::warning!(
            Category::Processes,
            "started without extensions, the restart breaker's last restart"
        );
    }
    let pipe = match harness::control_pipe(first::variable(&read, harness::CONTROL_PIPE)) {
        Ok(pipe) => pipe,
        Err(error) => cannot_start(&error),
    };
    let record = sound_file(&arguments.recording);
    let ready = ReadyEvent::parse(first::variable(&read, harness::READY_EVENT));
    let speech = language_and_speech(&settings, &folder, (audio, record), recorder);
    // Both ends of the GUI's channel are made before Core's thread, which
    // uses the handle, so a command it posts before the GUI runs is taken
    // as the GUI starts.
    let (menu, menu_loop) = verbatim_gui::menu();
    let start = Start::new(
        recorder,
        settings.reader,
        launcher,
        ignored,
        own,
        (keys, speech, ready, menu),
        (link, pipe.clone(), fault),
    );
    let core = std::thread::Builder::new()
        .name(core_exit::CORE_THREAD.to_owned())
        .spawn(move || {
            let ran =
                std::panic::catch_unwind(AssertUnwindSafe(|| run_core(start, system(recorder))));
            core_unstarted(ran, &pipe)
        });
    if let Err(error) = core {
        verbatim_log::error!(Category::Processes, %error, "Core's thread could not start");
        end_without_detach(CoreEnd::Defect.code());
    }
    // The main thread's one wait, before it is the GUI thread: it ends as
    // Core's shell starts, or with the process when Core's thread fails
    // before it.
    let inbox = core_exit::inbox();
    let quit = Box::new(move || {
        // Refused only as the process ends.
        let _ = inbox.send(Item::Quit);
    });
    match menu_loop.run(quit) {
        // Core's thread is ending the process in its exit.
        Ok(LoopEnd::Asked) => park_forever(),
        Ok(LoopEnd::Unasked) => core_exit::restart(Lost::GuiLoopEnded),
        // wxWidgets failing to start fails Verbatim's start, with no
        // restart (`docs/design/containment.md`, section 1.4).
        Err(error) => {
            verbatim_log::error!(
                Category::Processes,
                %error, "Verbatim's GUI could not start; the process ends"
            );
            report_error!("Verbatim's GUI could not start: {error}");
            end_without_detach(CoreEnd::StartFailed.code());
        }
    }
}

/// Loads the settings' language, then reads what speech starts with: the
/// locale folder and the theme's sounds, read through the recorder, so each
/// read is an input line (`docs/design/recording.md`, "Files read while
/// running").
fn language_and_speech(
    settings: &verbatim_config::Settings,
    folder: &Path,
    audio: (Audio, Option<PathBuf>),
    recorder: &'static Recorder,
) -> SpeechStart {
    let mut files = Recorded::new(Disk, recorder);
    let locale = settings.locale.as_deref();
    verbatim_core_shell::locale::load(verbatim_i18n::loader(), &mut files, folder, locale);
    SpeechStart::new(settings, folder, audio, &mut files)
}

/// The processes the harness named for Core to ignore, as `read` read
/// them, held through Core's recorded process calls; a list that does not
/// parse ends the process, since Core cannot start.
fn ignored(read: &CoreStart<Vec<u8>>, recorder: &'static Recorder) -> IgnoredProcesses {
    match verbatim_core_shell_logic::start::ignored_pids(read) {
        Ok(pids) => {
            let ignored = hold_ignored(&pids, recorder);
            verbatim_log::info!(
                Category::Processes,
                named = ?pids, held = ?ignored.pids(), "the processes to ignore, held"
            );
            ignored
        }
        Err(error) => cannot_start(&error),
    }
}

/// Ends the process for `run_core`'s end on Core's thread: it returns only
/// when Core could not start, and a panic before Core's loop is caught
/// here, so the main thread, which runs the GUI, joins nothing.
fn core_unstarted(
    ran: std::thread::Result<Result<std::convert::Infallible, Unstarted>>,
    pipe: &str,
) -> ! {
    match ran {
        // A port or a thread that could not be made before Core ran: the
        // restart path, as at a panic (`docs/design/guardian.md`). A failed
        // wait ends the process on Core's thread (`run_core`).
        // A control pipe another process holds, or that could not be made:
        // a start that failed, so that the harness's ready wait sees it
        // (`docs/design/guardian.md`).
        Ok(Err(Unstarted::ControlPipe(error))) => {
            verbatim_log::error!(
                Category::Processes,
                %error, pipe, "Core could not serve its control pipe; the process ends"
            );
            report_error!("Core could not serve its control pipe {pipe}: {error}");
            end_without_detach(CoreEnd::StartFailed.code());
        }
        Ok(Err(Unstarted::Other(error))) => {
            verbatim_log::defect!(
                Category::Processes,
                %error, "Core could not start; the process ends"
            );
            report_error!("Core could not start: {error}");
            end_without_detach(CoreEnd::Defect.code());
        }
        Ok(Ok(never)) => match never {},
        // A panic on Core's thread before its loop, which the panic hook
        // has logged and handed to the guardian's snapshot.
        Err(payload) => {
            drop(payload);
            end_without_detach(CoreEnd::Panicked.code())
        }
    }
}

/// `--guardian` on Core's command line.
#[derive(Debug, Default)]
enum GuardianArgument {
    /// It was not given.
    #[default]
    Absent,
    /// It was the last argument, with no value after it.
    NoValue,
    /// It was given this value.
    Given(String),
}

/// Core's command line.
#[derive(Debug, Default)]
struct Arguments {
    /// The line as it was given, which Core's start reads.
    line: Vec<OsString>,
    /// `--guardian`, and its value.
    guardian: GuardianArgument,
    /// `--log-name`, Core's name in the log; none when it is missing or no
    /// name.
    log_name: Option<log::ProcessName>,
    /// `--extensions-off`.
    extensions_off: bool,
    /// Whether this generation records, from `--recording`,
    /// `--recording-folder` and `--recording-generation`.
    recording: CoreRecording,
}

impl verbatim_live::Line for Arguments {
    type Refused = Refused;

    fn parse(arguments: Vec<OsString>) -> Result<Self, Refused> {
        Self::read(arguments)
    }
}

impl verbatim_live::Logged for Arguments {
    fn log(&self, pid: std::num::NonZeroU32) -> Option<(&Path, verbatim_recording::ids::LogId)> {
        match &self.recording {
            CoreRecording::On {
                folder, generation, ..
            } => Some((
                folder,
                verbatim_recording::ids::LogId::Core {
                    pid,
                    generation: *generation,
                },
            )),
            CoreRecording::Off => None,
        }
    }
}

impl Arguments {
    /// Core's name in the log, or why Core cannot start without it.
    fn log_name(&self) -> Result<log::ProcessName, String> {
        self.log_name
            .clone()
            .ok_or_else(|| format!("its guardian gave it no {}", log::LOG_NAME))
    }

    /// Parses the arguments, as `args_os` gives them; one Core does not
    /// know, or one that is not Unicode, is reported and passed over.
    ///
    /// # Errors
    ///
    /// The recording's arguments are partial or malformed.
    fn read(arguments: Vec<OsString>) -> Result<Self, Refused> {
        let line = arguments.clone();
        let (recording, rest) = CoreRecording::take(arguments)?;
        let mut parsed = Self {
            line,
            recording,
            ..Self::default()
        };
        let mut arguments = rest.into_iter();
        while let Some(argument) = arguments.next() {
            match argument.to_str() {
                Some("--guardian") => {
                    // A value that is not Unicode is no link's, and the
                    // link's parse refuses it, naming it.
                    parsed.guardian = match arguments.next() {
                        Some(value) => {
                            GuardianArgument::Given(value.to_string_lossy().into_owned())
                        }
                        None => GuardianArgument::NoValue,
                    };
                }
                Some(log::LOG_NAME) => {
                    parsed.log_name = arguments
                        .next()
                        .and_then(|value| log::ProcessName::parse(value.to_str()?));
                }
                Some("--extensions-off") => parsed.extensions_off = true,
                Some(_) | None => {
                    report_error!("Verbatim's Core passes over the argument {argument:?}");
                }
            }
        }
        Ok(parsed)
    }
}

/// Ends Core before it has started, for `error`, which its log and its
/// standard error say.
fn cannot_start(error: &dyn std::fmt::Display) -> ! {
    verbatim_log::error!(Category::Processes, %error, "Core cannot start");
    report_error!("Verbatim's Core cannot start: {error}");
    end_without_detach(CoreEnd::StartFailed.code())
}

/// Starts Core's log, whose lines name it `name`, then its recorder, whose
/// `process` line holds `read`: the log's filter, as text, and the recorder.
fn start_log(
    name: log::ProcessName,
    logs: LogFolder,
    chosen: log::Chosen,
    (arguments, read): (&Arguments, &CoreStart<Vec<u8>>),
) -> (String, &'static Recorder) {
    let filter = chosen.text().to_owned();
    let unmade = matches!(logs, LogFolder::Unmade);
    if let Err(error) = log::start(name, Some(logs), chosen) {
        report_error!("Verbatim's Core cannot start: {error}");
        end_without_detach(CoreEnd::StartFailed.code());
    }
    if unmade {
        verbatim_log::warning!(
            Category::Processes,
            "the guardian could not make this launch's log folder, so no reader or synthesizer host writes a log file"
        );
    }
    (filter, start_recorder(arguments, read))
}

/// Starts Core's recorder through `verbatim_live::Live::start`, after its
/// log's writer and before any other thread (`docs/design/recording.md`,
/// section 3.10), and hands it out: `Recorder::Off` when the generation
/// does not record.
fn start_recorder(arguments: &Arguments, read: &CoreStart<Vec<u8>>) -> &'static Recorder {
    Live::start(
        arguments,
        verbatim_live::core_shell::door::launch::Build {
            commit: env!("VERBATIM_COMMIT"),
            profile: verbatim_live::core_shell::door::launch::Build::profile(),
        },
        verbatim_live::core_shell::door::launch::Starting {
            role: "core main",
            apartment: verbatim_recording::line::Apartment::None,
            start: Read::Core(read.clone()),
        },
    )
}

/// The sound file the speech side's tap writes when the generation
/// records at the `video` level, `speech-core-<pid>-<generation>.wav` in
/// the recording's folder; none at any other level, where no tap runs
/// (`docs/design/recording.md`, section 3.6).
fn sound_file(recording: &CoreRecording) -> Option<PathBuf> {
    match recording {
        CoreRecording::On {
            folder,
            generation,
            recorded,
        } if recorded.taps_sound() => Some(folder.join(format!(
            "speech-core-{}-{generation}.wav",
            std::process::id()
        ))),
        CoreRecording::On { .. } | CoreRecording::Off => None,
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::num::NonZeroU32;
    use std::path::Path;

    use verbatim_live::{Line as _, Logged as _};
    use verbatim_recording::ids::LogId;

    use super::Arguments;

    /// Core's line that records names its log by Core's generation, and one
    /// that does not has none.
    #[test]
    fn cores_recording_line_names_its_log_by_its_generation() {
        let pid = NonZeroU32::new(7).unwrap();
        let line = |text: &str| -> Vec<OsString> { text.split(' ').map(OsString::from).collect() };
        let recording = Arguments::parse(line(
            "--recording detailed --recording-folder runs --recording-generation 3",
        ))
        .unwrap();
        assert_eq!(
            recording.log(pid),
            Some((
                Path::new("runs"),
                LogId::Core {
                    pid,
                    generation: NonZeroU32::new(3).unwrap()
                }
            ))
        );
        let plain = Arguments::parse(line("--extensions-off")).unwrap();
        assert_eq!(plain.log(pid), None);
    }

    /// Core takes its name in the log from its guardian, and refuses to
    /// start with none: not given, given with no value, or no name.
    #[test]
    fn core_refuses_a_missing_or_malformed_log_name() {
        let name = |arguments: &[&str]| {
            let line = arguments.iter().map(OsString::from).collect();
            Arguments::parse(line).unwrap().log_name()
        };
        assert_eq!(
            name(&["--log-name", "core-1"]).map(|name| name.as_str().to_owned()),
            Ok("core-1".to_owned())
        );
        let refused = Err("its guardian gave it no --log-name".to_owned());
        for missing in [
            &["--extensions-off"][..],
            &["--log-name"],
            &["--log-name", ""],
            &["--log-name", "core 1"],
        ] {
            assert_eq!(name(missing), refused, "{missing:?}");
        }
    }
}
