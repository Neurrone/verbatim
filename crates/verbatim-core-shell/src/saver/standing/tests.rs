//! The settings file's write and the start's file work, over a scripted disk
//! and a real one.

use std::path::{Path, PathBuf};

use verbatim_core_live::settings_disk;
use verbatim_recording::recorder::unrecorded;
use verbatim_recording::replacing::Disk as _;
use verbatim_settings::dialog::{SaveFailure, SaveOutcome};
use verbatim_settings::{LoadError, Loaded, SETTINGS_FILE, Settings};
use verbatim_themes::THEMES_DIR;

use super::super::scripted::ScriptedDisk;
use super::{BACKUP_FILE, Standing, Written, first_act, save};

const WRITE: [&str; 4] = [
    "create settings.toml.tmp",
    "write settings.toml.tmp",
    "flush settings.toml.tmp",
    "rename settings.toml.tmp settings.toml",
];

/// The file with nothing chosen.
fn defaults() -> String {
    Settings::default().to_toml().unwrap()
}

const KEEP: &str = "rename settings.toml settings.toml.corrupted.bak";

fn root() -> &'static Path {
    Path::new("root")
}

fn file() -> PathBuf {
    root().join(SETTINGS_FILE)
}

fn backup() -> PathBuf {
    root().join(BACKUP_FILE)
}

fn bad() -> Loaded {
    let bad = Loaded::of(root(), Ok(b"not = [valid".to_vec()));
    assert!(matches!(bad, Loaded::Unreadable(_)), "{bad:?}");
    bad
}

/// The temporary file is written, then flushed, then renamed over the target;
/// a failure of any of them stops there and leaves the old file whole.
#[test]
fn a_save_flushes_the_temporary_file_before_it_replaces_the_target() {
    let target = root().join(SETTINGS_FILE);
    for (at, call) in WRITE.into_iter().enumerate() {
        let mut disk = ScriptedDisk::default();
        disk.put(&target, "old");
        disk.fail(call);
        save(&mut disk, root(), &Settings::default()).unwrap_err();
        assert_eq!(disk.calls(), WRITE[..=at]);
        assert_eq!(disk.text(&target).as_deref(), Some("old"), "{call}");
        disk.mend();
        save(&mut disk, root(), &Settings::default()).unwrap();
        assert_eq!(disk.calls()[at + 1..], WRITE);
        assert_eq!(
            disk.text(&target).as_deref(),
            Some(defaults().as_str()),
            "{call}"
        );
    }
}

/// A file of no bytes, as a program stopped by a full disk may leave, reads as
/// the defaults: nothing is written at the start, and a save replaces it.
#[test]
fn a_file_of_no_bytes_starts_with_the_defaults() {
    let loaded = Loaded::of(root(), Ok(Vec::new()));
    assert!(matches!(loaded, Loaded::File(_)), "{loaded:?}");
    assert_eq!(*loaded.begins().settings(), Settings::default());
    let mut disk = ScriptedDisk::default();
    disk.put(&file(), "");
    let (mut standing, did) = first_act(&mut disk, root(), &loaded);
    assert!(did.defaults.is_none(), "{did:?}");
    assert_eq!(disk.calls(), ["make themes"]);
    let written = standing.write(&mut disk, root(), loaded.begins().into_parts().0);
    assert!(
        matches!(written.came_to, Written::Whole { backup: None }),
        "{written:?}"
    );
    assert_eq!(disk.text(&file()).as_deref(), Some(defaults().as_str()));
}

/// On a disk that takes nothing at the start, whatever stands there and whichever
/// step of the write fails, the start goes on with the defaults, a file it could
/// not read is still there whole, and the first save once the disk takes one works
/// and keeps that file.
#[test]
fn a_start_that_can_write_nothing_runs_with_the_defaults() {
    for bad_file in [true, false] {
        for keeps in [true, false] {
            for step in WRITE {
                let at = format!("bad {bad_file}, keeps {keeps}, {step}");
                let mut disk = ScriptedDisk::default();
                let loaded = if bad_file {
                    disk.put(&file(), "bad");
                    bad()
                } else {
                    Loaded::Missing
                };
                disk.fail(step);
                disk.fail("make themes");
                if !keeps {
                    disk.fail(KEEP);
                }
                assert_eq!(*loaded.begins().settings(), Settings::default());
                let (mut standing, did) = first_act(&mut disk, root(), &loaded);
                let failed = did.defaults.map(|it| it.came_to);
                assert!(
                    !matches!(failed, None | Some(Written::Whole { .. })),
                    "{at}"
                );
                let kept = if keeps { backup() } else { file() };
                let bad_text = bad_file.then_some("bad");
                assert_eq!(disk.text(&kept).as_deref(), bad_text, "{at}");
                disk.mend();
                let written = standing.write(&mut disk, root(), Settings::default());
                assert!(matches!(written.came_to, Written::Whole { .. }), "{at}");
                assert_eq!(
                    disk.text(&file()).as_deref(),
                    Some(defaults().as_str()),
                    "{at}"
                );
                assert_eq!(disk.text(&backup()).as_deref(), bad_text, "{at}");
            }
        }
    }
}

/// A file that loaded is never touched, a missing one is written with the
/// defaults, and the themes folder is made each time.
#[test]
fn the_first_act_writes_only_a_missing_file() {
    let mut disk = ScriptedDisk::default();
    let loaded = Loaded::File(Settings::default().into());
    let (standing, did) = first_act(&mut disk, root(), &loaded);
    assert_eq!(disk.calls(), ["make themes"]);
    assert_eq!(standing, Standing::Replaceable);
    assert!(did.defaults.is_none() && did.themes.is_ok(), "{did:?}");
    let mut disk = ScriptedDisk::default();
    disk.fail("make themes");
    let (standing, did) = first_act(&mut disk, root(), &Loaded::Missing);
    assert_eq!(
        disk.calls(),
        [&[KEEP][..], &WRITE, &["make themes"]].concat()
    );
    assert_eq!(standing, Standing::Replaceable);
    let written = matches!(
        did.defaults.as_ref().map(|it| &it.came_to),
        Some(Written::Whole { backup: None })
    );
    assert!(written && did.themes.is_err(), "{did:?}");
}

/// A bad file is moved to the backup, in place of an older one, before the
/// defaults are written.
#[test]
fn a_bad_file_is_replaced_only_once_it_is_kept() {
    for older in [true, false] {
        let mut disk = ScriptedDisk::default();
        disk.put(&file(), "bad");
        if older {
            disk.put(&backup(), "older");
        }
        let ((standing, did), log) =
            verbatim_test_log::logged(|| first_act(&mut disk, root(), &bad()));
        assert_eq!(
            disk.calls(),
            [&[KEEP][..], &WRITE, &["make themes"]].concat()
        );
        let written = matches!(
            did.defaults.as_ref().map(|it| &it.came_to),
            Some(Written::Whole { backup: Some(_) })
        );
        assert!(written, "{did:?}");
        assert_eq!(standing, Standing::Replaceable);
        assert_eq!(log.len(), 1, "{log:?}");
        assert!(log[0].message.contains("is kept"), "{log:?}");
        assert_eq!(disk.text(&backup()).as_deref(), Some("bad"));
        assert_eq!(disk.text(&file()).as_deref(), Some(defaults().as_str()));
    }
}

/// While a bad file that could not be kept stands, each write tries to keep it
/// first and writes nothing where it cannot, an older backup left whole, and
/// says so once; once it is kept, a write replaces what Verbatim wrote. A bad
/// file gone meanwhile keeps no write.
#[test]
fn nothing_is_written_over_a_bad_file_that_is_not_kept() {
    for gone in [false, true] {
        let mut disk = ScriptedDisk::default();
        disk.put(&file(), "bad");
        disk.put(&backup(), "older");
        disk.fail(KEEP);
        let (mut standing, did) = first_act(&mut disk, root(), &bad());
        assert!(
            matches!(
                did.defaults.as_ref().map(|it| &it.came_to),
                Some(Written::Unkept(_))
            ),
            "{did:?}"
        );
        let (refused, log) =
            verbatim_test_log::logged(|| standing.write(&mut disk, root(), Settings::default()));
        assert!(matches!(refused.came_to, Written::Unkept(_)), "{refused:?}");
        assert_eq!(standing, Standing::Unread);
        assert_eq!(log.len(), 1, "{log:?}");
        assert_eq!(disk.calls(), [KEEP, "make themes", KEEP]);
        assert_eq!(disk.text(&file()).as_deref(), Some("bad"));
        assert_eq!(disk.text(&backup()).as_deref(), Some("older"));
        disk.mend();
        if gone {
            disk.rename(&file(), Path::new("elsewhere")).unwrap();
        }
        let written = standing.write(&mut disk, root(), Settings::default());
        assert!(
            matches!(written.came_to, Written::Whole { backup } if backup.is_some() != gone),
            "{written:?}"
        );
        assert_eq!(standing, Standing::Replaceable);
        let kept = if gone { "older" } else { "bad" };
        assert_eq!(disk.text(&backup()).as_deref(), Some(kept));
        let before = disk.calls().len();
        let _ = standing.write(&mut disk, root(), Settings::default());
        assert_eq!(disk.calls()[before..], WRITE);
    }
}

/// A file that was gone when a write looked for it, and comes back after that
/// write failed, is one Verbatim never read, so the next write keeps it: one
/// gone at the start, and one held then and moved away since.
#[test]
fn a_file_that_comes_back_after_a_failed_write_is_kept() {
    for held in [true, false] {
        let mut disk = ScriptedDisk::default();
        let loaded = if held {
            disk.put(&file(), "held");
            disk.fail(KEEP);
            bad()
        } else {
            disk.fail(WRITE[3]);
            Loaded::Missing
        };
        let (mut standing, _) = first_act(&mut disk, root(), &loaded);
        if held {
            disk.mend();
            disk.rename(&file(), Path::new("elsewhere")).unwrap();
            disk.fail(WRITE[3]);
            let failed = standing.write(&mut disk, root(), Settings::default());
            assert!(
                matches!(failed.came_to, Written::Failed { backup: None, .. }),
                "{failed:?}"
            );
        }
        disk.put(&file(), "back");
        disk.mend();
        let written = standing.write(&mut disk, root(), Settings::default());
        assert!(
            matches!(written.came_to, Written::Whole { .. }),
            "{written:?}"
        );
        assert_eq!(disk.text(&backup()).as_deref(), Some("back"), "held {held}");
    }
}

/// On the real disk: a file another program holds with no sharing is
/// unreadable, not missing, and stays where it is while it is held, with the
/// older backup, whatever is saved; once let go it takes the older backup's
/// place at the next save.
#[cfg(windows)]
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "a test reads and writes its own files"
)]
fn a_file_held_by_another_program_is_kept_before_a_save_replaces_it() {
    use std::os::windows::fs::OpenOptionsExt as _;

    use verbatim_test_temp::TempFolder;

    const GOOD: &str = "locale = \"de\"\n";
    let root = TempFolder::new("config-held");
    let file = root.join(SETTINGS_FILE);
    let backup = root.join(BACKUP_FILE);
    std::fs::write(&file, GOOD).unwrap();
    std::fs::write(&backup, "older").unwrap();
    let mut options = std::fs::OpenOptions::new();
    let held = options.read(true).share_mode(0).open(&file).unwrap();
    let loaded = Loaded::of(&root, std::fs::read(&file));
    assert!(
        matches!(&loaded, Loaded::Unreadable(LoadError::Io(path, _)) if *path == file),
        "{loaded:?}"
    );
    let mut disk = settings_disk(unrecorded());
    let (mut standing, _) = first_act(&mut disk, &root, &loaded);
    let mut changed = Settings::default();
    changed.global.locale = Some("fr".to_owned());
    let refused = standing.write(&mut disk, &root, changed.clone());
    assert!(matches!(refused.came_to, Written::Unkept(_)), "{refused:?}");
    drop(held);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), GOOD);
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "older");
    let written = standing.write(&mut disk, &root, changed.clone());
    assert!(
        matches!(written.came_to, Written::Whole { backup: Some(_) }),
        "{written:?}"
    );
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), GOOD);
    let read = Loaded::of(&root, std::fs::read(&file));
    assert_eq!(*read.begins().settings(), changed);
    assert!(root.join(THEMES_DIR).is_dir());
}

/// On the real disk: a file that a program reads and lets nobody replace refuses a
/// save and stays whole, and is written once it is let go.
#[cfg(windows)]
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "a test reads and writes its own files"
)]
fn a_file_held_open_refuses_a_save_until_it_is_let_go() {
    use std::os::windows::fs::OpenOptionsExt as _;

    use verbatim_test_temp::TempFolder;

    /// `FILE_SHARE_READ` and `FILE_SHARE_WRITE`, with no sharing of its deletion,
    /// which a rename over it needs.
    const READ_AND_WRITE: u32 = 3;
    let root = TempFolder::new("saver-held-open");
    let file = root.join(SETTINGS_FILE);
    std::fs::write(&file, "old").unwrap();
    let mut options = std::fs::OpenOptions::new();
    let held = options.read(true).share_mode(READ_AND_WRITE).open(&file);
    let mut disk = settings_disk(unrecorded());
    let mut standing = Standing::Replaceable;
    let refused = standing.write(&mut disk, &root, Settings::default());
    assert!(
        matches!(refused.came_to, Written::Failed { backup: None, .. }),
        "{refused:?}"
    );
    assert_eq!(refused.outcome(), SaveOutcome::Failed(SaveFailure::Denied));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "old");
    drop(held.unwrap());
    let written = standing.write(&mut disk, &root, Settings::default());
    assert_eq!(written.outcome(), SaveOutcome::Written);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), defaults());
}

/// Each call that the start's file work and a save make on the machine's own disk is
/// a line, with its files, how many bytes and its error.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "a test reads and writes its own files"
)]
fn each_call_on_the_disk_is_a_line() {
    use std::num::NonZeroU32;

    use verbatim_recording::ids::LogId;
    use verbatim_recording::line::Kind;
    use verbatim_recording::memory::Memory;
    use verbatim_test_temp::TempFolder;

    let root = TempFolder::new("config-lines");
    // No file can take the place of a folder.
    std::fs::create_dir(root.join(SETTINGS_FILE)).unwrap();
    std::fs::write(root.join(BACKUP_FILE), "older").unwrap();
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    let mut disk = settings_disk(memory.recorder);
    let (_, first) = first_act(&mut disk, &root, &Loaded::File(Settings::default().into()));
    first.themes.unwrap();
    save(&mut disk, &root, &Settings::default()).unwrap_err();

    let lines = memory.log().unwrap().lines;
    let typed = lines.iter().filter_map(|line| match &line.line.kind {
        Kind::Typed(typed) => Some(serde_json::to_value(typed).unwrap()),
        _ => None,
    });
    let path = |name: &str| root.join(name).to_string_lossy().into_owned();
    let (temporary, file) = (path("settings.toml.tmp"), path(SETTINGS_FILE));
    assert_eq!(
        typed.collect::<Vec<_>>(),
        [
            serde_json::json!(["outside settings make_folder", path(THEMES_DIR)]),
            serde_json::json!(["outside settings create", temporary]),
            serde_json::json!(["outside settings write", { "bytes": defaults().len() }]),
            serde_json::json!(["outside settings flush", null]),
            serde_json::json!(["outside settings rename", temporary, file]),
        ]
    );
    let answers = lines.iter().filter_map(|line| match &line.line.kind {
        Kind::Returned(returned) => Some(serde_json::to_value(&returned.answer).unwrap()),
        _ => None,
    });
    let failed = answers.map(|answer| answer["Err"]["code"].clone());
    let failed: Vec<_> = failed.collect();
    assert_eq!(failed[..4], vec![serde_json::Value::Null; 4]);
    assert!(failed[4].is_number(), "{failed:?}");
}
