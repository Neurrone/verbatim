//! What a change reaches, for `cargo xtask check`: the workspace packages
//! a branch's changed files belong to or are read by, whose tests run, and
//! whether the replay is built from one of them. What only depends on them
//! is left to GitHub's run of `ci`.
//!
//! Each changed file is placed in one of four classes ([`plan`]):
//!
//! - A build setting ([`WHOLE_RUN`]) or any manifest runs the whole of
//!   `ci`, because it changes what every package is built from. Three
//!   changes are left out ([`manifests::settled`]): comments, a dependency
//!   between two members added or taken away, and what the latter does to
//!   the lock file. A member's manifest so changed is a file in its folder
//!   as below; the root's manifest and the lock file then reach nothing.
//! - A file in a member's folder that is not a document (its Rust source,
//!   build script, fixture, snapshot, recording, C++ source) reaches that
//!   member. xtask is a member like any other.
//! - A file a member reads, wherever it lies, reaches that member: see
//!   [`reads`](fn@reads).
//! - A document ([`is_document`]) no member reads reaches no package:
//!   only the repository checks, the documents' among them, run.
//!
//! Not every folder a literal names makes a reader. A folder holding whole
//! members (xtask's `"crates"`) starts a repository check's walk, and those
//! run on every change, so it makes no reader of a member's files (Claude,
//! 2026-12-24, since it had every change to a crate run xtask's tests). A
//! folder makes a reader of a document only when it lies in [`DOCUMENTS`], as
//! `docs/porting/rules` does, which the extension rules' tests walk: a
//! Markdown file beside data, as `sounds` holds, is no data. The packages
//! that the repository checks run ([`REPOSITORY_CHECKS`]) walk such folders on
//! every change, so a folder makes them readers of no document.
//!
//! A file in none of them (no member holds or reads it, and it is no
//! document) runs the whole of `ci`, so no change goes unchecked
//! ([`Whole::Unplaced`]).
//!
//! A member reads a file when its Rust code names it, or a folder holding
//! it, in a string literal: a `#[path]`, `include!`, `include_str!` or
//! `include_bytes!` literal resolved from the source file's folder, as
//! rustc resolves it, and any other literal that resolves, from the
//! member's folder (where its tests and build script run, and what
//! `CARGO_MANIFEST_DIR` names) or from the workspace root, to a file or
//! folder of the repository other than the member's own folder and the
//! folders holding it, the root among them. A path built from the root
//! names each step in a literal (`root.join("sounds")`, `"docs/parity/"`),
//! so the scan sees it; a read of a folder holding the member
//! (`join("../..")`, the scenario walk's start) is followed by the
//! literals of what it reads below it. Limit: a path that no literal of
//! the reading member names (one read from another file, or put together
//! from parts none of which resolves) is not seen, and is left to `ci`.
//! Rule (Claude, 2026-12-10), because a whole run for every file but a
//! member's Rust source made every `check` of a change with a document
//! run everything.
//!
//! A package whose code starts another package's program, which no cargo
//! edge records, declares it in its manifest, `[package.metadata.verbatim]
//! runs = ["verbatim-synth-host"]`, with the program's binary target name;
//! the program is built before the package's tests run.
//! [`undeclared_runs`](reads::undeclared_runs) holds the declarations to the code: a string
//! literal `<program>.exe` naming another package's program must be
//! declared, and every declaration must name one.
//!
//! The same check of the manifests refuses a test in a target whose
//! manifest leaves it out of the tests ([`untested`]).
//!
//! The graph is `cargo metadata`'s with all features, read by
//! [`crate::tiers::Graph`].

mod manifests;
mod reads;
mod untested;
mod workspace;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[cfg(windows)]
pub use manifests::settled;
pub use reads::check_runs;
#[cfg(windows)]
pub use reads::{reads, sources, with_folders};
use workspace::is_at_or_under;
pub use workspace::{REPLAY, Workspace};

/// The files and folders, from the workspace root, whose change reaches
/// every package: the workspace's manifest, lock file, toolchain and lint
/// and format settings, cargo's and nextest's settings, and the
/// workspace-hack crate, which every package depends on. A folder ends
/// with `/`.
pub const WHOLE_RUN: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "clippy.toml",
    ".clippy.toml",
    "crates/deterministic/clippy.toml",
    "crates/deterministic/.clippy.toml",
    "rustfmt.toml",
    ".rustfmt.toml",
    ".cargo/",
    ".config/",
    "crates/workspace-hack/",
];

/// The folders, from the workspace root, that hold documents and the
/// evidence they cite, which no package builds: the books, the agents'
/// documents and the experiments. A folder ends with `/`.
pub const DOCUMENTS: &[&str] = &["books/", "docs/", "experiments/"];

/// The packages whose code is the repository checks, which walk folders of
/// documents on every change.
const REPOSITORY_CHECKS: [&str; 2] = ["xtask", "verbatim-matrix-scan"];

/// Whether `file`, from the workspace root, is a document: a Markdown file
/// anywhere, or any file in one of [`DOCUMENTS`].
pub fn is_document(file: &str) -> bool {
    has_extension(file, &["md"]) || in_documents(file)
}

/// Whether `file` ends with one of `extensions`, in any letter case.
fn has_extension(file: &str, extensions: &[&str]) -> bool {
    let extension = Path::new(file).extension().unwrap_or_default();
    extensions
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
}

/// Whether `path`, from the workspace root, is one of [`DOCUMENTS`] or in one.
fn in_documents(path: &str) -> bool {
    DOCUMENTS
        .iter()
        .any(|folder| is_at_or_under(path, folder.trim_end_matches('/')))
}

/// Why a change runs the whole of `ci`.
#[derive(Debug, PartialEq, Eq)]
pub enum Whole {
    /// A build setting, one of [`WHOLE_RUN`] or any manifest, changed in
    /// more than [`manifests::settled`] allows.
    Setting(String),
    /// A file no member holds or reads, and that is no document, changed.
    Unplaced(String),
}

/// What `check` runs for a set of changed files.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// Everything, because of these changed files.
    Whole { because: Vec<Whole> },
    /// The repository checks, and the steps over the tested packages, none
    /// when there are none.
    Reached(Reach),
}

/// The packages a change reaches, and why.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reach {
    /// Each package holding a changed file that is not a document, with
    /// those files.
    pub changed: BTreeMap<String, Vec<String>>,
    /// Each package reading a changed file it does not hold, with those
    /// files.
    pub readers: BTreeMap<String, Vec<String>>,
    /// The changed documents, which reach a package only when one reads
    /// them.
    pub documents: Vec<String>,
    /// The root's manifest and the lock file, when [`manifests::settled`]
    /// finds no more than comments and members' edges changed in them.
    pub settled: Vec<String>,
    /// The packages in `changed` and `readers`, whose tests run.
    pub tested: BTreeSet<String>,
    /// Whether every recording is replayed: the replay program is built from
    /// a package in `changed`, or from one in `readers` whose file is no
    /// document, or itself reads a changed file.
    pub replays: bool,
}

/// A file or folder a package reads, from the workspace root, and the
/// package.
pub type Read = (String, String);

/// Whether the package of `read` reads `file` by it: it names the file, or a folder
/// that makes it a reader of what it holds (the module's docs).
fn is_read_by(workspace: &Workspace, file: &str, (path, reader): &Read) -> bool {
    let through_a_folder = if is_document(file) {
        in_documents(path) && !REPOSITORY_CHECKS.contains(&reader.as_str())
    } else {
        workspace.package_of(file).is_none() || !workspace.holds_members(path)
    };
    file == path || through_a_folder && is_at_or_under(file, path)
}

/// Whether `file` is one of [`WHOLE_RUN`].
fn is_setting(file: &str) -> bool {
    WHOLE_RUN.iter().any(|entry| match entry.strip_suffix('/') {
        Some(dir) => is_at_or_under(file, dir),
        None => file == *entry,
    })
}

/// The languages, by their files' extensions, whose programs no step runs, so that
/// a package that holds or reads one tests its text at most.
const SCRIPTS: &[&str] = &["py", "ps1", "psm1", "psd1", "sh", "cmd", "bat"];

/// The files among `changed` that no step of `check` or `ci` builds or tests: all but
/// Markdown, which the repository checks read, the workspace's build settings, and
/// what a package holds or reads. The repository checks' packages read what they
/// name themselves, and not what they only walk to. A script is always among them.
pub fn not_built(workspace: &Workspace, reads: &[Read], changed: &[String]) -> Vec<String> {
    let built = |file: &str| {
        let read = |read: &Read| {
            is_read_by(workspace, file, read)
                && (file == read.0 || !REPOSITORY_CHECKS.contains(&read.1.as_str()))
        };
        has_extension(file, &["md"])
            || is_setting(file)
            || !has_extension(file, SCRIPTS)
                && (!in_documents(file) && workspace.package_of(file).is_some()
                    || reads.iter().any(read))
    };
    let files = changed.iter().filter(|file| !built(file));
    files.cloned().collect()
}

/// The plan for `changed`, paths from the workspace root with `/` between
/// their parts, given the files and folders each package reads, `reads`,
/// and the manifests and lock file among `changed` that
/// [`manifests::settled`] found to change no build setting.
pub fn plan(
    workspace: &Workspace,
    reads: &[Read],
    changed: &[String],
    settled: &BTreeSet<String>,
) -> Plan {
    let mut because = Vec::new();
    let mut reach = Reach::default();
    for file in changed {
        // Any manifest: a member's features reach every package that
        // shares the third-party dependency they turn on, through cargo's
        // feature unification, which no edge shows.
        let manifest = file == "Cargo.toml" || file.ends_with("/Cargo.toml");
        let setting = manifest || is_setting(file);
        if setting && !settled.contains(file) {
            because.push(Whole::Setting(file.clone()));
            continue;
        }
        let document = is_document(file);
        let holder = workspace.package_of(file).filter(|_| !document);
        if let Some(package) = holder {
            reach
                .changed
                .entry(package.to_owned())
                .or_default()
                .push(file.clone());
        }
        let mut read = false;
        for by in reads {
            let (_, reader) = by;
            if is_read_by(workspace, file, by) {
                read = true;
                if holder != Some(reader.as_str()) {
                    let files = reach.readers.entry(reader.clone()).or_default();
                    if files.last() != Some(file) {
                        files.push(file.clone());
                    }
                }
            }
        }
        if document {
            reach.documents.push(file.clone());
        } else if setting && holder.is_none() {
            reach.settled.push(file.clone());
        } else if holder.is_none() && !read {
            because.push(Whole::Unplaced(file.clone()));
        }
    }
    if !because.is_empty() {
        return Plan::Whole { because };
    }
    reach.tested = reach
        .changed
        .keys()
        .chain(reach.readers.keys())
        .cloned()
        .collect();
    reach.replays = reach
        .changed
        .keys()
        .any(|package| workspace.replayed.contains(package))
        || reach.readers.iter().any(|(package, files)| {
            package == REPLAY
                || workspace.replayed.contains(package)
                    && files.iter().any(|file| !is_document(file))
        });
    Plan::Reached(reach)
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    /// A small workspace's metadata: `model`; `core` on it; `app` on
    /// `core`, with a program; `tool` with a development edge to `core`;
    /// `leaf` and `gen` on nothing; `mock`, a program alone; `matrix`,
    /// which runs `mock` and depends on nothing; `xtask`, in the root's
    /// `xtask` folder, a program on `model`; the replay program on `core`,
    /// with a build edge to `gen` and a development edge to `leaf`; and a third-party `serde` that
    /// `model` uses.
    fn fixture() -> Value {
        let id = |name: &str| format!("path+file:///w/crates/{name}#0.1.0");
        let member = |name: &str, targets: &[(&str, &str)], runs: Option<&[&str]>| {
            let mut package = serde_json::json!({
                "id": id(name),
                "name": name,
                "manifest_path": if name == "xtask" {
                    "C:\\w\\xtask\\Cargo.toml".to_owned()
                } else {
                    format!("C:\\w\\crates\\{name}\\Cargo.toml")
                },
                "targets": targets.iter().map(|(kind, target)| serde_json::json!({"kind": [kind], "name": target})).collect::<Vec<_>>(),
                "metadata": null,
            });
            if let Some(runs) = runs {
                package["metadata"] = serde_json::json!({"verbatim": {"runs": runs}});
            }
            package
        };
        let dep = |name: &str, kind: Option<&str>| serde_json::json!({"pkg": id(name), "dep_kinds": [{"kind": kind, "target": null}]});
        let members = [
            "model", "core", "app", "tool", "leaf", "gen", "mock", "matrix", "xtask", REPLAY,
        ]
        .map(id);
        serde_json::json!({
            "workspace_root": "C:\\w",
            "workspace_members": members,
            "packages": [
                member("model", &[("lib", "model")], None),
                member("core", &[("lib", "core"), ("test", "t")], None),
                member("app", &[("bin", "app")], None),
                member("tool", &[("bin", "tool")], None),
                member("leaf", &[("lib", "leaf")], None),
                member("gen", &[("lib", "gen")], None),
                member("mock", &[("bin", "mockapp")], None),
                member("matrix", &[("lib", "matrix")], Some(&["mockapp"])),
                member("xtask", &[("bin", "xtask")], None),
                member(REPLAY, &[("bin", REPLAY)], None),
                {"id": "registry#serde@1", "name": "serde", "manifest_path": "C:\\cargo\\serde\\Cargo.toml", "targets": []},
            ],
            "resolve": {"nodes": [
                {"id": id("model"), "deps": [{"pkg": "registry#serde@1", "dep_kinds": [{"kind": null}]}]},
                {"id": id("core"), "deps": [dep("model", None)]},
                {"id": id("app"), "deps": [dep("core", None)]},
                {"id": id("tool"), "deps": [dep("core", Some("dev"))]},
                {"id": id("leaf"), "deps": []},
                {"id": id("gen"), "deps": []},
                {"id": id("mock"), "deps": []},
                {"id": id("matrix"), "deps": []},
                {"id": id("xtask"), "deps": [dep("model", None)]},
                {"id": id(REPLAY), "deps": [dep("core", None), dep("gen", Some("build")), dep("leaf", Some("dev"))]},
                {"id": "registry#serde@1", "deps": []},
            ]},
        })
    }

    pub(super) fn workspace() -> Workspace {
        Workspace::from_metadata(&fixture()).expect("the fixture is metadata")
    }

    pub(super) fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    pub(super) fn files(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    pub(super) fn reach(workspace: &Workspace, reads: &[Read], changed: &[&str]) -> Reach {
        match plan(workspace, reads, &files(changed), &BTreeSet::new()) {
            Plan::Reached(reach) => reach,
            whole @ Plan::Whole { .. } => panic!("{changed:?} ran everything: {whole:?}"),
        }
    }

    /// A change to a build setting, any manifest among them xtask's, or to
    /// a file no member holds or reads that is no document, runs
    /// everything, beside a change that alone would reach one package.
    #[test]
    fn a_build_setting_or_an_unplaced_file_runs_everything() {
        let workspace = workspace();
        for setting in [
            "Cargo.lock",
            "Cargo.toml",
            ".config/nextest.toml",
            "crates/workspace-hack/Cargo.toml",
            "crates/leaf/Cargo.toml",
            "xtask/Cargo.toml",
        ] {
            assert_eq!(
                plan(
                    &workspace,
                    &[],
                    &files(&[setting, "crates/leaf/src/lib.rs"]),
                    &BTreeSet::new()
                ),
                Plan::Whole {
                    because: vec![Whole::Setting(setting.to_owned())]
                },
                "{setting}"
            );
        }
        for unplaced in [
            "LICENSE",
            ".github/workflows/ci.yml",
            "build-support/source_commit.rs",
            "sounds/a.wav",
        ] {
            assert_eq!(
                plan(
                    &workspace,
                    &[],
                    &files(&[unplaced, "crates/leaf/src/lib.rs"]),
                    &BTreeSet::new()
                ),
                Plan::Whole {
                    because: vec![Whole::Unplaced(unplaced.to_owned())]
                },
                "{unplaced}"
            );
        }
    }

    /// A document no member reads, Markdown anywhere or any file of the
    /// books, the agents' documents or the experiments, reaches no package,
    /// nor does one that only the repository checks walk to, or Markdown beside
    /// data or members that a package reads by their folder; another package
    /// whose literal names a folder of documents reads what it holds.
    #[test]
    fn a_document_no_member_reads_reaches_no_package() {
        let read = |folder: &str, reader: &str| (folder.to_owned(), reader.to_owned());
        let mut walks: Vec<Read> = ["books", "docs", "experiments", "crates", "xtask"]
            .map(|folder| read(folder, "xtask"))
            .to_vec();
        walks.push(read("docs", "verbatim-matrix-scan"));
        walks.push(read("crates", "leaf"));
        walks.push(read("sounds", "leaf"));
        let documents = [
            "CLAUDE.md",
            "books/dev/src/reference/xtask.md",
            "books/dev/book.toml",
            "crates/core/README.md",
            "docs/parity/focus.md",
            "experiments/a-study/main.rs",
            "experiments/a-study/runs/log.txt",
            "sounds/about.md",
            "xtask/README.md",
        ];
        assert_eq!(
            reach(&workspace(), &walks, &documents),
            Reach {
                documents: files(&documents),
                ..Reach::default()
            }
        );
        walks.push(read("docs/parity", "leaf"));
        assert_eq!(
            reach(&workspace(), &walks, &documents),
            Reach {
                readers: BTreeMap::from([("leaf".to_owned(), files(&["docs/parity/focus.md"]))]),
                documents: files(&documents),
                tested: set(&["leaf"]),
                ..Reach::default()
            }
        );
    }

    /// What no step builds or tests is every file that is no Markdown, no build setting
    /// and in no package, unless a package reads it: not one whose code is the
    /// repository checks, for a folder that it walks. A script is, wherever it lies.
    #[test]
    fn a_file_that_no_step_builds_or_tests_is_told_from_one_that_is_read() {
        let read = |path: &str, reader: &str| (path.to_owned(), reader.to_owned());
        let reads = [
            read("tools", "xtask"),
            read("crates", "xtask"),
            read("LICENSE", "xtask"),
            read("docs", "verbatim-matrix-scan"),
            read("docs/rules", "leaf"),
            read("sounds", "leaf"),
        ];
        let built = [
            ".config/nextest.toml",
            "Cargo.lock",
            "LICENSE",
            "crates/leaf/Cargo.toml",
            "crates/leaf/src/window.cpp",
            "docs/rules/a.rules.toml",
            "experiments/a-study/readme.md",
            "sounds/a.wav",
            "xtask/baseline.txt",
        ];
        let not_built = [
            ".github/workflows/pages.yml",
            "crates/leaf/capture.py",
            "docs/list.tsv",
            "docs/rules/list.py",
            "experiments/a-study/main.rs",
            "experiments/a-study/runs/log.txt",
            "tools/entry",
            "uia-facts/Cargo.toml",
        ];
        let changed = files(&[&built[..], &not_built].concat());
        assert_eq!(super::not_built(&workspace(), &reads, &changed), not_built);
    }

    /// A hub's change tests the hub alone, not what depends on it, nor
    /// xtask, whose checks walk every crate; it runs the replay when the
    /// replay program is built from it, whose development edges do not
    /// count.
    #[test]
    fn a_change_tests_its_own_package_and_replays_what_the_replay_is_built_from() {
        let workspace = workspace();
        let walk = [("crates".to_owned(), "xtask".to_owned())];
        for (file, package, replays) in [
            ("crates/model/src/lib.rs", "model", true),
            ("crates/core/src/lib.rs", "core", true),
            ("crates/leaf/src/lib.rs", "leaf", false),
            ("crates/gen/src/lib.rs", "gen", true),
            ("crates/mock/src/main.rs", "mock", false),
            ("xtask/src/reach.rs", "xtask", false),
        ] {
            assert_eq!(
                reach(&workspace, &walk, &[file]),
                Reach {
                    changed: BTreeMap::from([(package.to_owned(), files(&[file]))]),
                    tested: set(&[package]),
                    replays,
                    ..Reach::default()
                }
            );
        }
    }

    /// A changed file that is only read has the replay run when the replay
    /// itself reads it, or when a package it is built from does and it is no
    /// document: a document one of their tests names changes no program.
    #[test]
    fn a_file_only_read_replays_when_the_replay_may_depend_on_it() {
        for (file, reader, replays) in [
            ("docs/parity/text.md", "core", false),
            ("docs/parity/text.md", REPLAY, true),
            ("sounds/a.wav", "core", true),
            ("sounds/a.wav", "app", false),
        ] {
            let reads = [(file.to_owned(), reader.to_owned())];
            let reach = reach(&workspace(), &reads, &[file]);
            assert_eq!(reach.changed, BTreeMap::new());
            assert_eq!(reach.tested, set(&[reader]));
            assert_eq!(reach.replays, replays, "{file} read by {reader}");
        }
    }

    /// A manifest whose change is settled is a file of its package, and the
    /// root's and the lock file reach nothing.
    #[test]
    fn a_settled_manifest_is_a_file_of_its_package() {
        let changed = files(&["Cargo.lock", "Cargo.toml", "crates/leaf/Cargo.toml"]);
        let settled = changed.iter().cloned().collect();
        assert_eq!(
            plan(&workspace(), &[], &changed, &settled),
            Plan::Reached(Reach {
                changed: BTreeMap::from([("leaf".to_owned(), files(&["crates/leaf/Cargo.toml"]))]),
                settled: files(&["Cargo.lock", "Cargo.toml"]),
                tested: set(&["leaf"]),
                ..Reach::default()
            })
        );
    }

    /// Any file in a member's folder but a document, its fixtures, worlds,
    /// scenarios, snapshots and C++ sources, reaches the member, as its
    /// Rust source does.
    #[test]
    fn a_members_file_that_is_no_document_reaches_it() {
        let changed = [
            "crates/core/build.rs",
            "crates/core/src/features/focus/scenarios/a.scenario",
            "crates/core/src/features/focus/scenarios/snapshot.txt",
            "crates/core/src/native/window.cpp",
            "crates/core/tests/worlds/a.jsonl",
        ];
        let reach = reach(&workspace(), &[], &changed);
        assert_eq!(
            reach.changed,
            BTreeMap::from([("core".to_owned(), files(&changed))])
        );
        assert_eq!(reach.tested, set(&["core"]));
    }
}
