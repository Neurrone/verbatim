//! `verbatim-core.exe`: the rewrite's Core, its reducer served by
//! Core's shell.
//! It runs only under its guardian, which starts it with `--guardian`, the
//! link's handles, `--dumps`, the dumps folder, `--trace`, its trace's
//! section, in a run that does not record, and `--extensions-off` on its
//! last restart (ADR 0010, "The guardian"); started any other way it tells
//! the user to run the guardian and ends. The main thread installs the
//! panic hook, takes the link and installs the exception filter, hands the
//! run's clock on, reads `settings.toml` once, chooses the log filter and
//! hands it to every child as `RUST_LOG`, parses the launch's log folder
//! the guardian made, starts the log's writer
//! (ADR 0011, "Logging and latency"), holds the processes the
//! end-to-end harness names in `VERBATIM_IGNORE_PIDS`, makes the GUI's
//! channel, starts the settings' saver, spawns Core's thread, waits once for Core's inbox, and then
//! runs the GUI, Verbatim's tray icon, menu and settings dialog, on this thread
//! for the process's life (ADR 0007, "The rewrite").

// Unit tests may panic, index, cast and compute freely.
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
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

use std::ffi::OsString;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use verbatim_config::{Loaded, RealDisk};
use verbatim_core::{Integrity, Posted};
use verbatim_core_shell::first;
use verbatim_core_shell::harness::{self, Audio, Fault, ReadyEvent};
use verbatim_core_shell::keys::KeysStart;
use verbatim_core_shell::launch::{Launcher, announcement};
use verbatim_core_shell::loader::Loader;
use verbatim_core_shell::saver::Saver;
use verbatim_core_shell::shell::{Dumps, Item, RunStart, ShellStart, Unstarted, run_core};
use verbatim_core_shell::speech::SpeechStart;
use verbatim_core_shell::windows::{IgnoredProcesses, hold_ignored, system};
use verbatim_core_shell::{Lost, core_exit};
use verbatim_core_shell_logic::modules::LoadedModules;
use verbatim_core_shell_logic::start::Reducing;
use verbatim_gui::{FromGui, GuiOutside, ListOutputs, LoopEnd};
use verbatim_live::Live;
use verbatim_live::core_shell::door::guardian::{self as crash, park_forever};
use verbatim_live::core_shell::door::guardian::{GuardianLink, error_reporting};
use verbatim_live::core_shell::door::launch::{CoreRecording, GenerationRecording, Refused};
use verbatim_live::core_shell::door::launch::{DUMPS, GENERATION, OutpostOptions, Own};
use verbatim_live::core_shell::door::launch::{InheritedSection, Recording, set_once};
use verbatim_live::core_shell::door::panics::{self, Panicked, Policy};
use verbatim_live::core_shell::door::process::{ProcessRead, read_process, this_process};
use verbatim_live::core_shell::door::process::{end_without_detach, own_integrity, windows_build};
use verbatim_live::core_shell::door::run::report_error;
use verbatim_live::core_shell::door::run::{self as log, LogFolder};
use verbatim_log::Category;
use verbatim_protocol::peer::ProcessRun;
use verbatim_protocol::peer::end::CoreEnd;
use verbatim_recording::files::Disk;
use verbatim_recording::recorder::{Carrier, Hands as _, Recorder, carrier};
use verbatim_recording::start::{CoreStart, Start as Read};
use verbatim_speech::Renderer;
use verbatim_windows_calls::api::{OutsideCall, Recorded};

/// The guardian's executable, which a user runs (ADR 0010, "The guardian"), `verbatim-guardian.exe` until it is renamed
/// `verbatim.exe` (`docs/roadmap/resilience.md`).
const GUARDIAN: &str = "verbatim-guardian";

fn main() -> ExitCode {
    panics::install(Policy::Core {
        release: core_exit::release_panicked,
    });
    let arguments = match Live::arguments::<Arguments>() {
        Ok(arguments) => arguments,
        Err(malformed) => {
            report_error!("Verbatim's Core cannot start: {malformed}");
            end_without_detach(CoreEnd::StartFailed.code());
        }
    };
    let link = links(&arguments);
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
    let loaded = first::loaded(&read, &folder);
    let begins = loaded.begins();
    let settings = begins.settings();
    error_reporting::follow(settings.windows_crash_dumps);
    let chosen = log::Chosen::from_settings(&settings.log_level);
    #[expect(
        unsafe_code,
        reason = "the environment is changed before any thread starts"
    )]
    // SAFETY: no thread has started yet: the log's writer starts below.
    // Every child inherits Core's filter, so one setting governs every
    // process (ADR 0011, "Logging and latency").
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
    let name = log::ProcessName::core(arguments.generation);
    let own = CoreLog(arguments.generation);
    let (filter, (recorder, ring)) = start_log(name, logs, chosen, (own, arguments.own, &read));
    let dumps = Dumps::of(arguments.dumps.clone(), arguments.recording.folder(), ring);
    verbatim_log::info!(
        Category::Processes,
        version = env!("CARGO_PKG_VERSION"),
        filter,
        dumps = %arguments.dumps.display(),
        "Verbatim's Core starting"
    );
    if let Loaded::Unreadable(error) = &loaded {
        verbatim_log::warning!(
            Category::Processes,
            %error, "the settings file could not be read; the defaults are used"
        );
    }
    let outside = Carrier::<carrier::Outside>::of(recorder);
    let (process, level) = outside.judged(
        OutsideCall::ReadOwn,
        || (read_process(this_process()), own_integrity()),
        |(process, _)| match process {
            ProcessRead::Running { .. } => Ok(()),
            unread @ (ProcessRead::Refused | ProcessRead::Ended | ProcessRead::Failed(_)) => {
                Err(format!("{unread:?}"))
            }
        },
    );
    let ProcessRead::Running { created, .. } = process else {
        report_error!("Verbatim's Core cannot read its own process");
        end_without_detach(CoreEnd::StartFailed.code());
    };
    let own = ProcessRun {
        pid: this_process(),
        created,
    };
    let own_integrity = level.map_or_else(
        || {
            verbatim_log::warning!(
                Category::Processes,
                "Core's own integrity level cannot be read, so no key is held"
            );
            Integrity::Unreadable
        },
        Integrity::Level,
    );
    let ignored = ignored(&read, recorder);
    let options = OutpostOptions {
        remote_operations: settings.uia.remote_operations,
    };
    let launcher = Launcher::beside(
        &folder,
        (options, settings.windows_crash_dumps),
        ignored.pids(),
        arguments.generation,
    );
    let keys = KeysStart::new(settings);
    let audio = match Audio::parse(first::variable(&read, harness::TEST_AUDIO)) {
        Ok(audio) => audio,
        Err(error) => cannot_start(&error),
    };
    let keyboard = match harness::keyboard(first::variable(&read, harness::TEST_HOOK)) {
        Ok(keyboard) => keyboard,
        Err(error) => cannot_start(&error),
    };
    let fault = match Fault::parse(first::variable(&read, harness::TEST_FAULT)) {
        Ok(fault) => fault,
        Err(error) => cannot_start(&error),
    };
    if arguments.extensions_off {
        // The breaker's last restart (ADR 0010, "The guardian"):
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
    let record = sound_file(arguments.generation, &arguments.recording);
    let ready = ReadyEvent::parse(read.variable(harness::READY_EVENT));
    if let Loaded::File(read) = &loaded {
        verbatim_core_shell_logic::start::warn_of_values(read);
    }
    let speech = SpeechStart::new(&folder, &settings.audio.player(), (audio, record));
    let renderer = renderer(settings, &folder, recorder);
    // Read here, before Core's thread is, which never reads the disk. The read
    // is recorded as what it gave, in the hand-off below.
    let Ok(modules) = outside.act(OutsideCall::ReadModules, || {
        LoadedModules::read(&mut Disk, &folder).inspect(LoadedModules::log)
    });
    let loader = Loader::new(folder.clone());
    let saver = outside.attempt(OutsideCall::StartSaver, || {
        Saver::start(RealDisk, folder, loaded, recorder)
    });
    let saver = match saver {
        Ok(saver) => saver,
        Err(error) => {
            report_error!("Verbatim's Core cannot start its settings' saver: {error}");
            end_without_detach(CoreEnd::StartFailed.code());
        }
    };
    // Both ends of the GUI's channel are made before Core's thread, which
    // uses the handle, so a command it posts before the GUI runs is taken
    // as the GUI starts.
    let (menu, menu_loop) = verbatim_gui::menu();
    // The reducer's part is written in a `send` line here, on the thread that
    // builds it.
    let before = Carrier::of(recorder);
    let reducing = before.send(Reducing {
        own,
        own_integrity,
        windows: windows(),
        announcement: announcement(&arguments.recording),
        modules,
        recording: dumps.recording_folder().cloned(),
    });
    let start = RunStart {
        shell: ShellStart {
            launcher,
            loader,
            ignored,
            renderer,
            pipe: pipe.clone(),
            ready,
            keyboard,
            fault,
            dumps,
            saver,
            recorder,
        },
        reducing,
        begins,
        keys,
        speech,
        menu,
        link,
        before,
    };
    let core = std::thread::Builder::new()
        .name(verbatim_recording::threads::CORE.to_owned())
        .spawn(move || {
            let ran = panics::catching("Core's thread", || run_core(start, system(recorder)));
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
    let tell = Box::new(move |told| {
        inbox.send(match told {
            FromGui::Quit => Item::Quit,
            FromGui::Dialog(said) => Item::Posted(Posted::Dialog(said)),
            FromGui::Blocked => Item::BlockedByBox,
        });
    });
    // Silent speech goes to none of the machine's devices, so none of them is offered.
    let list_outputs: ListOutputs = match audio {
        Audio::Device => Box::new(verbatim_audio_wasapi::list_outputs),
        Audio::Silent => Box::new(|| Ok(Vec::new())),
    };
    match menu_loop.run(GuiOutside { tell, list_outputs }) {
        // Core's thread is ending the process in its exit.
        Ok(LoopEnd::Asked) => park_forever(),
        Ok(LoopEnd::Unasked) => core_exit::release(Lost::GuiLoopEnded),
        // wxWidgets failing to start fails Verbatim's start, with no
        // restart.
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

/// What Core's words are rendered with, the theme and the language that
/// `settings` name, each file read through the recorder. The language is the
/// process's own too, for the GUI's words.
fn renderer(
    settings: &verbatim_config::Settings,
    folder: &Path,
    recorder: &'static Recorder,
) -> Renderer {
    let mut files = Recorded::new(Disk, recorder);
    let renderer = Renderer::read(&mut files, folder, settings);
    let outside = Carrier::<carrier::Outside>::of(recorder);
    if let Some(language) = renderer.language()
        && let Err(error) = outside.attempt(OutsideCall::LoadWords, || {
            language.load_into(verbatim_i18n::loader())
        })
    {
        verbatim_log::warning!(
            Category::General,
            %error, "the GUI's words did not load; embedded English is used"
        );
    }
    renderer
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
    ran: Result<Result<std::convert::Infallible, Unstarted>, Panicked>,
    pipe: &str,
) -> ! {
    match ran {
        // A port or a thread that could not be made before Core ran: the
        // restart path, as at a panic (ADR 0010, "The guardian"). A failed
        // wait ends the process on Core's thread (`run_core`).
        // A control pipe another process holds, or that could not be made:
        // a start that failed, so that the harness's ready wait sees it
        // (ADR 0010, "The guardian").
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
        Err(panicked) => {
            drop(panicked);
            end_without_detach(CoreEnd::Panicked.code())
        }
    }
}

/// Takes the links Core's guardian hands it, its own and its crash link,
/// before any thread starts; Core cannot start without either.
fn links(arguments: &Arguments) -> GuardianLink {
    #[expect(
        unsafe_code,
        reason = "the link's handles are taken once, before any thread starts"
    )]
    // SAFETY: the values are the handles the guardian made inheritable for
    // this process alone; nothing else in it owns them, and this is the
    // one take.
    let link = unsafe { GuardianLink::take(Some(&arguments.guardian)) };
    #[expect(
        unsafe_code,
        reason = "the crash link's handles are taken once, before any thread starts"
    )]
    // SAFETY: as above, for the crash link's handles.
    let crash = unsafe { crash::take_crash(arguments.crash.as_deref()) };
    match link.and_then(|link| crash.map(|()| link)) {
        Ok(link) => link,
        Err(miss) => {
            report_error!("Verbatim's Core cannot take its guardian's link: {miss}");
            end_without_detach(CoreEnd::StartFailed.code());
        }
    }
}

/// Core's command line.
#[derive(Debug)]
struct Arguments {
    /// The line as it was given, which Core's start reads.
    line: Vec<OsString>,
    /// `--guardian`'s value, the link its guardian made.
    guardian: String,
    /// `--crash`'s value, its crash link, whose take refuses a line without
    /// it.
    crash: Option<String>,
    /// `--generation`, which Core this is of its guardian's: its name in
    /// the log, the origin of its traces and its recorded log's id.
    generation: NonZeroU32,
    /// `--extensions-off`.
    extensions_off: bool,
    /// `--dumps`, the folder its guardian derived for every dump,
    /// absolute.
    dumps: PathBuf,
    /// Whether this generation records, from `--recording` and
    /// `--recording-folder`, which its readers' launches follow.
    recording: GenerationRecording,
    /// Where Core's own lines go: into the ring in the section `--trace`
    /// names, copied where the generation records.
    own: Recording<InheritedSection>,
}

impl verbatim_live::Line for Arguments {
    type Refused = Refused;

    fn parse(arguments: Vec<OsString>) -> Result<Self, Refused> {
        Self::read(arguments)
    }
}

/// Core's log, named by its generation.
struct CoreLog(NonZeroU32);

impl verbatim_live::Logged for CoreLog {
    fn log_id(&self, pid: NonZeroU32) -> verbatim_recording::ids::LogId {
        verbatim_recording::ids::LogId::Core {
            pid,
            generation: self.0,
        }
    }
}

impl Arguments {
    /// Parses the arguments, as `args_os` gives them; one Core does not
    /// know, or one that is not Unicode, is reported and passed over.
    ///
    /// # Errors
    ///
    /// No guardian started this Core, its guardian gave it no generation,
    /// a dumps folder twice, none or one not absolute, or the recording's
    /// arguments are partial or malformed.
    fn read(arguments: Vec<OsString>) -> Result<Self, Refused> {
        let line = arguments.clone();
        let (recording, rest) = CoreRecording::take(arguments)?;
        let (recording, own) = recording.split();
        let (mut guardian, mut generation, mut extensions_off) = (None, None, false);
        let (mut dumps, mut crash) = (None, None);
        let mut arguments = rest.into_iter();
        while let Some(argument) = arguments.next() {
            match argument.to_str() {
                // A value that is not Unicode is no link's, and the link's
                // parse refuses it, naming it.
                Some("--guardian") => {
                    guardian = arguments
                        .next()
                        .map(|value| value.to_string_lossy().into_owned());
                }
                Some(crash::CRASH) => {
                    crash = arguments
                        .next()
                        .map(|value| value.to_string_lossy().into_owned());
                }
                Some(GENERATION) => {
                    generation = arguments
                        .next()
                        .and_then(|value| value.to_str()?.parse().ok());
                }
                Some("--extensions-off") => extensions_off = true,
                Some(DUMPS) => set_once(&mut dumps, DUMPS, arguments.next())?,
                Some(_) | None => {
                    report_error!("Verbatim's Core passes over the argument {argument:?}");
                }
            }
        }
        let guardian = guardian.ok_or_else(|| {
            Refused(format!(
                "it runs only under its guardian: run {GUARDIAN}.exe"
            ))
        })?;
        let generation =
            generation.ok_or_else(|| Refused(format!("its guardian gave it no {GENERATION}")))?;
        let dumps = dumps
            .map(PathBuf::from)
            .ok_or_else(|| Refused(format!("its guardian gave it no {DUMPS}")))?;
        if !dumps.is_absolute() {
            return Err(Refused(format!(
                "{DUMPS} {} is not an absolute folder",
                dumps.display()
            )));
        }
        Ok(Self {
            line,
            guardian,
            crash,
            generation,
            extensions_off,
            dumps,
            recording,
            own,
        })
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
/// `process` line holds `read`: the log's filter, as text, the recorder,
/// and what Core keeps of its own ring, where it began.
fn start_log(
    name: log::ProcessName,
    logs: LogFolder,
    chosen: log::Chosen,
    (log, own, read): (CoreLog, Recording<InheritedSection>, &CoreStart<Vec<u8>>),
) -> (String, (&'static Recorder, Option<Own>)) {
    let filter = chosen.text().to_owned();
    let unmade = matches!(logs, LogFolder::Unmade);
    log::start(name, Some(logs), chosen);
    if unmade {
        verbatim_log::warning!(
            Category::Processes,
            "the guardian could not make this launch's log folder, so no reader or synthesizer host writes a log file"
        );
    }
    (filter, start_recorder(&log, own, read))
}

/// Starts Core's recorder through `verbatim_live::Live::start`,
/// after its log's writer and before any other thread, into `own`, and
/// hands it out, `Recorder::Off` when Core neither records nor traces,
/// with what Core keeps of its own ring, where it began.
fn start_recorder(
    log: &CoreLog,
    own: Recording<InheritedSection>,
    read: &CoreStart<Vec<u8>>,
) -> (&'static Recorder, Option<Own>) {
    Live::start(
        log,
        own,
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

/// The sound file Core writes from its start, where the generation records with
/// a video that runs.
fn sound_file(generation: NonZeroU32, recording: &GenerationRecording) -> Option<PathBuf> {
    match recording {
        GenerationRecording::Records { folder, recorded } if recorded.taps_sound() => {
            Some(verbatim_core_shell::speech::sound_file(folder, generation))
        }
        GenerationRecording::Records { .. } | GenerationRecording::DoesNotRecord => None,
    }
}

/// The build of the Windows Core runs on, none for one that cannot be read,
/// which is logged.
fn windows() -> Option<u32> {
    windows_build()
        .inspect_err(|error| {
            verbatim_log::warning!(
                Category::Processes,
                error,
                "Windows' build cannot be read, so no rule's test of it holds"
            );
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::num::NonZeroU32;
    use std::path::{Path, PathBuf};

    use verbatim_live::core_shell::door::launch::{GenerationRecording, Recorded, Recording};
    use verbatim_live::{Line as _, Logged as _};
    use verbatim_recording::ids::LogId;

    use super::{Arguments, CoreLog};

    fn line(text: &str) -> Vec<OsString> {
        text.split(' ').map(OsString::from).collect()
    }

    /// Core's line that records names its folder and its generation's
    /// recording; one that does not record says so whether or not it names
    /// Core's section; its log is named by its generation.
    #[test]
    fn cores_recording_line_names_its_log_by_its_generation() {
        let pid = NonZeroU32::new(7).unwrap();
        let generation = NonZeroU32::new(3).unwrap();
        assert_eq!(
            CoreLog(generation).log_id(pid),
            LogId::Core { pid, generation }
        );
        let recording = Arguments::parse(line(
            r"--guardian 1 --generation 3 --dumps C:\d --recording detailed --recording-folder runs --trace 9",
        ))
        .unwrap();
        let Recording::Traced { section, folder } = &recording.own else {
            panic!("recorded");
        };
        assert_eq!((section.value(), folder), (9, &Some(PathBuf::from("runs"))));
        assert_eq!(
            recording.recording,
            GenerationRecording::Records {
                folder: PathBuf::from("runs"),
                recorded: Recorded::Detailed
            }
        );
        let traced =
            Arguments::parse(line(r"--guardian 1 --generation 3 --dumps C:\d --trace 9")).unwrap();
        let Recording::Traced { section, folder } = &traced.own else {
            panic!("traced");
        };
        assert_eq!((section.value(), folder), (9, &None));
        assert_eq!(traced.recording, GenerationRecording::DoesNotRecord);
        let plain = Arguments::parse(line(r"--guardian 1 --generation 3 --dumps C:\d")).unwrap();
        assert_eq!(plain.own, Recording::Off);
        assert_eq!(plain.recording, GenerationRecording::DoesNotRecord);
        assert_eq!(plain.dumps, Path::new(r"C:\d"));
    }

    /// Core takes its generation from its guardian, and refuses to start
    /// with none: not given, given with no value, or no generation's
    /// number. Started with no guardian, it names the program to run.
    #[test]
    fn core_refuses_a_line_with_no_guardian_or_no_generation() {
        let parsed = |arguments: &[&str]| {
            Arguments::parse(arguments.iter().map(OsString::from).collect())
                .map(|arguments| arguments.generation.get())
                .map_err(|refused| refused.to_string())
        };
        assert_eq!(
            parsed(&["--guardian", "1", "--generation", "3", "--dumps", r"C:\d"]),
            Ok(3)
        );
        for (dumps, refused) in [
            (&["--dumps"][..], "--dumps has no value"),
            (&[], "its guardian gave it no --dumps"),
            (&["--dumps", "d"], "--dumps d is not an absolute folder"),
            (&["--dumps", ""], "--dumps  is not an absolute folder"),
            (
                &["--dumps", "--extensions-off"],
                "--dumps --extensions-off is not an absolute folder",
            ),
            (
                &["--dumps", r"C:\d", "--dumps", r"C:\e"],
                "--dumps is given twice",
            ),
        ] {
            let mut line = vec!["--guardian", "1", "--generation", "3"];
            line.extend_from_slice(dumps);
            assert_eq!(parsed(&line), Err(refused.to_owned()), "{dumps:?}");
        }
        for missing in [
            &["--extensions-off"][..],
            &["--generation"],
            &["--generation", ""],
            &["--generation", "0"],
            &["--generation", "1.2"],
        ] {
            let line: Vec<&str> = ["--guardian", "1"].iter().chain(missing).copied().collect();
            let refused = Err("its guardian gave it no --generation".to_owned());
            assert_eq!(parsed(&line), refused, "{missing:?}");
        }
        assert_eq!(
            parsed(&["--generation", "3"]),
            Err("it runs only under its guardian: run verbatim-guardian.exe".to_owned())
        );
    }
}
