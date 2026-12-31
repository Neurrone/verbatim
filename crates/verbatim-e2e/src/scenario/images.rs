//! The executables a run starts: which they are, where they are, and the stage
//! they are copied to.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use std::{fs, io};
use verbatim_log::Level;

use super::REMOTE_ENV;

#[path = "../../../../build-support/copied_folder.rs"]
mod copied_folder;

/// The executables of the reader the harness launches, [`REWRITE`].
#[derive(Debug, PartialEq, Eq)]
pub struct Images {
    /// The process the harness launches, with `settings.toml` beside it.
    pub launched: &'static str,
    /// The processes under it that it ends as it exits, each of which must
    /// exit with code 0, not abnormally, before it does; at least one must.
    children: &'static [&'static str],
    /// The processes it starts that are none of its children the harness
    /// judges, staged beside it: the rewrite's recording process, which
    /// outlives the guardian until it has finished the recording's folder.
    beside: &'static [&'static str],
    /// The process whose windows, its menu among them, are the reader's
    /// own.
    pub(super) own_windows: &'static str,
    /// Its packages, built beside [`SHARED_PACKAGES`].
    pub packages: &'static [&'static str],
    /// The level it logs at unless [`LOG_ENV`](super::LOG_ENV) says otherwise.
    pub(super) level: Level,
    /// How long a wait for its speech or its idle report may last: a bound on a
    /// hang, chosen by the reader.
    pub bound: Duration,
}

/// The rewrite's Core.
pub(super) const REWRITE_CORE: &str = "verbatim-core.exe";
/// The rewrite's listener, which Core starts.
pub(super) const REWRITE_LISTENER: &str = "verbatim-listener.exe";
/// The rewrite's outpost, one per application, which Core starts.
pub(super) const REWRITE_OUTPOST: &str = "verbatim-outpost.exe";

/// The rewrite: the guardian, which starts Core in its generation job,
/// and Core's outposts and listener, under Core. Core counts as one of the
/// guardian's children, so it must exit with code 0 before the guardian
/// does. It logs its gestures, what it speaks and its latency lines
/// (ADR 0011, "Logging and latency").
pub const REWRITE: Images = Images {
    launched: "verbatim-guardian.exe",
    children: &[REWRITE_CORE, REWRITE_OUTPOST, REWRITE_LISTENER],
    beside: &["verbatim-recorder.exe"],
    own_windows: REWRITE_CORE,
    packages: &[
        "verbatim-guardian",
        "verbatim-core-shell",
        "verbatim-reader-windows",
        "verbatim-recorder",
    ],
    level: Level::InputOutput,
    bound: crate::speech::REWRITE_BOUND,
};

impl Images {
    /// Whether `image` is one of its [`Images::children`].
    pub(super) fn is_child(&self, image: &str) -> bool {
        self.children
            .iter()
            .any(|child| image.eq_ignore_ascii_case(child))
    }

    /// Whether a crash dump named `name` is of one of its processes.
    pub(super) fn dumped(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        std::iter::once(self.launched)
            .chain(self.children.iter().copied())
            .chain([SYNTH_HOST_IMAGE])
            .any(|image| name.starts_with(image))
    }

    /// The executables a run stages side by side: its own, which find each
    /// other beside themselves, and [`SHARED_STAGED`].
    pub fn staged(&self) -> impl Iterator<Item = &'static str> {
        std::iter::once(self.launched)
            .chain(self.children.iter().copied())
            .chain(self.beside.iter().copied())
            .chain(SHARED_STAGED)
    }
}

/// The executable of Verbatim's synthesizer host, which ends with
/// Verbatim's job rather than being shut down.
pub(super) const SYNTH_HOST_IMAGE: &str = "verbatim-synth-host.exe";

/// Environment variable overriding where Verbatim's executables are: a path
/// whose folder alone is used, the file launched there being
/// [`Images::launched`]. Defaults to `target/debug` under the workspace root,
/// whose executables a runner-direct run builds itself before staging them
/// (see [`build_default_source_binaries`]). Setting this skips that build: the
/// named binaries are staged as they are.
pub const VERBATIM_EXE_ENV: &str = "VERBATIM_E2E_VERBATIM_EXE";

/// The workspace root, computed from this crate's own manifest directory
/// (`<root>/crates/verbatim-e2e`), so the default folder of the executables
/// does not depend on the caller's working directory. `pub(crate)` because
/// [`crate::artifacts::artifacts_root`] reuses it for the same reason:
/// `target/e2e-artifacts` sits next to `target/e2e-stage`, both under the
/// same workspace root.
pub(crate) fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("verbatim-e2e lives two directories under the workspace root")
        .to_path_buf()
}

/// A path in the folder of Verbatim's executables: [`VERBATIM_EXE_ENV`] when
/// set, otherwise one in `target/debug` under the workspace root. The caller
/// puts the name of the executable it launches in place of the path's own. A
/// remote run launches from the folder directly; a runner-direct run only
/// copies from it ([`stage_binaries`]).
pub(super) fn verbatim_exe_path() -> PathBuf {
    resolve_verbatim_exe_path(std::env::var(VERBATIM_EXE_ENV).ok())
}

/// The pure resolution logic behind [`verbatim_exe_path`], split out so it
/// can be unit tested without mutating the real process environment:
/// `override_path`, when given, wins outright, otherwise the default under
/// [`workspace_root`].
fn resolve_verbatim_exe_path(override_path: Option<String>) -> PathBuf {
    if let Some(path) = override_path {
        return PathBuf::from(path);
    }
    workspace_root()
        .join("target")
        .join("debug")
        .join("verbatim.exe")
}

/// The name of the file a launched Verbatim's stdout and stderr are captured
/// into, next to its executable: what the guardian writes before its
/// launch's log is made, such as why it refused to start.
pub const VERBATIM_STDERR_LOG_NAME: &str = "stderr-e2e.log";

/// The path a launched Verbatim's stdout and stderr are captured into (see
/// [`crate::agent_client::AgentClient::launch_process`]'s `stderr_to`),
/// truncated fresh on every launch so each scenario's log is its own and
/// never a stale mix of a previous run's crash: beside the executable
/// launched, alongside its `settings.toml`, on whichever machine the agent
/// runs.
pub(super) fn verbatim_stderr_log_path(exe_dir: &Path) -> io::Result<String> {
    exe_dir
        .join(VERBATIM_STDERR_LOG_NAME)
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| io::Error::other("stderr log path is not valid UTF-8"))
}

/// The folder the Verbatim launched from `run_dir` with the guardian `pid`
/// writes its logs to.
pub(super) fn launch_logs_dir(run_dir: &str, pid: u32) -> String {
    format!(r"{run_dir}\logs\{pid}")
}

/// The packages whose binaries a scenario runs beside the reader's own:
/// the synthesizer host.
pub const SHARED_PACKAGES: [&str; 1] = ["verbatim-synth-host"];

/// Builds the reader's [`Images::packages`] and [`SHARED_PACKAGES`] (debug
/// profile, the default source build [`verbatim_exe_path`] resolves to)
/// once per test process.
///
/// `cargo test -p verbatim-e2e` builds only this crate and its library
/// dependencies, never Verbatim's executables, so without this a
/// runner-direct run silently staged whatever a past build left in
/// `target/debug`. Building here is a no-op when nothing changed.
/// Its output goes straight to the terminal. The outcome is remembered, so
/// each test process builds at most once.
///
/// # Errors
///
/// Returns an error if cargo cannot be launched or the build fails.
pub(super) fn build_default_source_binaries(images: &Images) -> io::Result<()> {
    static BUILT: OnceLock<Result<(), String>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let packages = images.packages.iter().chain(&SHARED_PACKAGES);
            build(packages.copied()).map_err(|error| {
                format!("{error}; set {VERBATIM_EXE_ENV} to stage an existing build instead")
            })
        })
        .clone()
        .map_err(io::Error::other)
}

/// Builds `packages` in the debug profile, in one cargo command, its output
/// going straight to the terminal.
fn build(packages: impl Iterator<Item = &'static str>) -> Result<(), String> {
    use std::os::windows::process::CommandExt as _;
    // Cargo sets CARGO for the processes it runs, tests included.
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let packages: Vec<&str> = packages.flat_map(|package| ["-p", package]).collect();
    let status = std::process::Command::new(cargo)
        .creation_flags(crate::CREATE_NO_WINDOW)
        .arg("build")
        .args(&packages)
        .current_dir(workspace_root())
        .status()
        .map_err(|error| format!("could not launch cargo build: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "cargo build {} failed ({status})",
            packages.join(" ")
        ))
    }
}

/// The program that replays a dump ([`build_dump_replay`]).
pub(super) fn dump_replay_path() -> PathBuf {
    workspace_root()
        .join("target")
        .join("debug")
        .join("verbatim-scenario-replay.exe")
}

/// Builds the program a `check dump` scenario's dump is replayed by, on this
/// machine whichever one runs Verbatim, before the run starts, so that no build
/// counts towards the replay's limit. It is built apart from the reader, whose
/// crates its dependencies build with the replay's features.
///
/// # Errors
///
/// Cargo cannot be launched or the build fails.
pub(crate) fn build_dump_replay() -> io::Result<()> {
    build(std::iter::once("verbatim-scenario-replay")).map_err(io::Error::other)
}

/// Copies the reader's images and the rest of [`Images::staged`] from
/// `source_dir` (the directory [`verbatim_exe_path`] resolved: the
/// ordinary build output, or [`VERBATIM_EXE_ENV`]'s override directory)
/// into the fixed staging directory `target/e2e-stage` under the workspace
/// root, and returns that staging directory.
///
/// Core, the readers and the recorder must come along, not just the
/// guardian: each process finds the next beside its own executable
/// (`std::env::current_exe`), so once the launched copy lives in the
/// staging directory, they must live there too.
///
/// A file already staged with matching contents is left alone rather than
/// re-copied (see [`files_match`]) — the common case in a tight edit-test
/// loop where nothing changed since the last run.
///
/// The terminal scenarios' portable Windows Terminal is unpacked there too
/// ([`crate::portable::prepare`]), downloaded only when it is
/// missing.
///
/// # Errors
///
/// Returns an error if a required source binary is missing, a copy fails,
/// or Windows Terminal cannot be downloaded or unpacked.
pub(super) fn stage_binaries(source_dir: &Path, images: &Images) -> io::Result<PathBuf> {
    let stage_dir = stage_directory();
    copy_into_stage(source_dir, &stage_dir, images)?;
    crate::portable::prepare(&crate::windows_terminal::RELEASE, &stage_dir)?;
    Ok(stage_dir)
}

/// The stage of a runner-direct run, `target/e2e-stage` under the
/// workspace root, from which Verbatim and the terminal scenarios' Windows
/// Terminal run.
#[must_use]
pub fn stage_directory() -> PathBuf {
    workspace_root().join("target").join("e2e-stage")
}

/// The executables a run needs beside the reader's own
/// ([`Images::staged`]): the reader finds the synthesizer host next to
/// itself, and a scenario reading a text box launches the Windows Forms
/// window this crate's build script compiles, from the run's directory
/// ([`ScenarioRun::run_directory`](super::ScenarioRun::run_directory)).
const SHARED_STAGED: [&str; 2] = ["verbatim-synth-host.exe", "text_box_form.exe"];

/// The directory-parameterized core of [`stage_binaries`], split out so unit
/// tests can exercise the hash-skip and missing-source-binary behavior
/// against temporary directories instead of the real workspace's
/// `target/e2e-stage` (which [`stage_binaries`] hardwires as its
/// destination).
fn copy_into_stage(source_dir: &Path, stage_dir: &Path, images: &Images) -> io::Result<()> {
    fs::create_dir_all(stage_dir)?;
    for name in images.staged() {
        let source = source_dir.join(name);
        if !source.is_file() {
            return Err(io::Error::other(format!(
                "{name} not found at {}: `cargo verbatim-build` builds the guardian, Core, the readers and the synthesizer host (or set {VERBATIM_EXE_ENV} to override its directory, or {REMOTE_ENV} if it lives on the agent's machine)",
                source.display()
            )));
        }
        let destination = stage_dir.join(name);
        if !files_match(&source, &destination)? {
            stage_copy(&source, &destination)?;
        }
    }
    for name in REQUIRED_FOLDERS {
        let source = source_dir.join(name);
        if !source.is_dir() {
            return Err(io::Error::other(format!(
                "{} not found; building verbatim-synth-host builds eSpeak NG's data, and building verbatim-core-shell copies the sounds",
                source.display()
            )));
        }
        copied_folder::make_same(&source, &stage_dir.join(name))?;
    }
    let modules = source_dir.join(EXTENSIONS);
    let staged = stage_dir.join(EXTENSIONS);
    if modules.is_dir() {
        return copied_folder::make_same(&modules, &staged);
    }
    // A build older than the built-in modules, staged to compare against, is
    // run as it was, without another build's.
    copied_folder::refuse_links(&staged)?;
    if staged.is_dir() {
        fs::remove_dir_all(&staged)?;
    }
    Ok(())
}

/// The folders a run stages, without which a build is refused.
pub const REQUIRED_FOLDERS: [&str; 2] = [ESPEAK_DATA, SOUNDS];

/// eSpeak NG's data directory, which the synthesizer host reads next to
/// itself; the eSpeak NG crate's build puts it next to the executables.
const ESPEAK_DATA: &str = "espeak-ng-data";

/// The shared sounds the default theme plays, which Verbatim reads next to
/// itself; `verbatim-core-shell`'s build puts them next to the executables. A run
/// without them would speak each sound's indication instead, so scenarios
/// asserting sounds need them staged.
const SOUNDS: &str = "sounds";

/// The built-in modules, which Core reads next to itself as it starts;
/// `verbatim-core-shell`'s build puts them there too. A build without them,
/// older than they are, is staged without them.
pub const EXTENSIONS: &str = "extensions";

/// Copies `source` to `destination` in the stage, naming both on failure,
/// as when a process still running from the stage holds `destination`.
fn stage_copy(source: &Path, destination: &Path) -> io::Result<()> {
    fs::copy(source, destination).map(|_| ()).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "could not copy {} to {}: {error}",
                source.display(),
                destination.display()
            ),
        )
    })
}

/// Whether `source` and `destination` already hold identical bytes.
/// `destination` not existing counts as "does not match" rather than an
/// error, since that is the ordinary first-run case. A plain full-content
/// comparison, not a cryptographic hash — both files are already local and
/// this only guards a same-machine copy against a `cargo build` no-op, not
/// against tampering, so simplicity wins over speed here.
fn files_match(source: &Path, destination: &Path) -> io::Result<bool> {
    if !destination.is_file() {
        return Ok(false);
    }
    Ok(fs::read(source)? == fs::read(destination)?)
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt as _;

    use super::*;
    use crate::scenario::settings::FILE_SHARE_READ;
    use crate::scenario::tests::temp_dir;

    #[test]
    fn resolve_verbatim_exe_path_honors_the_override() {
        assert_eq!(
            resolve_verbatim_exe_path(Some(r"C:\somewhere\verbatim.exe".to_owned())),
            PathBuf::from(r"C:\somewhere\verbatim.exe"),
            "the override names the source directory to stage from, not a launch path"
        );
    }

    #[test]
    fn resolve_verbatim_exe_path_defaults_under_the_workspace_root() {
        assert_eq!(
            resolve_verbatim_exe_path(None),
            workspace_root()
                .join("target")
                .join("debug")
                .join("verbatim.exe")
        );
    }

    #[test]
    fn files_match_true_for_identical_content() {
        let dir = temp_dir("files-match-identical");
        let a = dir.join("a.bin");
        let b = dir.join("b.bin");
        fs::write(&a, b"same bytes").expect("write a");
        fs::write(&b, b"same bytes").expect("write b");
        assert!(files_match(&a, &b).expect("compares"));
    }

    #[test]
    fn files_match_false_for_different_content() {
        let dir = temp_dir("files-match-different");
        let a = dir.join("a.bin");
        let b = dir.join("b.bin");
        fs::write(&a, b"one").expect("write a");
        fs::write(&b, b"two").expect("write b");
        assert!(!files_match(&a, &b).expect("compares"));
    }

    #[test]
    fn files_match_false_when_destination_missing() {
        let dir = temp_dir("files-match-missing");
        let a = dir.join("a.bin");
        fs::write(&a, b"content").expect("write a");
        let b = dir.join("missing.bin");
        assert!(!files_match(&a, &b).expect("compares"));
    }

    #[test]
    fn copy_into_stage_copies_missing_and_skips_unchanged_and_recopies_changed() {
        let source_dir = temp_dir("stage-source");
        let stage_dir = temp_dir("stage-destination");
        for name in REWRITE.staged() {
            fs::write(source_dir.join(name), name).expect("seed a staged program");
        }
        fs::create_dir_all(source_dir.join(ESPEAK_DATA).join("voices"))
            .expect("seed the eSpeak NG data directory");
        fs::write(
            source_dir.join(ESPEAK_DATA).join("voices").join("en"),
            b"voice",
        )
        .expect("seed an eSpeak NG data file");
        fs::create_dir_all(source_dir.join(SOUNDS)).expect("seed the sounds folder");
        fs::write(source_dir.join(SOUNDS).join("exit.wav"), b"sound").expect("seed a sound");

        let module = |dir: &Path, name: &str| dir.join(EXTENSIONS).join("builtin").join(name);
        fs::create_dir_all(module(&source_dir, "Word")).expect("seed a module's folder");
        fs::write(module(&source_dir, "Word").join("module.toml"), b"new").expect("seed a module");
        // One that was renamed since the last run.
        fs::create_dir_all(module(&stage_dir, "Winword")).expect("an old module's folder");
        fs::write(module(&stage_dir, "Winword").join("module.toml"), b"old").expect("its file");

        copy_into_stage(&source_dir, &stage_dir, &REWRITE).expect("first copy");
        assert_eq!(
            fs::read(module(&stage_dir, "Word").join("module.toml")).expect("the staged module"),
            b"new"
        );
        assert!(!module(&stage_dir, "Winword").exists());
        assert_eq!(
            fs::read(stage_dir.join(SOUNDS).join("exit.wav")).expect("read the staged sound"),
            b"sound"
        );
        for name in REWRITE.staged() {
            assert_eq!(
                fs::read(stage_dir.join(name)).expect("read a staged program"),
                name.as_bytes()
            );
        }
        assert_eq!(
            fs::read(stage_dir.join(ESPEAK_DATA).join("voices").join("en"))
                .expect("read the staged eSpeak NG data"),
            b"voice"
        );

        // A program of an earlier build, as long as the new one, is copied
        // over. Every other is held open, sharing reads alone, so a copy over
        // one that has not changed fails.
        fs::write(
            stage_dir.join(REWRITE.launched),
            "x".repeat(REWRITE.launched.len()),
        )
        .expect("an earlier build's program");
        let held: Vec<fs::File> = REWRITE
            .staged()
            .filter(|name| *name != REWRITE.launched)
            .map(|name| {
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ)
                    .open(stage_dir.join(name))
                    .expect("hold a staged program")
            })
            .collect();
        copy_into_stage(&source_dir, &stage_dir, &REWRITE).expect("second copy");
        drop(held);
        assert_eq!(
            fs::read(stage_dir.join(REWRITE.launched)).expect("read the staged guardian"),
            REWRITE.launched.as_bytes(),
            "a changed destination must be copied over again, not left stale"
        );
    }

    /// A build older than the built-in modules is staged as it is, and not
    /// with those of the build staged before it. Where the stage's are a link,
    /// it is refused, and what it leads to is kept.
    #[test]
    fn copy_into_stage_stages_a_build_without_modules_without_them() {
        let source_dir = temp_dir("stage-older-source");
        let stage_dir = temp_dir("stage-older-destination");
        for name in REWRITE.staged() {
            fs::write(source_dir.join(name), name).expect("seed a staged program");
        }
        for name in REQUIRED_FOLDERS {
            fs::create_dir(source_dir.join(name)).expect("seed a folder");
        }
        let staged = stage_dir.join(EXTENSIONS);
        copy_into_stage(&source_dir, &stage_dir, &REWRITE).expect("with none staged before");
        assert!(!staged.exists());

        fs::create_dir_all(staged.join("builtin").join("Word")).expect("a newer build's module");
        copy_into_stage(&source_dir, &stage_dir, &REWRITE).expect("with a newer build's");
        assert!(!staged.exists());

        let elsewhere = temp_dir("stage-older-elsewhere");
        fs::write(elsewhere.join("module.toml"), b"mine").expect("a file behind a link");
        verbatim_test_temp::junction(&staged, &elsewhere);
        let error = copy_into_stage(&source_dir, &stage_dir, &REWRITE).expect_err("a link");
        assert!(error.to_string().contains("is a link"), "{error}");
        assert!(elsewhere.join("module.toml").is_file());
        fs::remove_dir(&staged).expect("remove the link");
    }

    #[test]
    fn copy_into_stage_errors_when_the_core_binary_is_missing() {
        let source_dir = temp_dir("stage-missing-source");
        let stage_dir = temp_dir("stage-missing-destination");
        // Only the guardian, not Core: the guardian starts Core from its
        // own folder, so both must be staged together.
        fs::write(source_dir.join(REWRITE.launched), b"guardian").expect("seed the guardian");

        let error = copy_into_stage(&source_dir, &stage_dir, &REWRITE)
            .expect_err("a missing Core must be an error, not a silent skip");
        assert!(error.to_string().contains(REWRITE_CORE));
    }
}
