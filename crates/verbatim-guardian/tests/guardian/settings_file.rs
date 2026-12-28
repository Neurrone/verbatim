//! The settings file over a real Verbatim's life, copied to a folder of the
//! test's own: with none, with one that does not parse, and with a good one
//! another program holds, what is on the disk after a clean quit, what the log
//! says, and what the recording says came of it. Each run replays whole.

use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use verbatim_config::dialog::{Notice, ToDialog};
use verbatim_recording::line::{Kind, Sent, Typed};
use verbatim_recording::load::Folder;
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{Call, MenuCall};

use super::Names;
use super::copies::copied;
use super::recorded::{ends_recorded, loaded, recording_at, replays};

const SETTINGS: &str = "settings.toml";
const BACKUP: &str = "settings.toml.corrupted.bak";

/// What a run waits for before its quit.
struct Awaits {
    /// The log's filter, which holds the line.
    filter: &'static str,
    /// What the line holds.
    line: &'static str,
}

/// Speech runs.
const SPEECH: Awaits = Awaits {
    filter: "info",
    line: "synthesizer started",
};

/// The GUI is about to show a box, which the level `input_output` tells of.
const BOX: Awaits = Awaits {
    filter: "warn,verbatim=debug",
    line: "a native message box is about to show",
};

/// What a run whose folder `prepares` left with its settings file came to, by a
/// recorded start and a clean quit.
struct Ran {
    /// The warnings of Core's that name the settings file.
    warned: Vec<String>,
    /// What the recording says of each file act of the saver's.
    acts: Vec<serde_json::Value>,
    /// What Core had its GUI tell the user of in a box of its own.
    told: Vec<Notice>,
}

/// Runs a copy of Verbatim beside the settings file at the path `prepares` is
/// given, holding what that gives until the quit is done, which comes once the log
/// has what it `awaits`. The recording must replay whole, though it runs no saver and
/// judges none of its lines.
fn ran<H>(names: &Names, awaits: &Awaits, prepares: impl FnOnce(&Path) -> H) -> Ran {
    let exe = copied(names, "");
    let file = exe.with_file_name(SETTINGS);
    let held = prepares(&file);
    let recording = recording_at(&exe, names, None, awaits.filter);
    let (folder, mut warned) = ends_recorded(names, recording, |guardian| {
        guardian.gui_up(1);
        guardian.expect_once(awaits.line);
    });
    drop(held);
    warned.retain(|line| line.contains("settings file"));
    let whole = loaded(&folder);
    let acts = acts(&whole);
    let told = told(&whole);
    replays(names, whole, &[1]);
    Ran { warned, acts, told }
}

/// What Core had its GUI tell in boxes of Core's own, by `whole`.
fn told(whole: &Folder) -> Vec<Notice> {
    let lines = whole.logs.iter().flat_map(|log| &log.lines);
    let told = lines.filter_map(|line| match &line.line.kind {
        Kind::Typed(Typed(Call::Menu(MenuCall::Tell { told, .. }))) => match &**told {
            ToDialog::Notice(notice) => Some(*notice),
            ToDialog::Show { .. } | ToDialog::Answer { .. } => None,
        },
        _ => None,
    });
    told.collect()
}

/// What each line of the saver's in `whole` holds.
fn acts(whole: &Folder) -> Vec<serde_json::Value> {
    let lines = whole.logs.iter().flat_map(|log| &log.lines);
    let acts = lines.filter_map(|line| match &line.line.kind {
        Kind::Send(Sent::Hand { route, item }) if *route == Route::SaverDid => {
            Some(serde_json::from_str(item.text()).expect("a file act"))
        }
        _ => None,
    });
    acts.collect()
}

/// The text of the file `name` beside the copy, none where there is none.
fn text(names: &Names, name: &str) -> Option<String> {
    let path: PathBuf = names.copies().join(name);
    std::fs::read_to_string(path).ok()
}

/// The defaults as the first act writes them, by a word of theirs.
fn is_defaults(text: Option<&str>) -> bool {
    text.is_some_and(|text| text.contains("log_level = \"info\"") && text.contains("[reader]"))
}

/// With no settings file, a run leaves the defaults and an empty themes folder,
/// and no backup.
#[test]
fn a_run_with_no_settings_file_leaves_the_defaults() {
    on_own_desktop!();
    let names = Names::new("settings-none");
    let ran = ran(&names, &SPEECH, |file| {
        std::fs::remove_file(file).expect("no settings file");
    });
    assert_eq!(ran.warned, Vec::<String>::new());
    assert_eq!(ran.told, []);
    let written = text(&names, SETTINGS);
    assert!(is_defaults(written.as_deref()), "{written:?}");
    assert_eq!(text(&names, BACKUP), None);
    assert!(names.copies().join("themes").is_dir());
    let [act] = ran.acts.as_slice() else {
        panic!("{:?}", ran.acts);
    };
    let came_to = &act["First"]["defaults"]["came_to"];
    assert_eq!(*came_to, serde_json::json!({"Whole": {"backup": null}}));
}

/// A settings file that does not parse is the backup after the run, and the
/// defaults stand in its place.
#[test]
fn a_run_with_a_broken_settings_file_keeps_it_as_the_backup() {
    const BROKEN: &str = "locale = [not valid\n";
    on_own_desktop!();
    let names = Names::new("settings-broken");
    let ran = ran(&names, &BOX, |file| {
        std::fs::write(file, BROKEN).expect("a broken file");
    });
    let [read, kept] = ran.warned.as_slice() else {
        panic!("{:?}", ran.warned);
    };
    assert!(read.contains("the defaults are used"), "{read}");
    assert_eq!(ran.told, [Notice::SettingsFileFailed]);
    assert!(kept.contains("is kept as its backup"), "{kept}");
    let written = text(&names, SETTINGS);
    assert!(is_defaults(written.as_deref()), "{written:?}");
    assert_eq!(text(&names, BACKUP).as_deref(), Some(BROKEN));
    let [act] = ran.acts.as_slice() else {
        panic!("{:?}", ran.acts);
    };
    let came_to = &act["First"]["defaults"]["came_to"];
    assert_eq!(*came_to, serde_json::json!({"Whole": {"backup": BACKUP}}));
}

/// A good settings file another program holds with no sharing stands as it was
/// after the run, with the older backup, and the log and the recording say why
/// nothing was written.
#[test]
fn a_run_with_a_held_settings_file_leaves_it_as_it_was() {
    const GOOD: &str = "log_level = \"info\"\n";
    on_own_desktop!();
    let names = Names::new("settings-held");
    let ran = ran(&names, &BOX, |file| {
        std::fs::write(file, GOOD).expect("a good file");
        std::fs::write(file.with_file_name(BACKUP), "older").expect("an older backup");
        let mut options = std::fs::OpenOptions::new();
        let held = options.read(true).share_mode(0).open(file);
        held.expect("the file is held")
    });
    let [read, unkept] = ran.warned.as_slice() else {
        panic!("{:?}", ran.warned);
    };
    assert!(read.contains("the defaults are used"), "{read}");
    assert_eq!(ran.told, [Notice::SettingsFileFailed]);
    assert!(unkept.contains("could not be kept"), "{unkept}");
    assert_eq!(text(&names, SETTINGS).as_deref(), Some(GOOD));
    assert_eq!(text(&names, BACKUP).as_deref(), Some("older"));
    let [act] = ran.acts.as_slice() else {
        panic!("{:?}", ran.acts);
    };
    let unkept = &act["First"]["defaults"]["came_to"]["Unkept"];
    assert!(unkept.is_string(), "{act}");
}
