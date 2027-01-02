//! Whether the programs the tests run are built from the sources as they are.
//! Cargo builds the guardian for these tests, and not the programs it runs,
//! so after an edit to Core alone they would run the old one.
//!
//! Cargo writes beside each program the files it is built from, `<program>.d`,
//! in which each space of a path follows a backslash. A file there that is newer
//! than the program, or gone, means that cargo would build the program again.
//! Two changes are missed: of a file edited while cargo built the program, since
//! cargo compares with the time the build began, which that list does not hold; and
//! of a manifest or a build setting, which cargo does not list.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use verbatim_test_temp::TempFolder;

use super::GUARDIAN;

/// Core's executable beside the guardian's, once the guardian and every program
/// its manifest declares that it runs are found there and up to date.
pub fn core() -> PathBuf {
    /// Worked out once in a process, which under cargo-nextest is once in a test:
    /// it takes about 50 ms, for some 900 files (Claude, 2027-01-02).
    static CHECKED: LazyLock<Result<(), String>> = LazyLock::new(|| {
        let manifest = include_str!("../../Cargo.toml");
        let runs = manifest.lines().find(|line| line.starts_with("runs = "));
        // The names are what the quotes enclose.
        let runs = runs.expect("the programs it runs").split('"');
        let programs: Vec<&str> = ["verbatim-guardian"]
            .into_iter()
            .chain(runs.skip(1).step_by(2))
            .collect();
        let folder = Path::new(GUARDIAN).parent().expect("its folder");
        up_to_date(folder, &programs)
    });
    if let Err(wrong) = &*CHECKED {
        panic!("{wrong}");
    }
    Path::new(GUARDIAN).with_file_name("verbatim-core.exe")
}

/// Checks that each of `programs` is in `folder` and up to date: the error is
/// what is wrong with the first that is not, and the command that builds all.
fn up_to_date(folder: &Path, programs: &[&str]) -> Result<(), String> {
    let mut changed = Changed::default();
    for program in programs {
        changed.check(folder, program).map_err(|wrong| {
            // The whole workspace's features are the tests' own, so the next
            // test builds none of it again.
            let bins = programs.join(" --bin ");
            format!("{program}.exe {wrong}: run `cargo build --workspace --bin {bins}` first")
        })?;
    }
    Ok(())
}

/// The latest change of each source looked at: the programs share most of theirs.
#[derive(Default)]
struct Changed(HashMap<PathBuf, Change>);

/// When a file or a folder was last changed.
#[derive(Clone)]
struct Change {
    at: SystemTime,
    path: PathBuf,
}

impl Changed {
    /// Checks one program, giving what is wrong with it.
    fn check(&mut self, folder: &Path, program: &str) -> Result<(), String> {
        let built = std::fs::metadata(folder.join(format!("{program}.exe")))
            .and_then(|program| program.modified())
            .map_err(|error| format!("cannot be read ({error})"))?;
        let list = folder.join(format!("{program}.d"));
        let unread = |why: &str| format!("cannot be checked, as {} {why}", list.display());
        let text = std::fs::read_to_string(&list)
            .map_err(|error| unread(&format!("cannot be read ({error})")))?;
        let sources = sources(&text).ok_or_else(|| unread("names no source file"))?;
        for source in sources {
            let changed = self
                .of(&source)
                .map_err(|error| format!("is out of date: {} ({error})", source.display()))?;
            if changed.at > built {
                let newer = changed.path.display();
                return Err(format!("is out of date: {newer} is newer"));
            }
        }
        Ok(())
    }

    /// The latest change of `source`, or for a folder, which a build script may
    /// name, of whatever is in it, as cargo takes it.
    fn of(&mut self, source: &Path) -> io::Result<Change> {
        if let Some(change) = self.0.get(source) {
            return Ok(change.clone());
        }
        let change = latest(&std::fs::metadata(source)?, source)?;
        self.0.insert(source.to_owned(), change.clone());
        Ok(change)
    }
}

/// The latest change of `path`, which `metadata` is of, and of all in it.
fn latest(metadata: &std::fs::Metadata, path: &Path) -> io::Result<Change> {
    let mut change = Change {
        at: metadata.modified()?,
        path: path.to_owned(),
    };
    if metadata.is_dir() {
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            let inner = latest(&entry.metadata()?, &entry.path())?;
            if inner.at > change.at {
                change = inner;
            }
        }
    }
    Ok(change)
}

/// The sources that `list`, a program's `.d` file, names; `None` where it names
/// none. The files that Git keeps of the worktree's commit are among them, since each
/// program holds the commit's name and a recording made by programs of two
/// commits is refused. Git's list of packed branches is not: a branch of
/// any other worktree changes it, and a commit here changes the others.
fn sources(list: &str) -> Option<Vec<PathBuf>> {
    let (_, sources) = list.lines().next()?.split_once(": ")?;
    let sources = sources.replace("\\ ", "\0");
    let sources: Vec<PathBuf> = sources
        .split_whitespace()
        .map(|source| PathBuf::from(source.replace('\0', " ")))
        .filter(|source| !source.ends_with(".git/packed-refs"))
        .collect();
    (!sources.is_empty()).then_some(sources)
}

/// A program older than a source of its own, one in a folder it names among them, or
/// without its list, is refused with what to run; Git's packed branches are no source.
#[test]
fn a_program_older_than_its_source_is_refused() {
    let temp = TempFolder::new("out of date");
    let write = |name: &str, minutes: u64| {
        let path = temp.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&path).unwrap();
        let hour = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(3_600);
        file.set_modified(hour + std::time::Duration::from_secs(minutes * 60))
            .unwrap();
        path.display().to_string().replace(' ', "\\ ")
    };
    let listed = |names: &[String]| {
        let program = temp.join("one.exe").display().to_string();
        std::fs::write(
            temp.join("one.d"),
            format!("{program}: {}\n", names.join(" ")),
        )
        .unwrap();
    };
    let refused = || up_to_date(&temp, &["one", "two"]).unwrap_err();
    let run = ": run `cargo build --workspace --bin one --bin two` first";

    assert!(refused().starts_with("one.exe cannot be read ("));
    write("one.exe", 10);
    let missing = refused();
    assert!(missing.contains("one.d cannot be read ("), "{missing}");
    assert!(missing.ends_with(run), "{missing}");

    let (older, newer, packed) = (
        write("a.rs", 9),
        write("b.rs", 11),
        write(".git/packed-refs", 11),
    );
    listed(std::slice::from_ref(&packed));
    assert!(
        refused().contains("one.d names no source file"),
        "{}",
        refused()
    );
    listed(&[older.clone(), packed]);
    assert_eq!(up_to_date(&temp, &["one"]), Ok(()));
    listed(&[older.clone(), newer]);
    let newer = temp.join("b.rs");
    let expected = format!("one.exe is out of date: {} is newer{run}", newer.display());
    assert_eq!(refused(), expected);

    // The folder itself is as new as this test, so it is made old.
    write("folder/inner/c.rs", 11);
    for folder in ["folder/inner", "folder"] {
        set_old(&temp.join(folder));
    }
    let folder = temp
        .join("folder")
        .display()
        .to_string()
        .replace(' ', "\\ ");
    listed(&[older, folder]);
    assert!(refused().contains("c.rs is newer"), "{}", refused());
    std::fs::remove_file(temp.join("folder/inner/c.rs")).unwrap();
    for folder in ["folder/inner", "folder"] {
        set_old(&temp.join(folder));
    }
    assert_eq!(up_to_date(&temp, &["one"]), Ok(()));
    std::fs::remove_dir_all(temp.join("folder")).unwrap();
    assert!(refused().contains("is out of date"), "{}", refused());
}

/// Gives `folder` a time before every program's.
fn set_old(folder: &Path) {
    use std::os::windows::fs::OpenOptionsExt as _;

    use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES};

    std::fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(folder)
        .and_then(|folder| folder.set_modified(SystemTime::UNIX_EPOCH))
        .unwrap();
}
