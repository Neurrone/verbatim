//! A process's recorder, started once, before any thread but its log's
//! writer, over its ring in the section it inherited
//! (`books/dev/src/explanation/design/dumps.md`), or none: the header, the
//! `process` line and the starting thread's line, and the install every writer
//! reads; then, in a recorded run, the copier of that ring ([`super::copier`]).

use std::ops::Deref;
use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;
use std::sync::atomic::AtomicU64;

use verbatim_log::{self as log, Category};
use verbatim_recording::copying::LOGS;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{
    Apartment, Header, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart, Windows,
};
use verbatim_recording::recorder::{self, Recorder, Sink, Store};
use verbatim_recording::ring::{RingReader, SLOT_BYTES, ring};
use verbatim_recording::start::Start;
use verbatim_recording::utf16::Utf16;
use verbatim_win32::machine::windows_facts;
use verbatim_win32::run::{ProcessRead, read_process, this_process};
use verbatim_win32::section::View;

use super::args::Recording;
use super::copier::Copier;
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

/// What this process keeps of its own ring for its life.
#[derive(Debug)]
pub struct Own {
    /// Its section, for the dumps of a process that copies its own: Core's
    /// shell.
    pub traced: Traced,
    /// Its copier, where it records and its copying began; dropping it ends
    /// the copying.
    pub copier: Option<Copier<View>>,
}

/// Starts and installs the recorder of `id`'s log as `recording`, chosen
/// once from the process's command line, says, its copier too, and hands it
/// out with what the process keeps of its ring. A process whose recorder cannot
/// start runs unrecorded with [`install_off`]'s recorder, and logs why as a
/// warning; so does one whose copier cannot, with its trace alone.
#[must_use]
pub fn start(
    recording: Recording<InheritedSection>,
    id: LogId,
    build: Build,
    starting: Starting,
) -> (&'static Recorder, Option<Own>) {
    let Recording::Traced { section, folder } = recording else {
        return (install_off(), None);
    };
    let section = match section.take() {
        Ok(section) => section,
        Err(error) => {
            let why = format!("its trace's section could not be taken: {error}");
            return (unrecorded(&why), None);
        }
    };
    let view = || {
        (section.map()).map_err(|error| format!("its trace's section could not be mapped: {error}"))
    };
    let (recorder, copier) = start_over(view, folder.as_deref(), id, build, starting);
    let own = recorder.id().is_some().then(|| Own {
        traced: Traced::new(id, section),
        copier,
    });
    (recorder, own)
}

/// Starts and installs the recorder over the ring in the memory each `view`
/// is one of, held for the process's life, and where `folder` names a
/// recording's, the copier of that ring: nothing but the start's own lines is
/// written before, so the file holds everything from the first line. A section
/// ([`start`]), or the guardian's own memory.
pub fn start_over<W>(
    view: impl Fn() -> Result<W, String>,
    folder: Option<&Path>,
    id: LogId,
    build: Build,
    starting: Starting,
) -> (&'static Recorder, Option<Copier<W>>)
where
    W: Deref<Target = [AtomicU64]> + AsRef<[AtomicU64]> + Send + Sync + 'static,
{
    let recorder = match view().and_then(|view| ring(view, SLOT_BYTES)) {
        Ok((sink, store)) => begin(Box::new(sink), Box::new(store), id, build, starting),
        Err(why) => return (unrecorded(&why), None),
    };
    let Some(folder) = folder.filter(|_| recorder.id().is_some()) else {
        return (recorder, None);
    };
    let copier = view().and_then(RingReader::of).and_then(|ring| {
        Copier::start(ring, &folder.join(LOGS), id).map_err(|error| error.to_string())
    });
    let copier = copier.map_err(|why| {
        log::warning!(
            Category::Recording,
            why,
            "this process's copier cannot start; it runs unrecorded"
        );
    });
    (recorder, copier.ok())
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
            Recorder::start_reading(
                sink,
                store,
                id,
                &header,
                process,
                thread_start(role, apartment),
                (Box::new(verbatim_win32::clock::now_us), apartment_now),
            )
        });
    match started {
        Ok(recording) => first(recorder::install(recording)),
        Err(why) => unrecorded(&why),
    }
}

/// The calling thread's apartment, for the line of one that did not say it.
fn apartment_now() -> Apartment {
    match verbatim_win32::threads::apartment() {
        None => Apartment::None,
        Some(verbatim_win32::threads::Apartment::Single) => Apartment::Sta,
        Some(verbatim_win32::threads::Apartment::Multi) => Apartment::Mta,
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
/// the recorder that writes nothing.
fn unrecorded(why: &str) -> &'static Recorder {
    log::warning!(
        Category::Recording,
        why,
        "this process's recording cannot start; it runs unrecorded"
    );
    install_off()
}

/// Installs the recorder of a process that does not record, and hands it out.
#[must_use]
pub fn install_off() -> &'static Recorder {
    first(recorder::install_off())
}

/// The recorder just installed, or the one installed before, a defect.
fn first(installed: Result<&'static Recorder, &'static Recorder>) -> &'static Recorder {
    match installed {
        Ok(recorder) => recorder,
        Err(first) => {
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
        frequency: verbatim_win32::clock::frequency(),
        offset: verbatim_win32::clock::offset(),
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
