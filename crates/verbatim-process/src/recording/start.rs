//! A process's recorder, started once, before any thread but its log's
//! writer and its segment thread, over the one sink its [`Recording`]
//! chooses: its first segment and the sink over it when recorded, its
//! ring in the section it inherited when traced (`docs/design/trace.md`),
//! or none; then the header, the `process` line and the starting thread's
//! line, and the install every writer reads.

use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;

use crate::run::{ProcessRead, read_process, this_process};
use verbatim_log::{self as log, Category};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{
    Apartment, Header, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart, Windows,
};
use verbatim_recording::recorder::{self, Recorder, Sink, Store};
use verbatim_recording::ring::{SLOT_BYTES, ring};
use verbatim_recording::start::Start;
use verbatim_recording::utf16::Utf16;
use verbatim_win32::machine::windows_facts;
use verbatim_win32::segment::{self, NewSegment};

use super::args::Recording;
use super::segments::{SegmentNames, Segments};
use super::store::BlobFolder;
use super::trace::{InheritedSection, Traced};

/// The build a header names, given by the executable, whose build script
/// knows its commit.
#[derive(Clone, Copy, Debug)]
pub struct Build {
    /// The commit, `git rev-parse HEAD`.
    pub commit: &'static str,
    /// The profile.
    pub profile: Profile,
}

impl Build {
    /// The profile this crate was built with, which is the executable's.
    #[must_use]
    pub fn profile() -> Profile {
        if cfg!(debug_assertions) {
            Profile::Debug
        } else {
            Profile::Release
        }
    }
}

/// How the starting thread names itself, and what the process read at its
/// start, which its `process` line holds.
#[derive(Clone, Debug)]
pub struct Starting {
    /// Its role, as the threads tables name it.
    pub role: &'static str,
    /// Its apartment.
    pub apartment: Apartment,
    /// What the process read of its surroundings at its start, its files'
    /// bytes stored as the recorder starts.
    pub start: Start<Vec<u8>>,
}

/// Starts and installs the recorder of `id`'s log as `recording`, chosen
/// once from the process's command line, says, and hands it out. A process whose recorder cannot start runs unrecorded with
/// `Recorder::off()` installed, and logs why: as a warning, or as a defect
/// when a recording's first segment's name exists already, which only a
/// naming defect makes (limit 21).
#[must_use]
pub fn start(
    recording: Recording<InheritedSection>,
    id: LogId,
    build: Build,
    starting: Starting,
) -> &'static Recorder {
    start_keeping(recording, id, build, starting).0
}

/// Starts the recorder as [`start`] does, and hands out its own section
/// too when its ring began there, for the dumps of a process that copies
/// its own section: Core's shell.
#[must_use]
pub fn start_keeping(
    recording: Recording<InheritedSection>,
    id: LogId,
    build: Build,
    starting: Starting,
) -> (&'static Recorder, Option<Traced>) {
    match recording {
        Recording::Recorded { folder } => (start_recorded(&folder, id, build, starting), None),
        Recording::Traced { section } => start_traced(section, id, build, starting),
        Recording::Off => (install_off(), None),
    }
}

/// Starts the recorder over the ring in `section`, which this process
/// inherited. Its view is the ring's for the process's life; the section
/// is handed out for the process's dumps.
fn start_traced(
    section: InheritedSection,
    id: LogId,
    build: Build,
    starting: Starting,
) -> (&'static Recorder, Option<Traced>) {
    let begun = section
        .take()
        .and_then(|section| Ok((section.map()?, section)))
        .map_err(|error| format!("its trace's section could not be mapped: {error}"))
        .and_then(|(view, section)| Ok((ring(view, SLOT_BYTES)?, section)));
    match begun {
        Ok(((sink, store), section)) => {
            let recorder = begin(Box::new(sink), Box::new(store), id, build, starting);
            let own = recorder.id().is_some().then(|| Traced::new(id, section));
            (recorder, own)
        }
        Err(why) => (unrecorded(&why), None),
    }
}

/// Creates the first segment of `id`'s log in `folder`, then starts and
/// installs the recorder over it.
fn start_recorded(folder: &Path, id: LogId, build: Build, starting: Starting) -> &'static Recorder {
    let names = SegmentNames {
        folder: folder.to_owned(),
        id,
    };
    let path = names.path(std::num::NonZeroU32::MIN);
    match segment::create_new(&path) {
        Ok(first) => start_over(first, names, build, starting),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            log::defect!(
                Category::Recording,
                path = %path.display(),
                "this process's first segment exists already; it runs unrecorded"
            );
            install_off()
        }
        Err(error) => {
            log::warning!(Category::Recording, path = %path.display(), %error,
                "this process's first segment could not be created; it runs unrecorded");
            install_off()
        }
    }
}

/// Starts and installs the recorder over `first`, the log's first segment,
/// created already: the guardian's take, and hands it out. On a failure
/// `first` is deleted, `Recorder::off()` is installed and why is logged at
/// warn.
#[must_use]
pub fn start_over(
    first: NewSegment,
    names: SegmentNames,
    build: Build,
    starting: Starting,
) -> &'static Recorder {
    let id = names.id;
    let store = BlobFolder::new(names.folder.join(verbatim_recording::load::BLOBS));
    let Starting {
        role,
        apartment,
        start,
    } = starting;
    let begun = header(build).and_then(|header| Ok((header, process_start(start)?)));
    let (header, process) = match begun {
        Ok(begun) => begun,
        Err(why) => {
            if let Err(error) = first.delete() {
                log::warning!(
                    Category::Recording,
                    %error, "an unused first segment could not be deleted"
                );
            }
            return unrecorded(&why);
        }
    };
    // `Segments::start` deletes `first` when it fails, and `Recorder::start`
    // abandons the sink, whose drop deletes it.
    let started = Segments::start(first, names)
        .map_err(|error| error.0)
        .and_then(|sink| {
            Recorder::start(
                Box::new(sink),
                Box::new(store),
                id,
                &header,
                process,
                thread_start(role, apartment),
                Box::new(crate::clock::now_us),
            )
        });
    match started {
        Ok(recording) => installed(recording),
        Err(why) => unrecorded(&why),
    }
}

/// Starts and installs the recorder over `sink` and `store`, made already:
/// a ring's.
fn begin(
    sink: Box<dyn Sink>,
    store: Box<dyn Store>,
    id: LogId,
    build: Build,
    starting: Starting,
) -> &'static Recorder {
    let Starting {
        role,
        apartment,
        start,
    } = starting;
    let started = header(build)
        .and_then(|header| Ok((header, process_start(start)?)))
        .and_then(|(header, process)| {
            Recorder::start(
                sink,
                store,
                id,
                &header,
                process,
                thread_start(role, apartment),
                Box::new(crate::clock::now_us),
            )
        });
    match started {
        Ok(recording) => installed(recording),
        Err(why) => unrecorded(&why),
    }
}

/// The starting thread's line.
fn thread_start(role: &str, apartment: Apartment) -> ThreadStart {
    ThreadStart {
        name: std::thread::current().name().map(str::to_owned),
        role: ThreadRole::Named(role.to_owned()),
        apartment,
    }
}

/// Logs why this process's recording cannot start, and installs
/// `Recorder::off()`.
fn unrecorded(why: &str) -> &'static Recorder {
    log::warning!(
        Category::Recording,
        why,
        "this process's recording cannot start; it runs unrecorded"
    );
    install_off()
}

/// Installs `Recorder::off()`, which every writer is handed.
fn install_off() -> &'static Recorder {
    installed(Recorder::off())
}

/// Installs `recorder`, or keeps the one installed before, a defect.
fn installed(recorder: Recorder) -> &'static Recorder {
    match recorder::install(recorder) {
        Ok(recorder) => recorder,
        Err((first, _refused)) => {
            log::defect!(
                Category::Recording,
                "a second recorder was started in one process"
            );
            first
        }
    }
}

/// The header: the build, the Windows and the run's clock.
fn header(build: Build) -> Result<Header, String> {
    let facts = windows_facts()?;
    Ok(Header {
        version: VERSION,
        commit: build.commit.to_owned(),
        profile: build.profile,
        windows: Windows {
            build: facts.build,
            revision: facts.revision,
            display_version: Utf16::new(facts.display_version),
            uia_core: Utf16::from(facts.uia_core.as_str()),
        },
        frequency: crate::clock::frequency(),
        offset: crate::clock::offset(),
        video: VideoStart::None,
    })
}

/// The `process` line: this process's id, image and creation time, and
/// what it read at its start, `start`.
fn process_start(start: Start<Vec<u8>>) -> Result<ProcessStart<Vec<u8>>, String> {
    let pid = this_process();
    let created = match read_process(pid) {
        ProcessRead::Running { created, .. } => created,
        ProcessRead::Refused | ProcessRead::Ended => {
            return Err("this process could not read itself".to_owned());
        }
        ProcessRead::Failed(error) => return Err(format!("this process's read failed: {error}")),
    };
    let image = std::env::current_exe()
        .map_err(|error| format!("this process's image could not be read: {error}"))?;
    Ok(ProcessStart {
        pid: pid.into(),
        image: Utf16::new(image.as_os_str().encode_wide().collect()),
        created,
        start,
    })
}
