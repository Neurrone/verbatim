//! The check of the crate tiers, `cargo xtask ci`'s first step
//! (`books/dev/src/reference/crates/readme.md`): every workspace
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
//! - A door ([`DOORS`]), the readers' binaries or Core's shell, depends
//!   directly on no Windows-tier crate and no Windows binding but
//!   [`LIVE`] and those it names with a reason, and no other crate depends
//!   on [`LIVE`] (`docs/design/recording.md`, "How the compiler enforces
//!   it").
//!
//! It also derives the crates the determinism rule covers
//! (`books/dev/src/reference/testing.md`, "The crates on a reducer's path"), from the graph with
//! its development edges ([`covered`]), and holds each of their direct
//! third-party dependencies to [`DETERMINISTIC_THIRD_PARTY`].

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// A workspace member's tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// The vocabulary every process speaks, which reaches only vocabulary
    /// crates and not the Windows bindings (`CLAUDE.md`, "NVDA provenance").
    Vocabulary,
    /// Core and the readers' reducers, which reach only vocabulary and
    /// logic crates and not the Windows bindings, so the replay runs them.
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
            // The old product's share of the model, deleted with the old
            // crates.
            "verbatim-model-old",
            "verbatim-protocol",
            "verbatim-windows-calls",
            "verbatim-recording-line",
            "verbatim-speech",
            "verbatim-config",
            "verbatim-i18n",
            "verbatim-input",
            "verbatim-audio",
            "verbatim-text",
            "verbatim-recording",
            // The sealed recording's database, which only the recording
            // process and the tools link (`docs/design/recording.md`,
            // section 6.5).
            "verbatim-recording-db",
            // Original code, so an extension need not be GPL.
            "verbatim-ext-api",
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
            "verbatim-core-rewrite",
            "verbatim-core-shell-logic",
            "verbatim-reader-rules",
            "verbatim-reader-rules-rewrite",
            "verbatim-outpost-logic",
            "verbatim-outpost-logic-rewrite",
            "verbatim-listener-logic",
            "verbatim-listener-logic-rewrite",
            // NVDA's window-class rules that Core and the readers both
            // apply (Dickson, 2026-12-12).
            "verbatim-window-classes",
        ],
    ),
    (
        Tier::Windows,
        &[
            // The real-API matrix's tests.
            "verbatim-api-matrix",
            "verbatim-app",
            "verbatim-audio-wasapi",
            "verbatim-control",
            // The rewrite's Core process: its reducer served by its shell.
            "verbatim-core-shell",
            "verbatim-ext",
            // Only tests build it: every fault point is behind `cfg(test)`
            // or a crate's `faults` feature.
            "verbatim-faults",
            "verbatim-gui",
            // The guardian: one Verbatim per session, Core started, judged
            // and restarted.
            "verbatim-guardian",
            "verbatim-ia2",
            "verbatim-input-windows",
            "verbatim-listener",
            // The one door to Windows of the readers and Core's shell: the
            // API traits over Windows, the readers' Windows half and the
            // processes' starts (`docs/design/recording.md`, "The replay
            // build's amendment"), in no role, as the readers' binaries.
            "verbatim-live",
            "verbatim-outpost",
            "verbatim-process",
            // The rewrite's two reader binaries, in no role, so that it may
            // reach both roles' logic crates for their executables while
            // neither reaches it (Dickson, 2026-12-06).
            "verbatim-reader-windows",
            // The recording process: a run recording's folder, its video,
            // finalizing and sealing (`docs/design/recording.md` 7.3).
            "verbatim-recorder",
            "verbatim-supervisor",
            "verbatim-synth-capture",
            "verbatim-synth-espeak",
            "verbatim-synth-host",
            "verbatim-synth-hosted",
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
            "verbatim-event-record",
            "verbatim-inspect",
            "verbatim-replay",
            "verbatim-scenario",
            "verbatim-scenario-replay",
            "verbatim-term-sim",
            "verbatim-test-console",
            "verbatim-test-temp",
            "verbatim-trace-waits",
        ],
    ),
];

/// The roles' crates, each role's apart from every other's.
pub const ROLES: &[&[&str]] = &[
    &[
        "verbatim-outpost",
        "verbatim-outpost-logic",
        "verbatim-outpost-logic-rewrite",
    ],
    &[
        "verbatim-listener",
        "verbatim-listener-logic",
        "verbatim-listener-logic-rewrite",
    ],
    &["verbatim-supervisor"],
];

/// The crate that is the readers' and Core's shell's only door to Windows
/// (`docs/design/recording.md`, "How the compiler enforces it").
pub const LIVE: &str = "verbatim-live";

/// A crate whose calls into Windows go through [`LIVE`] alone: it depends
/// directly on no Windows-tier crate and no Windows binding but [`LIVE`]
/// and those named, each with why.
#[derive(Clone, Copy, Debug)]
pub struct Door {
    /// The crate.
    pub name: &'static str,
    /// The Windows-tier crates and bindings it may still depend on, each
    /// with its reason.
    pub named: &'static [(&'static str, &'static str)],
}

/// Why a crate is named for good: outside the amendment, on the design's
/// named list.
const OUTSIDE: &str = "outside the amendment, not yet behind an API";

/// The crates besides the doors that depend on [`LIVE`], each with why: a
/// test tool that runs its calls against real applications, never a crate
/// a process ships.
pub const LIVE_TESTED_BY: &[(&str, &str)] = &[(
    "verbatim-api-matrix",
    "runs the readers' platform over Live against real applications",
)];

/// The doors: the readers' binaries and Core's shell. Only they, and
/// [`LIVE_TESTED_BY`], depend on [`LIVE`].
pub const DOORS: &[Door] = &[
    Door {
        name: "verbatim-reader-windows",
        named: &[],
    },
    Door {
        name: "verbatim-core-shell",
        named: &[
            ("verbatim-audio-wasapi", OUTSIDE),
            ("verbatim-control", OUTSIDE),
            ("verbatim-gui", OUTSIDE),
            ("verbatim-input-windows", OUTSIDE),
            ("verbatim-synth-capture", OUTSIDE),
            ("verbatim-synth-hosted", OUTSIDE),
        ],
    },
];

/// Each offence against `doors` in `graph`'s direct edges: a door's
/// dependency on a Windows-tier crate or a Windows binding that is neither
/// [`LIVE`] nor named, and a dependency on [`LIVE`] of any crate but a
/// door or one of `tested_by`, `LIVE`'s own tests aside.
#[must_use]
pub fn door_offences(
    graph: &Graph,
    tiers: &[(Tier, &[&str])],
    doors: &[Door],
    tested_by: &[(&str, &str)],
) -> Vec<String> {
    let mut offences = Vec::new();
    for (id, (name, member)) in &graph.packages {
        if !member {
            continue;
        }
        let door = doors.iter().find(|door| door.name == name);
        for dep in graph.edges.get(id).map_or(&[][..], Vec::as_slice) {
            let dep_name = graph.name(dep);
            if dep_name == LIVE {
                if door.is_none() && !tested_by.iter().any(|(tester, _)| *tester == name) {
                    offences.push(format!(
                        "{name} depends on {LIVE}, which only {} may",
                        doors
                            .iter()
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
                    "{name} depends on {dep_name}: its calls into Windows go through {LIVE}"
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
    "verbatim-core-rewrite",
    "verbatim-outpost-logic",
    "verbatim-outpost-logic-rewrite",
    "verbatim-listener-logic",
    "verbatim-listener-logic-rewrite",
    "verbatim-input",
];

/// The third-party crates a crate on a reducer's path may depend on
/// directly, by a normal, build or development edge
/// (`books/dev/src/reference/testing.md`, "The crates on a reducer's path").
///
/// The rule for adding one: the functions called from the path, and the
/// crate's own dependencies they reach, are checked from its source for a
/// randomly seeded hash map whose order reaches a result; for a clock,
/// randomness, a thread, the environment or a file; and for global mutable
/// state that changes a result. The verdict goes into that section with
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
];

/// The generated crate that unifies third-party features across the
/// workspace (`books/dev/src/how-to/setup.md`), exempt from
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
                if kinds
                    .iter()
                    .any(|kind| kind["kind"].is_null() || kind["kind"] == "build")
                {
                    deps.push(pkg.to_owned());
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
    fn reached(&self, from: &str) -> BTreeMap<String, Vec<String>> {
        let mut paths: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut queue = VecDeque::from([vec![from.to_owned()]]);
        while let Some(path) = queue.pop_front() {
            let at = path.last().expect("a path is never empty").clone();
            for next in self.edges.get(&at).map_or(&[][..], Vec::as_slice) {
                if next == from || paths.contains_key(next) {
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
fn tier_of(tiers: &[(Tier, &[&str])], name: &str) -> Option<Tier> {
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
/// which holds no code.
#[must_use]
pub fn covered(graph: &Graph, reducers: &[&str]) -> BTreeSet<String> {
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
    covered.iter().map(|id| graph.name(id).to_owned()).collect()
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
    let covered = covered(&graph, REDUCERS);
    let mut offences = offences(&graph, TIERS, ROLES);
    offences.extend(door_offences(&graph, TIERS, DOORS, LIVE_TESTED_BY));
    offences.extend(third_party_offences(
        &graph,
        &covered,
        DETERMINISTIC_THIRD_PARTY,
    ));
    offences.extend(test_feature_offences(metadata, TIERS));
    Ok((covered, offences))
}

/// The features only tests and the replay turn on.
const TEST_FEATURES: &[&str] = &["sim", "fixtures"];

/// Each product crate of `metadata` that turns a test feature on for the
/// product, by a dependency or by default
/// (`docs/design/rewrite/design.md`, "Checks from the first commit").
fn test_feature_offences(metadata: &Value, tiers: &[(Tier, &[&str])]) -> Vec<String> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let test = |value: &Value| {
        value
            .as_str()
            .is_some_and(|name| TEST_FEATURES.contains(&name))
    };
    let mut found = Vec::new();
    for package in list(&metadata["packages"]) {
        let name = package["name"].as_str().unwrap_or_default();
        if tier_of(tiers, name).is_none_or(|tier| tier == Tier::Tool) {
            continue;
        }
        if list(&package["features"]["default"]).iter().any(test) {
            found.push(format!("{name} turns a test feature on by default"));
        }
        for dependency in list(&package["dependencies"]) {
            if dependency["kind"] != "dev" && list(&dependency["features"]).iter().any(test) {
                found.push(format!(
                    "{name} turns a test feature of {} on for the product",
                    dependency["name"].as_str().unwrap_or_default()
                ));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A graph of `members` and third-party `others`, with `edges` between
    /// them by name, each package's id its name.
    fn graph(members: &[&str], others: &[&str], edges: &[(&str, &str)]) -> Graph {
        let mut graph = Graph::default();
        for (names, member) in [(members, true), (others, false)] {
            for name in names {
                graph
                    .packages
                    .insert((*name).to_owned(), ((*name).to_owned(), member));
                graph.edges.insert((*name).to_owned(), Vec::new());
                graph.dev_edges.insert((*name).to_owned(), Vec::new());
            }
        }
        for (from, to) in edges {
            graph
                .edges
                .get_mut(*from)
                .expect("a package of the graph")
                .push((*to).to_owned());
        }
        graph
    }

    const TEST_TIERS: &[(Tier, &[&str])] = &[
        (Tier::Vocabulary, &["model", "core", WORKSPACE_HACK]),
        (Tier::Logic, &["outpost-logic", "listener-logic"]),
        (Tier::Windows, &["outpost", "listener", "win32"]),
        (Tier::Tool, &["xtask"]),
    ];

    const TEST_ROLES: &[&[&str]] = &[
        &["outpost", "outpost-logic"],
        &["listener", "listener-logic"],
    ];

    const ALL: &[&str] = &[
        "model",
        "core",
        WORKSPACE_HACK,
        "outpost-logic",
        "listener-logic",
        "outpost",
        "listener",
        "win32",
        "xtask",
    ];

    #[test]
    fn a_test_feature_is_turned_on_only_for_tests() {
        let on = |name: &str, kind: &str, default: &str| {
            let metadata = serde_json::json!({ "packages": [{
                "name": name,
                "features": { "default": [default] },
                "dependencies": [{ "name": "model", "kind": kind, "features": ["fixtures"] }],
            }]});
            test_feature_offences(&metadata, TEST_TIERS)
        };
        assert_eq!(on("core", "dev", "other"), Vec::<String>::new());
        assert_eq!(on("xtask", "normal", "sim"), Vec::<String>::new());
        assert_eq!(
            on("core", "normal", "other"),
            ["core turns a test feature of model on for the product"]
        );
        assert_eq!(
            on("core", "dev", "sim"),
            ["core turns a test feature on by default"]
        );
    }

    /// A door depends on Windows only through the live crate and what it
    /// names, and no other crate depends on the live crate.
    #[test]
    fn a_door_reaches_windows_only_through_the_live_crate() {
        const DOOR: &[Door] = &[Door {
            name: "listener",
            named: &[("outpost", "a reason")],
        }];
        let mut members = ALL.to_vec();
        members.push(LIVE);
        let tiers: &[(Tier, &[&str])] = &[
            (Tier::Vocabulary, &["model", "core", WORKSPACE_HACK]),
            (Tier::Logic, &["outpost-logic", "listener-logic"]),
            (Tier::Windows, &["outpost", "listener", "win32", LIVE]),
            (Tier::Tool, &["xtask"]),
        ];
        let tested_by = &[("outpost", "a test tool")];
        let kept = graph(
            &members,
            &["windows"],
            &[
                ("outpost", LIVE),
                ("listener", LIVE),
                ("listener", "outpost"),
                ("listener", "model"),
                (LIVE, "win32"),
                (LIVE, "windows"),
            ],
        );
        assert_eq!(
            door_offences(&kept, tiers, DOOR, tested_by),
            Vec::<String>::new()
        );
        let broken = graph(
            &members,
            &["windows"],
            &[
                ("listener", LIVE),
                ("listener", "win32"),
                ("listener", "windows"),
                ("outpost", LIVE),
            ],
        );
        assert_eq!(
            door_offences(&broken, tiers, DOOR, &[]),
            [
                "listener depends on win32: its calls into Windows go through verbatim-live",
                "listener depends on windows: its calls into Windows go through verbatim-live",
                "outpost depends on verbatim-live, which only listener may",
            ]
        );
    }

    #[test]
    fn a_member_in_no_tier_is_an_offence() {
        let mut members = ALL.to_vec();
        members.push("gui");
        assert_eq!(
            offences(&graph(&members, &[], &[]), TEST_TIERS, TEST_ROLES),
            ["gui is in no tier: class it in xtask/src/tiers.rs"]
        );
    }

    #[test]
    fn a_vocabulary_crate_may_reach_no_logic_crate() {
        let graph = graph(ALL, &[], &[("core", "model"), ("model", "outpost-logic")]);
        assert_eq!(
            offences(&graph, TEST_TIERS, TEST_ROLES),
            [
                "core, a vocabulary crate, reaches outpost-logic: core -> model -> outpost-logic",
                "model, a vocabulary crate, reaches outpost-logic: model -> outpost-logic",
            ]
        );
    }

    #[test]
    fn a_logic_crate_may_reach_no_windows_crate() {
        let graph = graph(
            ALL,
            &[],
            &[("outpost-logic", "core"), ("outpost-logic", "win32")],
        );
        assert_eq!(
            offences(&graph, TEST_TIERS, TEST_ROLES),
            ["outpost-logic, a logic crate, reaches win32: outpost-logic -> win32"]
        );
    }

    #[test]
    fn no_logic_or_vocabulary_crate_reaches_the_windows_bindings_by_any_path() {
        let graph = graph(
            ALL,
            &["chrono", "windows-core", "windows-sys", "anstream"],
            &[
                ("model", "chrono"),
                ("chrono", "windows-core"),
                ("listener-logic", "windows-sys"),
                ("core", "anstream"),
                ("anstream", "windows-sys"),
                (WORKSPACE_HACK, "windows-sys"),
            ],
        );
        assert_eq!(
            offences(&graph, TEST_TIERS, TEST_ROLES),
            [
                "listener-logic, a logic crate, reaches windows-sys through listener-logic, a workspace crate: listener-logic -> windows-sys",
                "model, a vocabulary crate, reaches windows-core: model -> chrono -> windows-core",
            ]
        );
    }

    #[test]
    fn every_raw_windows_binding_is_named_by_its_prefix() {
        let graph = graph(
            ALL,
            &["windows-link", "windows-targets", "winapi", "windows-core"],
            &[
                ("model", "windows-link"),
                ("outpost-logic", "windows-targets"),
                ("core", "winapi"),
                (WORKSPACE_HACK, "windows-link"),
            ],
        );
        assert_eq!(
            offences(&graph, TEST_TIERS, TEST_ROLES),
            [
                "core, a vocabulary crate, reaches winapi through core, a workspace crate: core -> winapi",
                "model, a vocabulary crate, reaches windows-link through model, a workspace crate: model -> windows-link",
                "outpost-logic, a logic crate, reaches windows-targets through outpost-logic, a workspace crate: outpost-logic -> windows-targets",
            ]
        );
    }

    #[test]
    fn a_roles_crate_may_reach_no_other_roles() {
        let graph = graph(
            ALL,
            &[],
            &[
                ("outpost", "outpost-logic"),
                ("outpost", "win32"),
                ("listener", "outpost-logic"),
            ],
        );
        assert_eq!(
            offences(&graph, TEST_TIERS, TEST_ROLES),
            ["listener reaches another role's crate, outpost-logic: listener -> outpost-logic"]
        );
    }

    /// The covered crates are the reducers, what they reach, and the
    /// workspace crates their development dependencies name, with what
    /// those reach; nothing a covered crate is only reached by, and not
    /// the workspace-hack crate.
    #[test]
    fn the_covered_crates_are_derived_from_the_reducers_and_their_development_edges() {
        let mut graph = graph(
            &[
                "core",
                "model",
                "oracle",
                "oracle-data",
                "speech",
                WORKSPACE_HACK,
            ],
            &["serde"],
            &[
                ("core", "model"),
                ("core", WORKSPACE_HACK),
                ("model", "serde"),
                ("speech", "core"),
                ("oracle", "oracle-data"),
            ],
        );
        graph
            .dev_edges
            .insert("core".to_owned(), vec!["oracle".to_owned()]);
        let covered: Vec<String> = covered(&graph, &["core"]).into_iter().collect();
        assert_eq!(covered, ["core", "model", "oracle", "oracle-data"]);
    }

    /// A covered crate's direct third-party dependency off the allow-list
    /// is an offence, by a development edge too; one beneath an allowed
    /// crate, or a crate that is not covered, is not.
    #[test]
    fn a_covered_crates_third_party_dependency_must_be_allowed() {
        let mut graph = graph(
            &["core", "speech"],
            &["serde", "serde_derive", "rand", "hashbrown"],
            &[
                ("core", "serde"),
                ("serde", "serde_derive"),
                ("speech", "hashbrown"),
            ],
        );
        graph
            .dev_edges
            .insert("core".to_owned(), vec!["rand".to_owned()]);
        let covered = covered(&graph, &["core"]);
        assert_eq!(
            third_party_offences(&graph, &covered, &["serde"]),
            [
                "core, a crate on a reducer's path, depends on rand, which is not on the third-party allow-list: check it from its source as xtask/src/tiers.rs says before adding it"
            ]
        );
    }
}
