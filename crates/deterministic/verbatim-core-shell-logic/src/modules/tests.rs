//! The built-in modules read from a scripted disk, and what ships.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::path::{Path, PathBuf};

use verbatim_core::{BuiltInModules, ReadModule};
use verbatim_extension_rules::{Action, Fact, Judges, Moment, Supported};
use verbatim_recording::files::Disk;
use verbatim_windows_calls::api::{
    EntryKind, FilesApi, FilesObjects, FolderEntry, FolderRead, Misses,
};
use verbatim_windows_calls::start::FileRead;
use verbatim_windows_calls::utf16::Utf16;

use super::{Listed, LoadedModules, ModuleFile, ModuleFolder};

/// A module with no rule, which needs nothing of Core.
const GOOD: &str = "applications = [\"notepad\"]\n";

/// A disk that holds the folder of built-in modules alone.
struct Scripted {
    listing: FolderRead,
    /// By module; any other file is missing.
    files: BTreeMap<&'static str, FileRead<Vec<u8>>>,
}

impl Misses for Scripted {
    type Miss = Infallible;
}

impl FilesObjects for Scripted {
    type Blob = Vec<u8>;
}

impl FilesApi for Scripted {
    fn read(&mut self, path: &Utf16) -> Result<FileRead<Vec<u8>>, Infallible> {
        let is_of = |name: &str| *path == at(&format!("extensions/builtin/{name}/module.toml"));
        let found = self.files.iter().find(|(name, _)| is_of(name));
        Ok(found.map_or(FileRead::Code(2), |(_, read)| read.clone()))
    }

    fn list(&mut self, folder: &Utf16) -> Result<FolderRead, Infallible> {
        assert_eq!(*folder, at("extensions/builtin"));
        Ok(self.listing.clone())
    }
}

/// The path `inside` Core's own folder.
fn at(inside: &str) -> Utf16 {
    let path = inside
        .split('/')
        .fold(OWN.into(), |path: PathBuf, name| path.join(name));
    Utf16::of_path(&path).expect("text")
}

const OWN: &str = "program";

fn read(files: &mut impl FilesApi<Blob = Vec<u8>, Miss = Infallible>, own: &str) -> LoadedModules {
    let Ok(loaded) = LoadedModules::read(files, Path::new(own));
    loaded
}

/// Each module by its folder, with its refusals.
fn outcomes(loaded: &LoadedModules) -> Vec<(&str, Vec<String>)> {
    let modules = loaded.modules().expect("the folder was listed");
    let reasons = |module: &ReadModule| match module.outcome() {
        Ok(_) => Vec::new(),
        Err(refusals) => refusals.iter().map(ToString::to_string).collect(),
    };
    let each = modules.iter();
    each.map(|module| (module.folder(), reasons(module)))
        .collect()
}

/// It is written as what the disk gave, and reads back as the same.
fn reads_back(loaded: &LoadedModules) {
    let written = serde_json::to_string(loaded).expect("it is written");
    let read: LoadedModules = serde_json::from_str(&written).expect("it reads back");
    assert_eq!(&read, loaded);
}

/// A bad file, one that is not text and one that cannot be read each refuse
/// their own module alone. A file beside the folders is no module, and neither
/// is a link or a folder without a module's file, which the log says.
#[test]
fn a_module_that_cannot_be_loaded_leaves_the_others() {
    let text = |text: &str| FileRead::Blob(text.as_bytes().to_vec());
    let files = BTreeMap::from([
        ("Word", text(GOOD)),
        ("Excel", text("applications = 3\nother = 1\n")),
        ("Latin", FileRead::Blob(b"# caf\xe9\n".to_vec())),
        ("Locked", FileRead::Code(5)),
        ("Notepad", text(GOOD)),
        // Listed as a link and as a file, so never opened.
        ("Linked", text(GOOD)),
        ("readme.md", text("applications = 3")),
    ]);
    let kinds = files.keys().map(|name| match *name {
        "Linked" => (*name, EntryKind::Other),
        "readme.md" => (*name, EntryKind::File),
        _ => (*name, EntryKind::Folder),
    });
    let kinds = kinds.chain([("Empty", EntryKind::Folder)]);
    let entries = kinds.map(|(name, kind)| FolderEntry {
        name: name.into(),
        kind,
    });
    let listing = FolderRead::Entries(entries.collect());
    let (loaded, log) = verbatim_test_log::logged(|| read(&mut Scripted { listing, files }, OWN));
    let log: Vec<_> = log.iter().map(|line| format!("{line:?}")).collect();
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(
        log[0].contains("Linked") && log[0].contains("a link"),
        "{log:?}"
    );
    assert!(log[1].contains("Empty"), "{log:?}");
    let denied = std::io::Error::from_raw_os_error(5);
    assert_eq!(
        outcomes(&loaded),
        [
            (
                "Excel",
                vec![
                    "other: is not a key of `module.toml`".to_owned(),
                    "applications: must be \"any\" or a list of one or more program names"
                        .to_owned()
                ]
            ),
            ("Latin", vec!["the file is not UTF-8 text".to_owned()]),
            (
                "Locked",
                vec![format!("the file could not be read: {denied}")]
            ),
            ("Notepad", vec![]),
            ("Word", vec![]),
        ]
    );
    reads_back(&loaded);
    let ((), log) = verbatim_test_log::logged(|| loaded.log());
    // One line a reason, and the count.
    assert_eq!(log.len(), 5, "{log:?}");
    assert!(format!("{:?}", log[0]).contains("Excel"), "{log:?}");
    let modules = loaded.modules().expect("the folder was listed").to_vec();
    assert_eq!(loaded.into_built_in(), BuiltInModules::Listed(modules));
}

/// A folder that cannot be listed is a failed read, never an empty one.
#[test]
fn a_folder_that_cannot_be_listed_is_no_empty_one() {
    let read = |listing| {
        let files = BTreeMap::new();
        read(&mut Scripted { listing, files }, OWN)
    };
    for listing in [FolderRead::Code(3), FolderRead::Text("no code".into())] {
        let loaded = read(listing);
        assert!(loaded.modules().is_none(), "{loaded:?}");
        reads_back(&loaded);
        let ((), log) = verbatim_test_log::logged(|| loaded.log());
        assert_eq!(log.len(), 1, "{log:?}");
        let BuiltInModules::Unlisted(reason) = loaded.into_built_in() else {
            panic!("the folder was not listed");
        };
        assert_ne!(reason, "");
    }
    let empty = read(FolderRead::Entries(Vec::new()));
    assert_eq!(empty.into_built_in(), BuiltInModules::none());
}

/// The folders `names`, each with a good file.
fn listed(names: &[&str]) -> LoadedModules {
    let folder = |name: &&str| ModuleFolder {
        name: Utf16::from(*name),
        file: ModuleFile::Text(GOOD.to_owned()),
    };
    let folders: Vec<_> = names.iter().map(folder).collect();
    LoadedModules::Listed(folders.into())
}

/// A folder may hold two names that differ by case alone, where it was made to
/// tell them apart. Which of them would win is nobody's to guess.
#[test]
fn names_that_differ_by_case_are_both_refused() {
    let loaded = listed(&["excel", "Word", "Excel", "bad."]);
    let twice = "another module's folder has the same name but for its case, so neither is loaded";
    assert_eq!(
        outcomes(&loaded),
        [
            ("Excel", vec![twice.to_owned()]),
            ("Word", vec![]),
            (
                "bad.",
                vec!["the folder's name cannot be a module's".to_owned()]
            ),
            ("excel", vec![twice.to_owned()]),
        ]
    );
}

/// A module with a rule that asks a fact that Core does not support is refused; the
/// same file loads once it is. The loader judges by what Core supports.
#[test]
fn a_rule_is_refused_until_core_supports_it() {
    let text = "applications = \"any\"\n[[window-rules]]\nid = \"a\"\n[window-rules.match]\n\
                window-class = \"b\"\nwindows-build.at-least = 22000\n[window-rules.action]\nread-with = \"uia\"\n";
    let folders = vec![ModuleFolder {
        name: Utf16::from("Module"),
        file: ModuleFile::Text(text.to_owned()),
    }];
    let not_yet = "is not supported by this version of Verbatim yet";
    let supporting = |facts: &[Fact]| {
        let judges = Judges {
            actions: Action::all().collect(),
            facts: facts.iter().copied().collect(),
            ..Judges::default()
        };
        let supported = Supported {
            facts_to_read_with: judges.facts.clone(),
            judged: [(Moment::BackendChosen, judges)].into(),
            ..Supported::default()
        };
        LoadedModules::Listed(Listed::parsed(folders.clone(), &supported))
    };
    let before = supporting(&[Fact::WindowClass]);
    let reason = format!("rule \"a\": match.windows-build: {not_yet}");
    assert_eq!(outcomes(&before), [("Module", vec![reason])]);
    let later = supporting(&[
        Fact::WindowClass,
        Fact::Further(verbatim_rule_types::FurtherName::WindowsBuild),
    ]);
    assert_eq!(outcomes(&later), [("Module", vec![])]);
    let good = later.modules().expect("listed")[0].outcome();
    assert_eq!(good.expect("good").module().rule_count(), 1);
    let by_core = Listed::parsed(folders.clone(), &verbatim_core::Core::supported());
    let loaded = LoadedModules::Listed(folders.into());
    assert_eq!(outcomes(&loaded), outcomes(&LoadedModules::Listed(by_core)));
}

/// The log says of each rule who judges it, when, of which events and by what, and
/// of a refusal that denies something that it also refuses where that cannot be read.
/// What the event itself answers is never unread: its ids, and of an MSAA event what
/// follows from them, which UI Automation reads.
#[test]
fn the_log_says_when_each_rule_is_judged_and_by_what() {
    let on_event = |id: &str, kind: &str, matched: &str, does: &str| {
        format!(
            "[[event-rules]]\nid = \"{id}\"\nbackend = \"msaa\"\n[event-rules.match]\n\
             kind = {kind}\n{matched}\n[event-rules.action]\nevent = \"{does}\"\n"
        )
    };
    let raw = "raw-window-class = \"Grid\"";
    let text = format!(
        "applications = \"any\"\n[[window-rules]]\nid = \"window\"\n[window-rules.match]\n\
         window-class = \"Grid\"\n[window-rules.action]\nread-with = \"uia\"\n{}{}{}{}{}{}{}{}",
        on_event(
            "early",
            "[\"show\", \"hide\"]",
            &format!("{raw}\nnot.object-id = 3"),
            "refuse"
        ),
        on_event(
            "of-core",
            "\"show\"",
            &format!("{raw}\nnot.parent-window-class = \"Bar\""),
            "refuse"
        ),
        on_event(
            "allowed",
            "\"show\"",
            &format!("{raw}\nnot.top-level-window-class = \"Top\""),
            "allow-any-source"
        ),
        on_event(
            "twice-denied",
            "\"show\"",
            &format!(
                "{raw}\nnot.any-of = [{{ window-class = \"A\" }}, {{ not.parent-window-class = \"B\" }}]"
            ),
            "refuse"
        ),
        on_event(
            "renamed",
            "\"show\"",
            "window-class = \"RichEdit20A\"",
            "refuse"
        ),
        on_event(
            "content-denied",
            "\"show\"",
            &format!("{raw}\nnot.is-window-content = true"),
            "refuse"
        ),
        on_event(
            "id-and-parent",
            "\"show\"",
            &format!(
                "{raw}\nnot.any-of = [{{ object-id = 3 }}, {{ parent-window-class = \"Bar\" }}]"
            ),
            "refuse"
        ),
        on_event(
            "content-by-uia",
            "\"tool-tip-open\"",
            &format!("{raw}\nnot.is-window-content = true"),
            "refuse"
        )
        .replace("\"msaa\"", "\"uia\""),
    );
    let entries = vec![FolderEntry {
        name: "Module".into(),
        kind: EntryKind::Folder,
    }];
    let mut disk = Scripted {
        listing: FolderRead::Entries(entries),
        files: BTreeMap::from([("Module", FileRead::Blob(text.into_bytes()))]),
    };
    let loaded = read(&mut disk, OWN);
    let ((), log) = verbatim_test_log::logged(|| loaded.log());
    let mut lines = Vec::new();
    for line in log {
        let mut fields = line.fields.iter().filter(|(name, _)| *name != "module");
        let first = fields.next().map(|(_, value)| value.replace('"', ""));
        let rest = fields.map(|(name, value)| format!("{name} {}", value.replace(['"', '\\'], "")));
        lines.push((
            first.unwrap_or_default(),
            rest.collect::<Vec<_>>().join("; "),
        ));
    }
    let core = "by Core; when as it is told of the event, before any read";
    let wanted = [
        (
            "window",
            "by Core and each reader; when as a window's backend is chosen; names \
             window-class"
                .to_owned(),
        ),
        (
            "early",
            "by the listener; when before Core is told of the event; events MSAA show, MSAA hide; \
             names object-id, raw-window-class"
                .to_owned(),
        ),
        (
            "content-denied",
            "by the listener; when before Core is told of the event; events MSAA show; names \
             is-window-content, raw-window-class"
                .to_owned(),
        ),
        (
            "of-core",
            format!("{core}; events MSAA show; names parent-window-class, raw-window-class"),
        ),
        ("of-core", "denied parent-window-class".to_owned()),
        (
            "allowed",
            format!("{core}; events MSAA show; names raw-window-class, top-level-window-class"),
        ),
        (
            "twice-denied",
            format!(
                "{core}; events MSAA show; names parent-window-class, raw-window-class, window-class"
            ),
        ),
        ("twice-denied", "denied window-class".to_owned()),
        (
            "renamed",
            format!("{core}; events MSAA show; names window-class"),
        ),
        (
            "id-and-parent",
            format!(
                "{core}; events MSAA show; names object-id, parent-window-class, raw-window-class"
            ),
        ),
        ("id-and-parent", "denied parent-window-class".to_owned()),
        (
            "content-by-uia",
            format!(
                "{core}; events UI Automation tool-tip-open; names is-window-content, \
                 raw-window-class"
            ),
        ),
        ("content-by-uia", "denied is-window-content".to_owned()),
    ];
    let wanted = wanted.map(|(rule, said)| (rule.to_owned(), said));
    let (said, rest) = lines.split_at(wanted.len().min(lines.len()));
    assert_eq!(said, wanted, "{lines:#?}");
    let [(warning, _), _count] = rest else {
        panic!("what to change, and the count: {lines:#?}");
    };
    assert!(warning.contains("RichEdit20A"), "{warning}");
}

/// Every module that ships loads by Core's own loader, with nothing its author
/// should change.
#[test]
fn every_module_that_ships_loads() {
    let repository = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
    let shipped = read(&mut Disk, repository);
    let modules = shipped.modules().expect("extensions/builtin is read");
    for read in modules {
        let (folder, outcome) = (read.folder(), read.outcome());
        let good = outcome.as_ref();
        let good = good.unwrap_or_else(|refusals| panic!("{folder}: {refusals:#?}"));
        assert_eq!(good.warnings(), [], "{folder}");
    }
    // Each folder there is one: a file by another name would load nothing.
    let folder = Path::new(repository).join("extensions/builtin");
    let Ok(FolderRead::Entries(entries)) = Disk.list(&Utf16::of_path(&folder).expect("text"))
    else {
        panic!("it is listed");
    };
    let folders = entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::Folder);
    assert_eq!(modules.len(), folders.count());
}
