//! Verbatim copied to a test's own folder, for a test whose guardian must
//! not be the build's own or must lack a program beside it. Every copy with
//! a Core has the synthesizer host and eSpeak NG's data beside it, as an
//! installed Verbatim has, so eSpeak NG speaks; it has no sounds, so each is
//! spoken by its words.
//!
//! Only a test on a desktop of its own runs a copy ([`copy_into`] holds it to
//! that). Of a program whose window is on the desktop that is shown, Explorer
//! opens the file, and at times had it still a few milliseconds after the
//! program's exit. The copy could then not be removed, 7 times of 1,000, eight at
//! once; during one of those refusals Windows named `explorer.exe` as the file's
//! user. No event tells when Explorer is done
//! (Claude, 2026-12-24).

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};

use verbatim_process::guardian::job::{Child, ProcessHandle, children};

use super::{GUARDIAN, Guardian, Names, core};

const SYNTH_HOST: &str = "verbatim-synth-host.exe";

/// eSpeak NG's data, which the host's build puts beside it.
const ESPEAK_DATA: &str = "espeak-ng-data";

/// Copies the guardian alone to `names`'s own folder: the copy.
pub fn copied_alone(names: &Names) -> PathBuf {
    let copies = names.copies();
    std::fs::create_dir_all(&copies).expect("a folder for the copy");
    copy_into(Path::new(GUARDIAN), &copies)
}

/// Copies the guardian, Core and its synthesizer to `names`'s own folder: the
/// guardian's copy.
pub fn copied_without_readers(names: &Names) -> PathBuf {
    let copies = names.copies();
    std::fs::create_dir_all(&copies).expect("a folder for the copies");
    let core = core();
    copy_into(&core, &copies);
    copy_into(&core.with_file_name(SYNTH_HOST), &copies);
    copy_folder(&core.with_file_name(ESPEAK_DATA), &copies.join(ESPEAK_DATA));
    copy_into(Path::new(GUARDIAN), &copies)
}

/// Copies the guardian, Core, its synthesizer, its readers and the recording
/// process to `names`'s own folder, beside `settings`, the settings they read
/// there: the guardian's copy.
pub fn copied(names: &Names, settings: &str) -> PathBuf {
    let guardian = copied_without_readers(names);
    for beside in [
        "verbatim-listener-rewrite.exe",
        "verbatim-outpost-rewrite.exe",
        "verbatim-recorder.exe",
    ] {
        copy_into(&core().with_file_name(beside), &names.copies());
    }
    std::fs::write(guardian.with_file_name("settings.toml"), settings)
        .expect("the settings are written");
    guardian
}

/// The host eSpeak NG speaks from in `core`, `guardian`'s, once Core's log
/// says that it started: a test that ends its Core otherwise than by a quit,
/// which waits for the host too, waits for it before its copy is removed.
pub fn synthesizer_host(guardian: &mut Guardian, core: &ProcessHandle) -> ProcessHandle {
    guardian.expect_once("synthesizer started synth=espeak");
    let started = children(core).expect("Core's processes");
    let host = started.into_iter().find_map(|child| match child {
        Child::Watched { process, .. } => {
            let image = process.image().expect("its image");
            image.ends_with(SYNTH_HOST).then_some(process)
        }
        Child::Unopened { .. } => None,
    });
    host.expect("Core's synthesizer host runs")
}

/// Copies the program `from` into `folder`: the copy.
fn copy_into(from: &Path, folder: &Path) -> PathBuf {
    assert!(
        super::desktop::deadline().is_some(),
        "a test that runs a copy calls `on_own_desktop!` first"
    );
    let to = folder.join(from.file_name().expect("a file's name"));
    std::fs::copy(from, &to).expect("a program is copied");
    to
}

/// Off a desktop of its own a copy is refused. The panic goes on only once the
/// test's folder is removed, which a panicking test keeps.
#[test]
#[should_panic(expected = "a test that runs a copy calls `on_own_desktop!` first")]
fn a_copy_off_a_desktop_of_its_own_is_refused() {
    let names = Names::new("refused-copy");
    let copied = catch_unwind(AssertUnwindSafe(|| copied_alone(&names)));
    drop(names);
    if let Err(refusal) = copied {
        resume_unwind(refusal);
    }
}

/// Copies the folder `from`, with what it holds, to `to`.
fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a folder for the copies");
    for entry in std::fs::read_dir(from).expect("the folder copied is read") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("an entry's type").is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("a file is copied");
        }
    }
}
