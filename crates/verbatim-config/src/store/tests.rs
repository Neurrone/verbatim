//! The settings file's write and the start's file work, over a scripted disk
//! and a real one.

use std::path::{Path, PathBuf};

use super::{Disk as _, Loaded, Standing, Written, first_act, save};
use crate::{ConfigStore, ScriptedDisk, Settings};

const WRITE: [&str; 4] = [
    "create settings.toml.tmp",
    "write settings.toml.tmp",
    "flush settings.toml.tmp",
    "rename settings.toml.tmp settings.toml",
];

const KEEP: &str = "rename settings.toml settings.toml.corrupted.bak";

fn root() -> &'static Path {
    Path::new("root")
}

fn file() -> PathBuf {
    root().join(ConfigStore::SETTINGS_FILE)
}

fn backup() -> PathBuf {
    root().join(ConfigStore::BACKUP_FILE)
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
        let defaults = Some(include_str!("../defaults.toml"));
        assert_eq!(disk.text(&file()).as_deref(), defaults);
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
fn a_file_held_by_another_program_is_kept_before_a_save_replaces_it() {
    use std::os::windows::fs::OpenOptionsExt as _;

    use verbatim_test_temp::TempFolder;

    use super::RealDisk;

    const GOOD: &str = "locale = \"de\"\n";
    let root = TempFolder::new("config-held");
    let file = root.join(ConfigStore::SETTINGS_FILE);
    let backup = root.join(ConfigStore::BACKUP_FILE);
    std::fs::write(&file, GOOD).unwrap();
    std::fs::write(&backup, "older").unwrap();
    let mut options = std::fs::OpenOptions::new();
    let held = options.read(true).share_mode(0).open(&file).unwrap();
    let loaded = Loaded::of(&root, std::fs::read(&file));
    assert!(
        matches!(&loaded, Loaded::Unreadable(super::LoadError::Io(path, _)) if *path == file),
        "{loaded:?}"
    );
    let (mut standing, _) = first_act(&mut RealDisk, &root, &loaded);
    let changed = Settings {
        locale: Some("fr".to_owned()),
        ..Settings::default()
    };
    let refused = standing.write(&mut RealDisk, &root, changed.clone());
    assert!(matches!(refused.came_to, Written::Unkept(_)), "{refused:?}");
    drop(held);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), GOOD);
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "older");
    let written = standing.write(&mut RealDisk, &root, changed.clone());
    assert!(
        matches!(written.came_to, Written::Whole { backup: Some(_) }),
        "{written:?}"
    );
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), GOOD);
    assert_eq!(Loaded::of(&root, std::fs::read(&file)).settings(), changed);
    assert!(root.join(ConfigStore::THEMES_DIR).is_dir());
}
