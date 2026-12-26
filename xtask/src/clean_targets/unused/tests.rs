use std::cell::Cell;
use std::fs::File;
use std::time::{Duration, UNIX_EPOCH};

use verbatim_test_temp::TempFolder;

use super::*;

/// Writes `bytes` to the file at `path`, and the folders above it.
pub(super) fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("a folder")).expect("make the folder");
    fs::write(path, bytes).expect("write the file");
}

/// Sets the time of last writing of the file at `path`, in microseconds
/// since 1970.
pub(super) fn set_written(path: &Path, micros: u64) {
    File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(UNIX_EPOCH + Duration::from_micros(micros)))
        .expect("set the time");
}

/// Makes the unit `<package>/<hash>` in `debug`, its output the one file
/// `out`; returns its folder.
pub(super) fn unit(debug: &Path, package: &str, hash: &str, out: (&str, &[u8])) -> PathBuf {
    let unit = debug.join("build").join(package).join(hash);
    write(&unit.join("fingerprint").join("invoked.timestamp"), b"");
    write(&unit.join("out").join(out.0), out.1);
    unit
}

/// `value` in `base`, its digits from the front of `digits`.
fn digits(mut value: u64, base: u64) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut digits = Vec::new();
    loop {
        digits.push(DIGITS[usize::try_from(value % base).expect("a digit")]);
        value /= base;
        if value == 0 {
            break;
        }
    }
    digits.reverse();
    String::from_utf8(digits).expect("ASCII")
}

/// Makes the incremental folder of the crate `name` with the stable crate id
/// `id`, with a session that started at `time`; returns its folder.
pub(super) fn incremental(debug: &Path, name: &str, id: u64, time: u64) -> PathBuf {
    let folder = debug
        .join("incremental")
        .join(format!("{name}-{:0>13}", digits(id, 36)));
    let session = format!("s-{}-0abcdef-svh", digits(time, 36));
    write(&folder.join(session).join("query-cache.bin"), b"cache");
    folder
}

/// A library's metadata with the stable crate id `id`, as rustc lays it out.
pub(super) fn metadata(id: u64) -> Vec<u8> {
    let before = b"other crates' tables";
    let position = u64::try_from(16 + before.len()).expect("small");
    [
        b"rust\0\0\0\x0c",
        &position.to_le_bytes()[..],
        before,
        b"x86_64-pc-windows-msvc-0123456789abcdef",
        &id.to_le_bytes(),
        b"rest",
    ]
    .concat()
}

/// A symbol in the crate `name` with the stable crate id `id`.
pub(super) fn symbol(name: &str, id: u64) -> String {
    format!("_RNvCs{}_{}{name}4main\0", digits(id - 2, 62), name.len())
}

const USED: &str = "00000000000000aa";
const UNUSED: &str = "00000000000000bb";

/// A `target` with a used and an unused unit of `model`, and the incremental
/// folder of each.
struct Target {
    temp: TempFolder,
    debug: PathBuf,
    /// The program this command runs from.
    running: PathBuf,
    used: [PathBuf; 2],
    unused: [PathBuf; 2],
}

impl Target {
    fn new() -> Self {
        let temp = TempFolder::new("xtask-clean-targets-unused");
        let debug = temp.path().join("target").join("debug");
        write(&debug.join(".cargo-lock"), b"");
        let running = debug.join("xtask.exe");
        write(&running, b"running");
        let library = |hash, id| {
            [
                unit(&debug, "model", hash, ("libmodel.rmeta", &metadata(id))),
                incremental(&debug, "model", id, 1),
            ]
        };
        Self {
            used: library(USED, 7_000_000_000),
            unused: library(UNUSED, 8_000_000_000),
            temp,
            debug,
            running,
        }
    }

    fn target(&self) -> PathBuf {
        self.temp.path().join("target")
    }

    /// Cargo's answer: the used unit alone.
    fn answer(&self) -> Used {
        Used::from([(self.used[0].clone(), Some("model".to_owned()))])
    }

    fn clean(&self, dry_run: bool) -> Result<bool, String> {
        clean(
            &self.target(),
            &self.running,
            dry_run,
            |_| Ok(self.answer()),
        )
    }

    fn has(paths: &[PathBuf]) -> bool {
        paths.iter().all(|path| path.exists())
    }
}

/// The unused unit and its incremental folder go, once it is not a dry run,
/// and the used ones stay.
#[test]
fn only_what_is_unused_goes() {
    let target = Target::new();
    assert_eq!(target.clean(true), Ok(true));
    assert!(Target::has(&target.unused), "a dry run deletes nothing");
    assert_eq!(target.clean(false), Ok(true));
    assert!(target.unused.iter().all(|path| !path.exists()));
    assert!(Target::has(&target.used));
}

/// eSpeak NG's units, the running command's unit, other folders and other
/// profiles stay, though no command named them.
#[test]
fn what_is_always_kept_stays() {
    let target = Target::new();
    let debug = &target.debug;
    let release = target.target().join("release");
    write(&release.join(".cargo-lock"), b"");
    let kept = [
        unit(debug, "verbatim-synth-espeak", UNUSED, ("a.rlib", b"a")),
        unit(debug, "xtask", UNUSED, ("xtask.exe", b"running")),
        unit(&release, "model", UNUSED, ("a.rlib", b"a")),
        incremental(&release, "model", 8_000_000_000, 1),
        debug.join("examples"),
        target.target().join("wxwidgets"),
        debug.join(".cargo-lock"),
        target.running.clone(),
    ];
    fs::create_dir_all(&kept[4]).expect("make the examples' folder");
    fs::create_dir_all(&kept[5]).expect("make wxWidgets' folder");
    assert_eq!(target.clean(false), Ok(true));
    assert!(Target::has(&kept), "{kept:?}");
    assert!(target.unused.iter().all(|path| !path.exists()));
}

/// What is not named and filled as cargo and rustc do is kept and counted.
#[test]
fn what_cannot_be_told_is_kept_and_counted() {
    let target = Target::new();
    let build = target.debug.join("build");
    let odd = [
        build.join("a-file"),
        build.join("model").join("not-a-hash"),
        build.join("model").join("00000000000000cc"),
        target.debug.join("incremental").join("model-noid"),
    ];
    write(&odd[0], b"");
    for folder in &odd[1..] {
        write(&folder.join("something"), b"");
    }
    let before = written(&target.debug).expect("read the folders");
    let choice = choose(&target.debug, &target.running, &before, &target.answer());
    let mut unsure = odd.to_vec();
    unsure.sort();
    let expected = Choice {
        units: vec![target.unused[0].clone()],
        incremental: vec![target.unused[1].clone()],
        unsure,
        changed: 0,
    };
    assert_eq!(choice.expect("read the folders"), expected);
    assert_eq!(target.clean(false), Ok(true));
    assert!(Target::has(&odd));
}

/// A command that fails, or an answer that cannot be read, deletes nothing
/// and is the reason given.
#[test]
fn a_failed_command_deletes_nothing() {
    let target = Target::new();
    let failed = clean(&target.target(), &target.running, false, |_| {
        Err("cargo clippy failed".to_owned())
    });
    assert_eq!(
        failed,
        Err("nothing deleted: cargo clippy failed".to_owned())
    );
    assert!(Target::has(&target.unused));
}

/// While cargo builds in any profile, or an end-to-end run holds its lock,
/// nothing is deleted.
#[test]
fn a_held_lock_deletes_nothing() {
    let target = Target::new();
    let release = target.target().join("release").join(".cargo-lock");
    let run = target.target().join("e2e-run.lock");
    for lock in [target.debug.join(".cargo-lock"), release, run] {
        write(&lock, b"");
        let held = File::options().write(true).open(&lock).expect("open it");
        held.lock().expect("hold the lock");
        let refused = target.clean(false).expect_err("the lock is held");
        assert!(refused.contains("is held"), "{refused}");
        assert!(Target::has(&target.unused), "{} is held", lock.display());
    }
    assert_eq!(target.clean(false), Ok(true));
    assert!(target.unused.iter().all(|path| !path.exists()));
}

/// Another build can write between the asking and the locks: a folder it
/// made, and one it wrote to, are kept, and what it left alone goes.
#[test]
fn what_is_written_after_the_asking_starts_is_kept() {
    let later = 4_000_000_000_000_000;
    let target = Target::new();
    let rebuilt = unit(&target.debug, "core", UNUSED, ("a.rlib", b"a"));
    let again = incremental(&target.debug, "model", 9_000_000_000, 1);
    let new = Cell::new(Vec::new());
    let cleaned = clean(&target.target(), &target.running, false, |_| {
        new.set(vec![
            unit(&target.debug, "core", USED, ("a.rlib", b"a")),
            incremental(&target.debug, "model", 9_500_000_000, 1),
        ]);
        set_written(&rebuilt.join("out").join("a.rlib"), later);
        write(&again.join("s-later.lock"), b"");
        set_written(&again.join("s-later.lock"), later);
        Ok(target.answer())
    });
    assert_eq!(cleaned, Ok(true));
    assert!(Target::has(&new.take()), "the new folders");
    assert!(Target::has(&[rebuilt, again]), "the folders written to");
    assert!(target.unused.iter().all(|path| !path.exists()));
}

/// A `target` with a link in the place of a folder this command deletes from,
/// or of the one that holds them, is refused: nothing behind it is deleted.
#[test]
fn a_linked_folder_in_target_is_refused() {
    for linked in ["", "build", "incremental"] {
        let target = Target::new();
        // Joining nothing would end the path with a separator.
        let link = match linked {
            "" => target.debug.clone(),
            folder => target.debug.join(folder),
        };
        let elsewhere = target.temp.path().join("elsewhere");
        fs::rename(&link, &elsewhere).expect("move the folder");
        super::super::tests::junction(&link, &elsewhere);
        let refused = target.clean(false);
        assert!(Target::has(&target.unused), "behind {}", link.display());
        assert!(refused.expect_err("a link").contains("is a link"));
    }
}

/// A `target` that is a link is refused, and nothing behind it is deleted.
#[test]
fn a_linked_target_is_refused() {
    let target = Target::new();
    let link = target.temp.path().join("link");
    super::super::tests::junction(&link, &target.target());
    let refused = clean(&link, &target.running, false, |_| Ok(target.answer()));
    assert!(refused.expect_err("a link").contains("is a link"));
    assert!(Target::has(&target.unused));
}
