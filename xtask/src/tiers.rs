//! The check of the crate tiers, `cargo xtask ci`'s first step:
//! every workspace
//! member is classed in one tier, and what each tier's crates may reach
//! is read from the dependency graph, so the boundaries are facts of the
//! graph rather than conventions.
//!
//! The graph is `cargo metadata`'s, read once with no platform filter, over
//! normal and build edges, development edges left out: an edge gated on
//! `cfg(windows)` is read on every host, so the check gives the same answer
//! on Linux as on Windows.
//!
//! The rules:
//!
//! - Every crate in a folder of crates is a workspace member
//!   ([`outside_offences`]), since no other check of the workspace sees one
//!   that is not.
//! - Every workspace member is classed in exactly one of [`TIERS`]'
//!   lists, and every crate a list names is a member, because the old
//!   check's hole was a crate it did not know.
//! - A vocabulary crate reaches only vocabulary workspace crates, so the
//!   vocabulary every process speaks carries no process's behaviour.
//! - A logic crate reaches only vocabulary and logic workspace crates.
//! - Neither reaches [`WINDOWS_BINDINGS`] by any path, nor a raw Windows
//!   binding ([`is_raw_windows_binding`]) directly from a workspace crate
//!   other than [`WORKSPACE_HACK`]: third-party crates with target-gated
//!   bindings are cross-platform code.
//!
//! The graph is read with every feature on, so an optional dependency
//! behind a feature no member enables is checked too.
//! - A role's crates ([`ROLES`]) reach no other role's, the rule of
//!   one-way dependencies.
//! - A door ([`DOORS`]), the readers' binaries, Core's shell or the guardian,
//!   depends directly on no Windows-tier crate and no Windows binding but the
//!   crate it goes through, [`CORE_LIVE`], [`READER_SHELL`] or [`GUARDIAN_LIVE`], and those it names
//!   with a reason, and no other crate depends on the crate it goes through. What
//!   runs a reader's process is a door through [`READER_LIVE`], which is held to
//!   the wrappers it names, as [`GUARDIAN_LIVE`] is.
//! - A crate with a row in [`NEVER`], such as a program's, reaches none of the
//!   crates the row names, by its normal dependencies, which are those it is
//!   built from.
//!
//! It also derives the crates the determinism rule covers,
//! from the graph with
//! its development edges ([`covered`]), and holds each of their direct
//! third-party dependencies to [`DETERMINISTIC_THIRD_PARTY`].

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use self::features::test_feature_offences;

use crate::waits::CRATE_FOLDERS;

/// A workspace member's tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// The vocabulary every process speaks, which reaches only vocabulary
    /// crates and not the Windows bindings (`CLAUDE.md`, "NVDA provenance and tiers").
    Vocabulary,
    /// Core, the readers' reducers, the keyboard decision machine and the
    /// speech pipeline, which reach only vocabulary and logic crates and not
    /// the Windows bindings, so they run without Windows: the replay runs
    /// all of them but the speech pipeline.
    Logic,
    /// Windows-specific.
    Windows,
    /// The workspace's tools and test tools, which no rule constrains.
    Tool,
}

/// Every workspace member, by tier. Adding a crate means classing it here.
pub const TIERS: &[(Tier, &[&str])] = &[
    (
        Tier::Vocabulary,
        &[
            "verbatim-model",
            "verbatim-log",
            "verbatim-protocol",
            // The control protocol, whose reports Core makes.
            "verbatim-control-protocol",
            "verbatim-windows-calls",
            "verbatim-recording-line",
            // The settings file's own types, which Core holds.
            "verbatim-settings",
            "verbatim-config",
            "verbatim-i18n",
            "verbatim-audio",
            "verbatim-text",
            "verbatim-recording",
            // The sealed recording's database, which only the recording
            // process and the tools link.
            "verbatim-recording-db",
            // Original code, so an extension need not be GPL.
            "verbatim-ext-api",
            // The rules of extensions, parsed, which Core sends to the
            // readers.
            "verbatim-rule-types",
            // The protocol's derive.
            "verbatim-names-ids",
            // Every crate depends on it; its `windows-sys` is covered by
            // the exception for it.
            WORKSPACE_HACK,
        ],
    ),
    (
        Tier::Logic,
        &[
            "verbatim-core",
            "verbatim-core-shell-logic",
            // How a control is read, and how a reader's process lives.
            "verbatim-reading",
            "verbatim-reader-process",
            "verbatim-outpost-logic",
            "verbatim-listener-logic",
            // The keyboard decision machine.
            "verbatim-input",
            // The speech pipeline: queueing, presentation by the theme, and
            // the synthesizers' driver trait.
            "verbatim-speech",
            // Which piece of work runs next, for Core.
            "verbatim-jobs",
            // What Windows says of a window, for the readers and Core's
            // shell.
            "verbatim-window-facts",
            // The rules of extensions' parser, which Core reads their
            // files by.
            "verbatim-extension-rules",
            // The judging of those rules, by Core and the readers.
            "verbatim-rule-matcher",
        ],
    ),
    (
        Tier::Windows,
        &[
            // The real-API matrix's tests.
            "verbatim-api-matrix",
            "verbatim-audio-wasapi",
            "verbatim-control",
            // The rewrite's Core process: its reducer served by its shell.
            "verbatim-core-shell",
            "verbatim-ext",
            // Only tests build it: every fault point is behind `cfg(test)`.
            "verbatim-faults",
            "verbatim-gui",
            // The guardian: one Verbatim per session, Core started, judged
            // and restarted.
            "verbatim-guardian",
            // Where the guardian's calls are made and recorded, its door to
            // Windows, apart from the readers' and Core's shell's, whose code it
            // must not hold.
            "verbatim-guardian-live",
            "verbatim-ia2",
            "verbatim-input-windows",
            // Core's shell's door to Windows, a list of exports and its acts,
            // apart from the readers', whose code it must not hold.
            "verbatim-core-live",
            // The readers' calls into applications, and what runs a reader's
            // process over them, both in no role, as their binaries.
            "verbatim-reader-live",
            "verbatim-reader-shell",
            // Messages over pipes, and the one queue a thread waits on.
            "verbatim-pipes",
            // What is kept of a process to be read after its run, and the life of a
            // program Verbatim starts, in that order.
            "verbatim-process-record",
            "verbatim-process",
            // The rewrite's two reader binaries, in no role, so that it may
            // reach both roles' logic crates for their executables while
            // neither reaches it.
            "verbatim-reader-windows",
            // The recording process: a run recording's folder, its video,
            // finalizing and sealing.
            "verbatim-recorder",
            "verbatim-synth-espeak",
            "verbatim-synth-host",
            "verbatim-synth-onecore",
            "verbatim-uia",
            "verbatim-uia-rops",
            "verbatim-win32",
        ],
    ),
    (
        Tier::Tool,
        &[
            "xtask",
            "mockapp",
            "verbatim-agent",
            "verbatim-e2e",
            "verbatim-e2e-commands",
            "verbatim-event-record",
            "verbatim-inspect",
            "verbatim-matrix-scan",
            "verbatim-scenario",
            "verbatim-scenario-replay",
            "verbatim-term-sim",
            "verbatim-test-features",
            "verbatim-test-console",
            "verbatim-test-log",
            "verbatim-test-temp",
            "verbatim-trace-waits",
        ],
    ),
];

/// The roles' crates, each role's apart from every other's.
pub const ROLES: &[&[&str]] = &[&["verbatim-outpost-logic"], &["verbatim-listener-logic"]];

/// The crate that is Core's shell's only door to Windows.
pub const CORE_LIVE: &str = "verbatim-core-live";

/// The crate that runs a reader's process, which its binaries go through.
pub const READER_SHELL: &str = "verbatim-reader-shell";

/// The crate that makes every call of a reader's into an application.
pub const READER_LIVE: &str = "verbatim-reader-live";

/// The crate that is the guardian's only door to Windows, where its own calls are
/// made.
pub const GUARDIAN_LIVE: &str = "verbatim-guardian-live";

/// A crate whose calls into Windows go through one crate alone: it depends
/// directly on no Windows-tier crate and no Windows binding but that one
/// and those named, each with why.
#[derive(Clone, Copy, Debug)]
pub struct Door {
    /// The crate.
    pub name: &'static str,
    /// The crate its calls go through, or `None` for one that makes them itself
    /// by the crates it names.
    pub through: Option<&'static str>,
    /// The Windows-tier crates and bindings it may still depend on, each
    /// with its reason.
    pub named: &'static [(&'static str, &'static str)],
}

/// What a crate must never be built from, by any path of normal dependencies.
#[derive(Clone, Copy, Debug)]
pub struct Never {
    /// The crate: one that holds a program's binaries, the GUI's, which is a
    /// thread of Core's program, or a library's.
    pub of: &'static str,
    /// The crates it must not reach.
    pub reaches: &'static [&'static str],
}

/// What each crate must never reach, so that each program builds and holds only
/// what its own work needs, and each library depends only on what is below it.
pub const NEVER: &[Never] = &[
    Never {
        of: "verbatim-reader-windows",
        reaches: &[
            "verbatim-config",
            "verbatim-settings",
            "verbatim-core",
            "verbatim-speech",
            "verbatim-synth-espeak",
            "verbatim-synth-onecore",
        ],
    },
    Never {
        of: "verbatim-synth-host",
        reaches: &["verbatim-core"],
    },
    // An engine is linked into its host alone, so that its crash costs that
    // process and no other
    // (`books/dev/src/explanation/architecture.md`, D18).
    Never {
        of: "verbatim-core-shell",
        reaches: &["verbatim-synth-espeak", "verbatim-synth-onecore"],
    },
    // Core asks, and the readers alone call into applications
    // (`books/dev/src/reference/adr/0003-readers-tell-core-asks.md`).
    Never {
        of: "verbatim-core-shell",
        reaches: &[
            "verbatim-reading",
            "verbatim-reader-process",
            "verbatim-uia",
            "verbatim-uia-rops",
            "verbatim-ia2",
        ],
    },
    Never {
        of: "verbatim-guardian",
        reaches: &["verbatim-synth-espeak", "verbatim-synth-onecore"],
    },
    Never {
        of: "verbatim-recorder",
        reaches: &["verbatim-synth-espeak", "verbatim-synth-onecore"],
    },
    // The GUI meets every other reducer, the keyboard's and speech's among
    // them, in posted messages alone
    // (`books/dev/src/explanation/architecture.md`, D4).
    Never {
        of: "verbatim-gui",
        reaches: &[
            "verbatim-core",
            "verbatim-input",
            "verbatim-input-windows",
            "verbatim-speech",
        ],
    },
    // A message is bytes in its frame: what one means is its pair's to say, in the
    // protocol, and no wrapper of a Windows call names it.
    Never {
        of: "verbatim-pipes",
        reaches: &["verbatim-protocol"],
    },
    // The readers call UI Automation through its wrapper, so what the two
    // share stands below both: how a property is read in the calls' crate, and
    // what is registered in the protocol.
    Never {
        of: "verbatim-uia",
        reaches: &["verbatim-reading", "verbatim-reader-process"],
    },
    // A call into an application says nothing of the process that makes it.
    Never {
        of: READER_LIVE,
        reaches: &["verbatim-reader-process"],
    },
];

/// Each crate that a row of `never` names and its own crate reaches in `graph`,
/// with the path, and each name of a row that is no workspace member.
#[must_use]
pub fn never_offences(graph: &Graph, never: &[Never]) -> Vec<String> {
    let id = |name: &str| {
        let mut packages = graph.packages.iter();
        packages.find_map(|(id, (at, member))| (*member && at == name).then_some(id))
    };
    let mut offences = Vec::new();
    for row in never {
        for name in std::iter::once(&row.of).chain(row.reaches) {
            if id(name).is_none() {
                offences.push(format!(
                    "NEVER names {name}, which is not a workspace member"
                ));
            }
        }
        let Some(of) = id(row.of) else {
            continue;
        };
        let built_from = graph.built_from(of);
        for name in row.reaches {
            if let Some(path) = id(name).and_then(|id| built_from.get(id)) {
                offences.push(format!(
                    "{} must never reach {name}: {}",
                    row.of,
                    graph.path_names(path)
                ));
            }
        }
    }
    offences
}

/// Why a crate is still named.
const OUTSIDE: &str = "its calls are not yet behind an API";

/// A test tool that runs the calls of a crate that doors go through against real
/// applications, never a crate a process ships.
#[derive(Clone, Copy, Debug)]
pub struct Tester {
    /// The test tool.
    pub name: &'static str,
    /// The crate whose calls it runs.
    pub runs: &'static str,
}

/// The crates besides the doors that depend on a crate a door goes through.
pub const LIVE_TESTED_BY: &[Tester] = &[
    // It runs the readers' platform over Live.
    Tester {
        name: "verbatim-api-matrix",
        runs: READER_LIVE,
    },
    Tester {
        name: "verbatim-api-matrix",
        runs: READER_SHELL,
    },
    // It holds no code, and turns the crate's test feature on.
    Tester {
        name: "verbatim-test-features",
        runs: READER_LIVE,
    },
    // It sends keys by Core's shell's acts.
    Tester {
        name: "verbatim-api-matrix",
        runs: CORE_LIVE,
    },
    // It asks the guardian's instance pipe whether a Verbatim runs.
    Tester {
        name: "verbatim-e2e",
        runs: GUARDIAN_LIVE,
    },
];

/// The doors: the readers' binaries and what runs their processes, Core's shell and the
/// guardian, and the readers' calls and the guardian's. Only they,
/// and [`LIVE_TESTED_BY`], depend on the crate they go through.
pub const DOORS: &[Door] = &[
    Door {
        name: "verbatim-reader-windows",
        through: Some(READER_SHELL),
        named: &[],
    },
    Door {
        name: READER_SHELL,
        through: Some(READER_LIVE),
        named: &[
            ("verbatim-pipes", "its two pipes and its threads' queues"),
            (
                "verbatim-process",
                "the process's line and what it inherits",
            ),
            (
                "verbatim-process-record",
                "its log, its recorder and its crash handshake",
            ),
            ("verbatim-win32", "its threads' apartments, clock and waits"),
            ("windows", "the codes those answer"),
        ],
    },
    Door {
        name: READER_LIVE,
        through: None,
        named: &[
            ("verbatim-ia2", "the calls of MSAA and window messages"),
            ("verbatim-uia", "the calls of UI Automation"),
            ("verbatim-uia-rops", "its remote programs"),
            ("verbatim-win32", "the calls about windows and processes"),
            ("windows", "the types those take and answer"),
        ],
    },
    Door {
        name: "verbatim-core-shell",
        through: Some(CORE_LIVE),
        named: &[
            ("verbatim-audio-wasapi", OUTSIDE),
            ("verbatim-control", OUTSIDE),
            ("verbatim-gui", OUTSIDE),
            ("verbatim-input-windows", OUTSIDE),
        ],
    },
    Door {
        name: "verbatim-guardian",
        through: Some(GUARDIAN_LIVE),
        named: &[],
    },
    Door {
        name: GUARDIAN_LIVE,
        through: None,
        named: &[
            (
                "verbatim-process",
                "the start and end of a Core and of the recording process, and its links to them",
            ),
            (
                "verbatim-process-record",
                "its log, its recorder and the dumps of its Cores",
            ),
            ("verbatim-win32", "its label, session, clock and events"),
            (
                "windows",
                "its own calls: its pipe, its window and its flag",
            ),
        ],
    },
];

/// Each offence against `doors` in `graph`'s direct edges: a door's
/// dependency on a Windows-tier crate or a Windows binding that is neither
/// the crate it goes through nor named, and a dependency on such a crate of
/// any but a door through it or one of `tested_by` that runs it, a crate's
/// own tests aside.
#[must_use]
pub fn door_offences(
    graph: &Graph,
    tiers: &[(Tier, &[&str])],
    doors: &[Door],
    tested_by: &[Tester],
) -> Vec<String> {
    let mut offences = Vec::new();
    for (id, (name, member)) in &graph.packages {
        if !member {
            continue;
        }
        let door = doors.iter().find(|door| door.name == name);
        for dep in graph.edges.get(id).map_or(&[][..], Vec::as_slice) {
            let dep_name = graph.name(dep);
            let through = |door: &&Door| door.through == Some(dep_name);
            if doors.iter().any(|door| through(&door)) {
                let tests = tested_by
                    .iter()
                    .any(|tester| tester.name == name && tester.runs == dep_name);
                if !door.as_ref().is_some_and(through) && !tests {
                    offences.push(format!(
                        "{name} depends on {dep_name}, which only {} may",
                        doors
                            .iter()
                            .filter(through)
                            .map(|door| door.name)
                            .collect::<Vec<_>>()
                            .join(" and ")
                    ));
                }
                continue;
            }
            let Some(door) = door else {
                continue;
            };
            let windows = (graph.is_member(dep) && tier_of(tiers, dep_name) == Some(Tier::Windows))
                || WINDOWS_BINDINGS.contains(&dep_name)
                || is_raw_windows_binding(dep_name);
            if windows && !door.named.iter().any(|(named, _)| *named == dep_name) {
                offences.push(format!(
                    "{name} depends on {dep_name}: its calls into Windows go through {}",
                    door.through.unwrap_or("the crates it names alone")
                ));
            }
        }
    }
    offences.sort();
    offences
}

/// The crates through which Verbatim reaches the Windows API, which no
/// vocabulary or logic crate may reach by any path.
pub const WINDOWS_BINDINGS: &[&str] = &["windows", "windows-core"];

/// Whether `name` is a raw Windows binding, which no workspace crate a
/// vocabulary or logic crate reaches may depend on directly:
/// `winapi`, or any `windows-` or `windows_` crate but
/// [`WINDOWS_BINDINGS`], which no path may reach at all. Named by prefix,
/// since each of them (`windows-sys`, `windows-link`, `windows-targets`
/// and the rest) can declare and call Win32 functions. Beneath a
/// third-party library they are cross-platform code, as they are beneath
/// [`WORKSPACE_HACK`], which only unifies those libraries' features.
#[must_use]
pub fn is_raw_windows_binding(name: &str) -> bool {
    !WINDOWS_BINDINGS.contains(&name)
        && (name == "winapi" || name.starts_with("windows-") || name.starts_with("windows_"))
}

/// The crates whose state is a reducer's or another pure owner's: Core's
/// reducer, the outpost's reducer, the listener's read scheduler, and the
/// keyboard decision machine, which is
/// on no reducer's path and so is listed by hand. With what they reach they are the crates the
/// determinism rule covers ([`covered`]).
pub const REDUCERS: &[&str] = &[
    "verbatim-core",
    "verbatim-outpost-logic",
    "verbatim-listener-logic",
    "verbatim-input",
];

/// The crates the determinism rule covers without what they reach: Core's
/// shell's neutral half, which the live shell and the replay both run, but
/// which reaches `verbatim-config`, whose store reads and writes files; and
/// the recording's line format, which that half names (Claude, 2026-12-30).
const COVERED_ALONE: &[&str] = &["verbatim-core-shell-logic", "verbatim-recording-line"];

/// The third-party crates a crate on a reducer's path may depend on
/// directly, by a normal, build or development edge.
///
/// The rule for adding one: the functions called from the path, and the
/// crate's own dependencies they reach, are checked from its source for a
/// randomly seeded hash map whose order reaches a result; for a clock,
/// randomness, a thread, the environment or a file; and for global mutable
/// state that changes a result. The verdict goes into
/// `books/dev/src/reference/testing.md`, "The crates on a reducer's path", with
/// its evidence, file and line in the crate's source.
pub const DETERMINISTIC_THIRD_PARTY: &[&str] = &[
    "serde",
    "serde_json",
    "icu_locale_core",
    "icu_normalizer",
    "icu_properties",
    "icu_segmenter",
    "jieba-rs",
    "unicode-width",
    "tracing",
    "proptest",
    "vte",
    // Core reads the modules' files on its start, and a replay reads them
    // again from the recorded text by the same parser.
    "toml",
];

/// The generated crate that unifies third-party features across the
/// workspace, exempt from
/// [`is_raw_windows_binding`].
pub const WORKSPACE_HACK: &str = "workspace-hack";

/// The dependency graph the rules read: each package by its id, with its
/// name and whether it is a workspace member, its normal and build edges,
/// and, apart, its development edges.
#[derive(Debug, Default)]
pub struct Graph {
    /// Each package's name and whether it is a workspace member, by id.
    pub packages: BTreeMap<String, (String, bool)>,
    /// Each package's normal and build dependencies, by id.
    pub edges: BTreeMap<String, Vec<String>>,
    /// Those of `edges` that are build dependencies alone, each from the first
    /// to the second.
    pub build_only: BTreeSet<(String, String)>,
    /// Each package's development dependencies, by id.
    pub dev_edges: BTreeMap<String, Vec<String>>,
}

impl Graph {
    /// The graph in `cargo metadata`'s JSON.
    ///
    /// # Errors
    ///
    /// When the JSON is not `cargo metadata`'s.
    pub fn from_metadata(metadata: &Value) -> Result<Self, String> {
        let members: BTreeSet<&str> = metadata["workspace_members"]
            .as_array()
            .ok_or("cargo metadata has no workspace members")?
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let mut graph = Self::default();
        for package in metadata["packages"]
            .as_array()
            .ok_or("cargo metadata has no packages")?
        {
            let id = package["id"].as_str().ok_or("a package has no id")?;
            let name = package["name"].as_str().ok_or("a package has no name")?;
            graph
                .packages
                .insert(id.to_owned(), (name.to_owned(), members.contains(id)));
        }
        for node in metadata["resolve"]["nodes"]
            .as_array()
            .ok_or("cargo metadata has no resolved graph")?
        {
            let id = node["id"].as_str().ok_or("a node has no id")?;
            let mut deps = Vec::new();
            let mut dev_deps = Vec::new();
            for dep in node["deps"].as_array().map_or(&[][..], Vec::as_slice) {
                let kinds = dep["dep_kinds"].as_array().map_or(&[][..], Vec::as_slice);
                let Some(pkg) = dep["pkg"].as_str() else {
                    continue;
                };
                // An edge counts when any of its kinds is normal (null) or
                // build, whatever its target.
                let normal = kinds.iter().any(|kind| kind["kind"].is_null());
                if normal || kinds.iter().any(|kind| kind["kind"] == "build") {
                    deps.push(pkg.to_owned());
                    if !normal {
                        graph.build_only.insert((id.to_owned(), pkg.to_owned()));
                    }
                }
                if kinds.iter().any(|kind| kind["kind"] == "dev") {
                    dev_deps.push(pkg.to_owned());
                }
            }
            graph.edges.insert(id.to_owned(), deps);
            graph.dev_edges.insert(id.to_owned(), dev_deps);
        }
        Ok(graph)
    }

    fn name<'a>(&'a self, id: &'a str) -> &'a str {
        self.packages.get(id).map_or(id, |(name, _)| name.as_str())
    }

    fn is_member(&self, id: &str) -> bool {
        self.packages.get(id).is_some_and(|(_, member)| *member)
    }

    /// Every package `from` reaches, each with the path to it from `from`,
    /// shortest first.
    pub fn reached(&self, from: &str) -> BTreeMap<String, Vec<String>> {
        self.reached_by(from, |_| true)
    }

    /// The same by normal dependencies alone: what `from` is built from.
    fn built_from(&self, from: &str) -> BTreeMap<String, Vec<String>> {
        self.reached_by(from, |edge| !self.build_only.contains(edge))
    }

    fn reached_by(
        &self,
        from: &str,
        counts: impl Fn(&(String, String)) -> bool,
    ) -> BTreeMap<String, Vec<String>> {
        let mut paths: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut queue = VecDeque::from([vec![from.to_owned()]]);
        while let Some(path) = queue.pop_front() {
            let at = path.last().expect("a path is never empty").clone();
            for next in self.edges.get(&at).map_or(&[][..], Vec::as_slice) {
                if next == from || paths.contains_key(next) || !counts(&(at.clone(), next.clone()))
                {
                    continue;
                }
                let mut longer = path.clone();
                longer.push(next.clone());
                paths.insert(next.clone(), longer.clone());
                queue.push_back(longer);
            }
        }
        paths
    }

    fn path_names(&self, path: &[String]) -> String {
        path.iter()
            .map(|id| self.name(id))
            .collect::<Vec<_>>()
            .join(" -> ")
    }
}

/// The tier `name` is classed in, if any.
pub fn tier_of(tiers: &[(Tier, &[&str])], name: &str) -> Option<Tier> {
    tiers
        .iter()
        .find(|(_, names)| names.contains(&name))
        .map(|(tier, _)| *tier)
}

/// Every member in no tier or in more than one, and every crate a tier
/// names that is no member.
fn classing_offences(members: &BTreeMap<&str, &str>, tiers: &[(Tier, &[&str])]) -> Vec<String> {
    let mut offences = Vec::new();
    for name in members.keys() {
        let classed = tiers
            .iter()
            .filter(|(_, names)| names.contains(name))
            .count();
        match classed {
            0 => offences.push(format!(
                "{name} is in no tier: class it in xtask/src/tiers.rs"
            )),
            1 => {}
            _ => offences.push(format!("{name} is classed in more than one tier")),
        }
    }
    for (_, names) in tiers {
        for name in *names {
            if !members.contains_key(name) {
                offences.push(format!("{name} is classed but is no workspace member"));
            }
        }
    }
    offences
}

/// Every offence against the rules in `graph`, with `tiers` and `roles`
/// the classes, each naming its path; none when the graph keeps them.
#[must_use]
pub fn offences(graph: &Graph, tiers: &[(Tier, &[&str])], roles: &[&[&str]]) -> Vec<String> {
    let members: BTreeMap<&str, &str> = graph
        .packages
        .iter()
        .filter(|(_, (_, member))| *member)
        .map(|(id, (name, _))| (name.as_str(), id.as_str()))
        .collect();
    let mut offences = classing_offences(&members, tiers);
    for (name, id) in &members {
        let tier = tier_of(tiers, name);
        let reached = graph.reached(id);
        if matches!(tier, Some(Tier::Vocabulary | Tier::Logic)) {
            for (to, path) in &reached {
                let to_name = graph.name(to);
                if graph.is_member(to) {
                    let allowed = match tier {
                        Some(Tier::Vocabulary) => tier_of(tiers, to_name) == Some(Tier::Vocabulary),
                        _ => matches!(
                            tier_of(tiers, to_name),
                            Some(Tier::Vocabulary | Tier::Logic)
                        ),
                    };
                    if !allowed {
                        offences.push(format!(
                            "{name}, a {} crate, reaches {to_name}: {}",
                            tier_name(tier),
                            graph.path_names(path)
                        ));
                    }
                }
                if WINDOWS_BINDINGS.contains(&to_name) {
                    offences.push(format!(
                        "{name}, a {} crate, reaches {to_name}: {}",
                        tier_name(tier),
                        graph.path_names(path)
                    ));
                }
            }
            // A raw binding directly under any workspace crate it reaches,
            // itself included, but the workspace-hack crate.
            let mut workspace_crates = vec![vec![(*id).to_owned()]];
            workspace_crates.extend(
                reached
                    .iter()
                    .filter(|(to, _)| graph.is_member(to))
                    .map(|(_, path)| path.clone()),
            );
            for path in workspace_crates {
                let at = path.last().expect("a path is never empty");
                if graph.name(at) == WORKSPACE_HACK {
                    continue;
                }
                for dep in graph.edges.get(at).map_or(&[][..], Vec::as_slice) {
                    let dep_name = graph.name(dep);
                    if is_raw_windows_binding(dep_name) {
                        let mut full = path.clone();
                        full.push(dep.clone());
                        offences.push(format!(
                            "{name}, a {} crate, reaches {dep_name} through {}, a workspace crate: {}",
                            tier_name(tier),
                            graph.name(at),
                            graph.path_names(&full)
                        ));
                    }
                }
            }
        }
        if let Some(role) = roles.iter().find(|role| role.contains(name)) {
            for (to, path) in &reached {
                let to_name = graph.name(to);
                if graph.is_member(to)
                    && !role.contains(&to_name)
                    && roles.iter().any(|other| other.contains(&to_name))
                {
                    offences.push(format!(
                        "{name} reaches another role's crate, {to_name}: {}",
                        graph.path_names(path)
                    ));
                }
            }
        }
    }
    offences.sort();
    offences.dedup();
    offences
}

/// The crates the determinism rule covers, by name: `reducers`, every
/// workspace crate they reach by normal and build edges, and every
/// workspace crate that is a development dependency of a covered crate,
/// with what it reaches, until none is added; never [`WORKSPACE_HACK`],
/// which holds no code. And those of `alone`, without what they reach.
#[must_use]
pub fn covered(graph: &Graph, reducers: &[&str], alone: &[&str]) -> BTreeSet<String> {
    let mut queue: VecDeque<String> = graph
        .packages
        .iter()
        .filter(|(_, (name, member))| *member && reducers.contains(&name.as_str()))
        .map(|(id, _)| id.clone())
        .collect();
    let mut covered: BTreeSet<String> = BTreeSet::new();
    while let Some(id) = queue.pop_front() {
        if graph.name(&id) == WORKSPACE_HACK || covered.contains(&id) {
            continue;
        }
        let reached = graph.reached(&id);
        let dev = graph.dev_edges.get(&id).map_or(&[][..], Vec::as_slice);
        for next in reached.keys().chain(dev) {
            if graph.is_member(next) && !covered.contains(next) {
                queue.push_back(next.clone());
            }
        }
        covered.insert(id);
    }
    let reached = covered.iter().map(|id| graph.name(id));
    let alone = alone.iter().copied();
    reached.chain(alone).map(str::to_owned).collect()
}

/// Every direct third-party dependency of a `covered` crate, by a normal,
/// build or development edge, that `allowed` does not list.
#[must_use]
pub fn third_party_offences(
    graph: &Graph,
    covered: &BTreeSet<String>,
    allowed: &[&str],
) -> Vec<String> {
    let mut offences = Vec::new();
    for (id, (name, member)) in &graph.packages {
        if !*member || !covered.contains(name) {
            continue;
        }
        let deps = graph.edges.get(id).map_or(&[][..], Vec::as_slice);
        let dev = graph.dev_edges.get(id).map_or(&[][..], Vec::as_slice);
        for dep in deps.iter().chain(dev) {
            let dep_name = graph.name(dep);
            if !graph.is_member(dep) && !allowed.contains(&dep_name) {
                offences.push(format!(
                    "{name}, a crate on a reducer's path, depends on {dep_name}, which is not on the third-party allow-list: check it from its source as xtask/src/tiers.rs says before adding it"
                ));
            }
        }
    }
    offences.sort();
    offences.dedup();
    offences
}

fn tier_name(tier: Option<Tier>) -> &'static str {
    match tier {
        Some(Tier::Vocabulary) => "vocabulary",
        Some(Tier::Logic) => "logic",
        Some(Tier::Windows) => "Windows",
        Some(Tier::Tool) => "tool",
        None => "unclassed",
    }
}

/// `cargo metadata`'s JSON for the workspace at `root`, all features on and
/// no platform filter, which the tier check and `check`'s reach read.
///
/// # Errors
///
/// When `cargo metadata` fails or its output cannot be read.
pub fn metadata(root: &Path) -> Result<Value, String> {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--all-features"])
        .current_dir(root)
        .output()
        .map_err(|error| format!("could not run cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed ({}):\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("cargo metadata's output is not JSON: {error}"))
}

/// Runs the check on the workspace's `metadata` ([`metadata`]), returning
/// the crates the determinism rule covers and every offence against the
/// tiers' rules, each naming its path.
///
/// # Errors
///
/// When the metadata is not `cargo metadata`'s.
pub fn check(metadata: &Value) -> Result<(BTreeSet<String>, Vec<String>), String> {
    let graph = Graph::from_metadata(metadata)?;
    let covered = covered(&graph, REDUCERS, COVERED_ALONE);
    let mut offences = offences(&graph, TIERS, ROLES);
    offences.extend(door_offences(&graph, TIERS, DOORS, LIVE_TESTED_BY));
    offences.extend(never_offences(&graph, NEVER));
    offences.extend(third_party_offences(
        &graph,
        &covered,
        DETERMINISTIC_THIRD_PARTY,
    ));
    offences.extend(test_feature_offences(metadata, TIERS));
    offences.extend(outside_offences(metadata)?);
    Ok((covered, offences))
}

/// Each crate in a folder of [`CRATE_FOLDERS`] that is no workspace member of
/// `metadata`: the workspace's manifest names its members by patterns, which a
/// crate's name may not match, and cargo passes such a crate over in silence.
fn outside_offences(metadata: &Value) -> Result<Vec<String>, String> {
    let root = metadata["workspace_root"]
        .as_str()
        .ok_or("cargo metadata has no workspace root")?;
    let root = Path::new(root);
    let ids = metadata["workspace_members"]
        .as_array()
        .ok_or("cargo metadata has no workspace members")?;
    let members: BTreeSet<&Path> = metadata["packages"]
        .as_array()
        .ok_or("cargo metadata has no packages")?
        .iter()
        .filter(|package| ids.contains(&package["id"]))
        .filter_map(|package| package["manifest_path"].as_str())
        .map(Path::new)
        .collect();
    let mut found = Vec::new();
    for parent in CRATE_FOLDERS {
        let failed = |error: std::io::Error| format!("{parent}: {error}");
        for entry in fs::read_dir(root.join(parent)).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let manifest = entry.path().join("Cargo.toml");
            if manifest.is_file() && !members.contains(manifest.as_path()) {
                found.push(format!(
                    "{parent}/{} is no workspace member, so nothing builds or checks it: name it as the members in Cargo.toml are, or add it there",
                    entry.file_name().to_string_lossy()
                ));
            }
        }
    }
    found.sort();
    Ok(found)
}

mod features;

#[cfg(test)]
mod tests;
