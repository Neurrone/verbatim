//! Verbatim in a test's own folder, for a test whose guardian must
//! not be the build's own or must lack a program beside it. Each file is a hard
//! link to the build's. Windows holds the first start of a new program file for
//! 0.2 to 0.7 seconds by its size, twice that on a busy machine, which for the
//! six programs took 2.6 to 5 of a test's 9 seconds; a new link to a file
//! started before starts at once (Claude, 2026-12-28). Every copy with
//! a Core has the synthesizer host, eSpeak NG's data and the built-in modules
//! beside it, as an installed Verbatim has, so eSpeak NG speaks, and nothing is
//! said to be missing; it has no sounds, so each is spoken by its words. The one
//! a test starts unless it makes its own ([`guardian`]) has the sounds, and the
//! tests' rules for the shipped ones.
//!
//! Only a test on a desktop of its own runs a copy ([`copy_into`] holds it to
//! that). Of a program whose window is on the desktop that is shown, Explorer
//! opens the file, and at times had it still a few milliseconds after the
//! program's exit. The copy could then not be removed, 7 times of 1,000, eight at
//! once; during one of those refusals Windows named `explorer.exe` as the file's
//! user. No event tells when Explorer is done
//! (Claude, 2026-12-24).

use std::path::{Path, PathBuf};

use verbatim_process::guardian::job::{Child, ProcessHandle, children};

use super::{GUARDIAN, Guardian, Names, core};

const SYNTH_HOST: &str = "verbatim-synth-host.exe";

/// eSpeak NG's data, which the host's build puts beside it.
const ESPEAK_DATA: &str = "espeak-ng-data";

/// The built-in modules, which Core's build puts beside it.
const EXTENSIONS: &str = "extensions";

/// The sounds, which Core's build puts beside it.
const SOUNDS: &str = "sounds";

/// The programs beside Core that read, and the recording process.
const READERS_AND_RECORDER: [&str; 3] = [
    "verbatim-listener.exe",
    "verbatim-outpost.exe",
    "verbatim-recorder.exe",
];

/// The tests' own rules, by their modules' names: one of each kind, which a test
/// meets as it opens Verbatim's menu.
const RULES: [(&str, &str); 2] = [
    ("every-program", include_str!("rules/every-program.toml")),
    ("verbatim", include_str!("rules/verbatim.toml")),
];

/// The guardian a test starts: on a desktop of its own, one in the test's own
/// folder whose Core has [`RULES`] alone, made once for the test's launches; on
/// the desktop that is shown, the build's own, with the shipped rules.
///
/// Core saves its rules in each checkpoint, and a replay from Core's start parses
/// each, so with the shipped ones a test's ring and time would have to grow with
/// every rule that ships.
pub fn guardian(names: &Names) -> PathBuf {
    let core = core();
    if super::desktop::deadline().is_none() {
        return GUARDIAN.into();
    }
    let folder = names.folder.join("verbatim");
    let guardian = folder.join(Path::new(GUARDIAN).file_name().expect("its name"));
    if guardian.exists() {
        return guardian;
    }
    std::fs::create_dir_all(&folder).expect("a folder for the copies");
    copy_core(&core, &folder);
    copy_folder(&core.with_file_name(SOUNDS), &folder.join(SOUNDS));
    for beside in READERS_AND_RECORDER {
        copy_into(&core.with_file_name(beside), &folder);
    }
    for (name, rules) in RULES {
        let module = folder.join(EXTENSIONS).join("builtin").join(name);
        std::fs::create_dir_all(&module).expect("a module's folder");
        std::fs::write(module.join("module.toml"), rules).expect("a module is written");
    }
    std::fs::write(folder.join("settings.toml"), "").expect("the settings are written");
    copy_into(Path::new(GUARDIAN), &folder)
}

/// Copies `core`, its synthesizer host and that one's data into `folder`.
fn copy_core(core: &Path, folder: &Path) {
    copy_into(core, folder);
    copy_into(&core.with_file_name(SYNTH_HOST), folder);
    copy_folder(&core.with_file_name(ESPEAK_DATA), &folder.join(ESPEAK_DATA));
}

/// Copies the guardian alone to `names`'s own folder: the copy.
pub fn copied_alone(names: &Names) -> PathBuf {
    let copies = names.copies();
    std::fs::create_dir_all(&copies).expect("a folder for the copy");
    copy_into(Path::new(GUARDIAN), &copies)
}

/// Copies the guardian, Core, its synthesizer and its modules to `names`'s own folder: the
/// guardian's copy.
pub fn copied_without_readers(names: &Names) -> PathBuf {
    let copies = names.copies();
    std::fs::create_dir_all(&copies).expect("a folder for the copies");
    let core = core();
    copy_core(&core, &copies);
    copy_folder(&core.with_file_name(EXTENSIONS), &copies.join(EXTENSIONS));
    copy_into(Path::new(GUARDIAN), &copies)
}

/// Copies the guardian, Core, its synthesizer, its readers and the recording
/// process to `names`'s own folder, beside `settings`, the settings they read
/// there: the guardian's copy.
pub fn copied(names: &Names, settings: &str) -> PathBuf {
    let guardian = copied_without_readers(names);
    for beside in READERS_AND_RECORDER {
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

/// Links the program `from` into `folder`: the copy.
fn copy_into(from: &Path, folder: &Path) -> PathBuf {
    assert!(
        super::desktop::deadline().is_some(),
        "a test that runs a copy calls `on_own_desktop!` first"
    );
    let to = folder.join(from.file_name().expect("a file's name"));
    std::fs::hard_link(from, &to).expect("a program is linked");
    to
}

/// Makes the folder `from` again at `to`, each file it holds a link.
pub fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a folder for the copies");
    for entry in std::fs::read_dir(from).expect("the folder copied is read") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("an entry's type").is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            std::fs::hard_link(entry.path(), target).expect("a file is linked");
        }
    }
}
