//! The settings file's write and the start's file work, over a scripted disk
//! and a real one.

use std::path::Path;

use verbatim_test_temp::TempFolder;

use super::{Loaded, RealDisk, first_act, save};
use crate::{ConfigStore, ScriptedDisk, Settings};

const WRITE: [&str; 4] = [
    "create settings.toml.tmp",
    "write settings.toml.tmp",
    "flush settings.toml.tmp",
    "rename settings.toml.tmp settings.toml",
];

fn root() -> &'static Path {
    Path::new("root")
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
    let target = root().join(ConfigStore::SETTINGS_FILE);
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
        assert_ne!(disk.text(&target).as_deref(), Some("old"));
    }
}

/// A file that loaded is never touched, a missing one is written with the
/// defaults, and the themes folder is made each time.
#[test]
fn the_first_act_writes_only_a_missing_file() {
    let mut disk = ScriptedDisk::default();
    first_act(&mut disk, root(), &Loaded::File(Settings::default()));
    assert_eq!(disk.calls(), ["make themes"]);
    let mut disk = ScriptedDisk::default();
    first_act(&mut disk, root(), &Loaded::Missing);
    assert_eq!(disk.calls(), [&WRITE[..], &["make themes"]].concat());
}

/// A bad file is kept as the backup, in place of an older one, before the
/// defaults are written, and they are not when either step of that fails; each
/// says so once.
#[test]
fn a_bad_file_is_replaced_only_once_it_is_kept() {
    const REMOVE: &str = "remove settings.toml.corrupted.bak";
    const KEEP: &str = "rename settings.toml settings.toml.corrupted.bak";
    let file = root().join(ConfigStore::SETTINGS_FILE);
    let backup = root().join(ConfigStore::BACKUP_FILE);
    for (older, fails, calls) in [
        (
            true,
            None,
            [&[REMOVE, KEEP][..], &WRITE, &["make themes"]].concat(),
        ),
        (
            false,
            None,
            [&[REMOVE, KEEP][..], &WRITE, &["make themes"]].concat(),
        ),
        (true, Some(REMOVE), vec![REMOVE, "make themes"]),
        (true, Some(KEEP), vec![REMOVE, KEEP, "make themes"]),
    ] {
        let mut disk = ScriptedDisk::default();
        disk.put(&file, "bad");
        if older {
            disk.put(&backup, "older");
        }
        if let Some(call) = fails {
            disk.fail(call);
        }
        let ((), log) = verbatim_test_log::logged(|| first_act(&mut disk, root(), &bad()));
        assert_eq!(disk.calls(), calls);
        let said = if fails.is_some() {
            "could not be kept"
        } else {
            "is kept"
        };
        assert_eq!(
            log.iter()
                .filter(|line| line.message.contains(said))
                .count(),
            1,
            "{log:?}"
        );
        if fails.is_some() {
            assert_eq!(disk.text(&file).as_deref(), Some("bad"));
        } else {
            assert_eq!(disk.text(&backup).as_deref(), Some("bad"));
            assert_eq!(
                disk.text(&file).as_deref(),
                Some(include_str!("../defaults.toml"))
            );
        }
    }
}

/// On the real disk: a file another program holds with no sharing is
/// unreadable, not missing, and stays where it is while it is held; once let
/// go it is kept as the backup.
#[test]
fn a_file_held_by_another_program_is_unreadable_and_kept_once_let_go() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let root = TempFolder::new("config-held");
    let file = root.join(ConfigStore::SETTINGS_FILE);
    std::fs::write(&file, "locale = \"de\"\n").unwrap();
    let mut options = std::fs::OpenOptions::new();
    let held = options.read(true).share_mode(0).open(&file).unwrap();
    let loaded = Loaded::of(&root, std::fs::read(&file));
    assert!(
        matches!(&loaded, Loaded::Unreadable(super::LoadError::Io(path, _)) if *path == file),
        "{loaded:?}"
    );
    first_act(&mut RealDisk, &root, &loaded);
    drop(held);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "locale = \"de\"\n");
    first_act(&mut RealDisk, &root, &loaded);
    let kept = std::fs::read_to_string(root.join(ConfigStore::BACKUP_FILE)).unwrap();
    assert_eq!(kept, "locale = \"de\"\n");
    let defaults = std::fs::read_to_string(&file).unwrap();
    assert_eq!(defaults, include_str!("../defaults.toml"));
    assert!(root.join(ConfigStore::THEMES_DIR).is_dir());
}
