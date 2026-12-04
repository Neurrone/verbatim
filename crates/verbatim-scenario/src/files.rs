//! The walk that finds every scenario, and the checks on the files beside
//! it (`docs/design/rewrite/scenarios.md`, "Checks on the files"), which
//! `cargo xtask ci` runs on every host.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use verbatim_world::World;

use crate::live;
use crate::scenario::{Group, Reference, Scenario};
use crate::speech::{self, Both, Expected, headings};

/// The folders whose features hold scenarios, from the repository's root.
const ROOTS: [&str; 2] = [
    "crates/verbatim-core-rewrite/src/features",
    "extensions/builtin",
];

/// What Verbatim says, in a scenario's folder.
pub const SNAPSHOT: &str = "snapshot.txt";
/// What NVDA said.
pub const NVDA: &str = "nvda.txt";
/// The spans a live run leaves unread.
pub const LIVE: &str = "live.txt";
/// The worlds of NVDA's two runs.
pub const WORLDS: [&str; 2] = ["world-1.jsonl", "world-2.jsonl"];
/// The world of a live run.
pub const OWN_WORLD: &str = "world-verbatim.jsonl";

/// A scenario and where it is.
#[derive(Clone, Debug)]
pub struct Found {
    /// The scenario.
    pub scenario: Scenario,
    /// The folder holding its file, and the files its fixtures read.
    pub beside: PathBuf,
}

impl Found {
    /// The folder holding the files it produces.
    #[must_use]
    pub fn folder(&self) -> PathBuf {
        self.beside.join(&self.scenario.name)
    }
}

/// Every scenario under `root`, sorted by path.
///
/// # Errors
///
/// Returns every file that is no valid scenario, and every two that share a
/// name.
pub fn walk(root: &Path) -> Result<Vec<Found>, Vec<String>> {
    let mut files = Vec::new();
    for parent in ROOTS {
        for feature in entries(&root.join(parent)).map_err(|error| vec![error])? {
            let scenarios = entries(&feature.join("scenarios")).map_err(|error| vec![error])?;
            files.extend(
                scenarios
                    .into_iter()
                    .filter(|path| path.extension().is_some_and(|name| name == "scenario")),
            );
        }
    }
    files.sort();
    let mut found = Vec::new();
    let mut problems = Vec::new();
    let mut names: BTreeMap<String, PathBuf> = BTreeMap::new();
    for path in files {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let parsed = fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|text| Scenario::parse(&name, &text));
        match parsed {
            Err(error) => problems.push(format!("{}: {error}", path.display())),
            Ok(scenario) => {
                if let Some(other) = names.insert(scenario.name.clone(), path.clone()) {
                    problems.push(format!(
                        "{} and {} share a name",
                        other.display(),
                        path.display()
                    ));
                }
                let beside = path.parent().unwrap_or(root).to_owned();
                found.push(Found { scenario, beside });
            }
        }
    }
    if problems.is_empty() {
        Ok(found)
    } else {
        Err(problems)
    }
}

/// What the folder at `path` holds, nothing when there is none.
fn entries(path: &Path) -> Result<Vec<PathBuf>, String> {
    if !path.is_dir() {
        return Ok(Vec::new());
    }
    fs::read_dir(path)
        .and_then(|entries| entries.map(|entry| Ok(entry?.path())).collect())
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// Checks every scenario under `root` and the files beside it.
///
/// # Errors
///
/// Returns every finding.
pub fn check(root: &Path) -> Result<(), Vec<String>> {
    let mut findings = Vec::new();
    for found in walk(root)? {
        let name = &found.scenario.name;
        let mut problems = check_scenario(root, &found);
        let folder = found.folder();
        problems.extend(check_folder(root, &found.scenario, &folder, false));
        match entries(&folder) {
            Err(error) => problems.push(error),
            Ok(inside) => {
                for variant in inside.iter().filter(|path| path.is_dir()) {
                    problems.extend(check_folder(root, &found.scenario, variant, true));
                }
            }
        }
        findings.extend(
            problems
                .into_iter()
                .map(|problem| format!("{name}: {problem}")),
        );
    }
    if findings.is_empty() {
        Ok(())
    } else {
        Err(findings)
    }
}

fn check_scenario(root: &Path, found: &Found) -> Vec<String> {
    let scenario = &found.scenario;
    let mut problems: Vec<String> = scenario
        .parity
        .iter()
        .filter_map(|link| entry_exists(root, link).err())
        .collect();
    for file in scenario.files() {
        if !found.beside.join(file).exists() {
            problems.push(format!("no {file:?} is beside it"));
        }
    }
    problems
}

/// The repository's `link`, a path with or without an anchor, names a file
/// and one of its headings.
fn entry_exists(root: &Path, link: &str) -> Result<(), String> {
    let (path, anchor) = link.split_once('#').unwrap_or((link, ""));
    let text =
        fs::read_to_string(root.join(path)).map_err(|error| format!("{link}: {path}: {error}"))?;
    let slug = |heading: &str| -> String {
        heading
            .trim()
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
            .map(|c| if c == ' ' { '-' } else { c })
            .collect()
    };
    let named = text
        .lines()
        .filter(|line| line.starts_with('#'))
        .any(|line| slug(line.trim_start_matches('#')) == anchor);
    if anchor.is_empty() || named {
        Ok(())
    } else {
        Err(format!("{link}: no heading of {path} has that anchor"))
    }
}

/// A file of a scenario's folder, parsed, and `None` when there is none.
fn read<T>(
    folder: &Path,
    name: &str,
    parse: impl Fn(&str) -> Result<T, String>,
    problems: &mut Vec<String>,
) -> Option<T> {
    let path = folder.join(name);
    if !path.exists() {
        return None;
    }
    let parsed = fs::read_to_string(&path)
        .map_err(|error| error.to_string())
        .and_then(|text| parse(&text));
    match parsed {
        Ok(parsed) => Some(parsed),
        Err(error) => {
            problems.push(format!("{name}: {error}"));
            None
        }
    }
}

/// Checks the files in `folder`, a scenario's own or a `variant`'s, which
/// has Verbatim's own world and NVDA's headless speech on it.
fn check_folder(root: &Path, scenario: &Scenario, folder: &Path, variant: bool) -> Vec<String> {
    let mut problems = Vec::new();
    for name in [WORLDS[0], WORLDS[1], OWN_WORLD] {
        let load = |text: &str| World::load(text).map_err(|error| error.to_string());
        let Some(world) = read(folder, name, load, &mut problems) else {
            continue;
        };
        let recorded: Vec<_> = world.steps().cloned().collect();
        let markers = scenario.markers();
        let same = recorded.len() == markers.len()
            && recorded
                .iter()
                .zip(&markers)
                .all(|(step, marker)| *step == marker.at(step.t));
        if !same {
            problems.push(format!("{name}: its steps are not the scenario's"));
        }
    }
    let nvda = read(folder, NVDA, speech::parse_nvda, &mut problems);
    let snapshot = read(folder, SNAPSHOT, speech::parse_snapshot, &mut problems);
    let spans = read(folder, LIVE, live::parse, &mut problems);
    let has = |name: &str| folder.join(name).exists();

    let recorded =
        matches!(scenario.reference, Reference::Nvda) && scenario.group != Group::Measure;
    let mut required = Vec::new();
    if variant {
        required.extend([OWN_WORLD, SNAPSHOT, NVDA]);
    } else if recorded {
        let mut parts = vec![WORLDS[0], WORLDS[1], NVDA];
        if has(SNAPSHOT) || parts.iter().any(|name| has(name)) {
            required.append(&mut parts);
        }
    } else {
        let kept = [WORLDS[0], WORLDS[1], NVDA];
        problems.extend(
            kept.iter()
                .filter(|name| has(name))
                .map(|name| format!("{name}: NVDA does not record this scenario")),
        );
        if has(SNAPSHOT) {
            required.push(OWN_WORLD);
        }
    }
    let judged_alone = |unit: &(_, Expected)| matches!(unit.1, Expected::Verbatim(_));
    if snapshot.iter().flatten().any(judged_alone) {
        required.push(OWN_WORLD);
    }
    if scenario.group == Group::Measure && has(SNAPSHOT) {
        problems.push(format!("{SNAPSHOT}: a measurement asserts no speech"));
    }
    problems.extend(
        required
            .iter()
            .filter(|name| !has(name))
            .map(|name| format!("{name} is missing")),
    );

    if let Some(nvda) = &nvda
        && headings(nvda) != scenario.headings()
    {
        problems.push(format!("{NVDA}: its headings are not the body's steps"));
    }
    let Some(snapshot) = snapshot else {
        return problems;
    };
    if headings(&snapshot) != scenario.headings() {
        problems.push(format!("{SNAPSHOT}: its headings are not the body's steps"));
        return problems;
    }
    if let Some(nvda) = nvda.filter(|nvda| nvda.len() == snapshot.len()) {
        for ((headings, expected), (_, nvda)) in snapshot.iter().zip(&nvda) {
            let problem = check_differs(root, expected, nvda).err();
            problems.extend(problem.map(|problem| format!("{}: {problem}", headings.join(", "))));
        }
    }
    for (headings, spans) in spans.iter().flatten() {
        let unit = snapshot.iter().find(|unit| unit.0 == *headings);
        for span in spans {
            problems.extend(entry_exists(root, &span.allowed_by).err());
            let stands = unit.is_some_and(|(_, expected)| {
                let worlds = expected.worlds();
                worlds.iter().any(|lines| span.within(lines).is_some())
            });
            if !stands {
                problems.push(format!("{LIVE}: {}: no such span is expected", span.first));
            }
        }
    }
    problems
}

/// A unit cites a parity entry exactly where Verbatim differs from NVDA on
/// the world of one of its runs.
fn check_differs(root: &Path, expected: &Expected, nvda: &Both) -> Result<(), String> {
    match expected {
        Expected::Verbatim(_) => Ok(()),
        Expected::Nvda { speech, differs } => match (speech != nvda, differs) {
            (false, None) => Ok(()),
            (true, Some(entry)) => entry_exists(root, entry),
            (true, None) => Err("it differs from NVDA's and cites no parity entry".to_owned()),
            (false, Some(entry)) => {
                Err(format!("it is NVDA's speech, so {entry} explains nothing"))
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORLD: &str = include_str!("../../verbatim-world/tests/worlds/notepad.jsonl");
    const SCENARIO: &str = "parity docs/parity/text.md#the-caret
fixture text-box text=words.txt

body
press leftarrow
  until next
press a
  until handled
";
    const HEADINGS: &str = "step 1: press leftarrow\nstep 2: press a\n";

    /// A repository with one scenario, `keys`, and `files` in its folder.
    struct Repository(PathBuf);

    impl Repository {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let root = std::env::temp_dir()
                .join(format!("verbatim-scenario-{}-{name}", std::process::id()));
            let repository = Self(root);
            let feature = format!("{}/caret/scenarios", ROOTS[0]);
            repository.write(&format!("{feature}/keys.scenario"), SCENARIO);
            repository.write(&format!("{feature}/words.txt"), "a b");
            repository.write("docs/parity/text.md", "# Text\n\n## The caret\n");
            for (name, text) in files {
                repository.write(&format!("{feature}/keys/{name}"), text);
            }
            repository
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().expect("a folder")).expect("creates it");
            fs::write(path, text).expect("writes");
        }

        fn findings(&self) -> Vec<String> {
            check(&self.0).err().unwrap_or_default()
        }
    }

    impl Drop for Repository {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// `WORLD` with the scenario's steps, or others.
    fn world(steps: &[&str]) -> String {
        let mut lines: Vec<String> = WORLD
            .lines()
            .filter(|line| !line.starts_with("{\"step\"") && !line.starts_with("{\"end\""))
            .map(str::to_owned)
            .collect();
        for (n, (step, until)) in (1..).zip(steps.iter().zip(["next", "handled"])) {
            lines.push(format!(
                "{{\"step\":{{\"t\":{n},\"n\":{n},\"part\":\"body\",\"action\":\"press\",\"target\":\"{step}\",\"until\":\"{until}\"}}}}"
            ));
        }
        lines.join("\n")
    }

    fn folder(snapshot: &str, nvda: &str) -> Vec<(&'static str, String)> {
        let world = world(&["leftarrow", "a"]);
        vec![
            (WORLDS[0], world.clone()),
            (WORLDS[1], world),
            (SNAPSHOT, format!("{HEADINGS}{snapshot}\n")),
            (NVDA, format!("{HEADINGS}{nvda}\n")),
        ]
    }

    fn findings(name: &str, files: &[(&str, String)]) -> Vec<String> {
        let files: Vec<(&str, &str)> = files.iter().map(|file| (file.0, &*file.1)).collect();
        Repository::new(name, &files).findings()
    }

    #[test]
    fn a_scenario_whose_files_agree_has_no_finding() {
        assert_eq!(findings("new", &[]), Vec::<String>::new());
        assert_eq!(
            findings("same", &folder("say a", "say a")),
            Vec::<String>::new()
        );
        let cited = folder("differs docs/parity/text.md#the-caret\nsay b", "say a");
        assert_eq!(findings("cited", &cited), Vec::<String>::new());
    }

    #[test]
    fn a_difference_from_nvda_is_cited_exactly_where_it_is() {
        let uncited = findings("uncited", &folder("say b", "say a"));
        assert_eq!(
            uncited,
            [
                "keys: step 1: press leftarrow, step 2: press a: it differs from NVDA's and cites no parity entry"
            ]
        );
        let stale = folder("differs docs/parity/text.md#the-caret\nsay a", "say a");
        assert!(findings("stale", &stale)[0].ends_with("explains nothing"));
        let unknown = folder("differs docs/parity/text.md#no\nsay b", "say a");
        assert!(
            findings("unknown", &unknown)[0]
                .ends_with("no heading of docs/parity/text.md has that anchor")
        );
        // One run of NVDA's that differs needs its world's snapshot to.
        let runs = folder("say a", "run 1\nsay a\nrun 2\nsay b");
        assert_eq!(findings("runs", &runs).len(), 1);
    }

    #[test]
    fn a_missing_or_foreign_file_is_found() {
        let mut files = folder("say a", "say a");
        files.remove(0);
        assert_eq!(
            findings("missing", &files),
            ["keys: world-1.jsonl is missing"]
        );
        let mut files = folder("say a", "say a");
        files[0].1 = world(&["leftarrow", "b"]);
        assert_eq!(
            findings("steps", &files),
            ["keys: world-1.jsonl: its steps are not the scenario's"]
        );
        let mut files = folder("say a", "say a");
        files[3].1 = "step 2: press a\nsay a\n".to_owned();
        assert_eq!(
            findings("headings", &files),
            ["keys: nvda.txt: its headings are not the body's steps"]
        );
        let alone = folder("world verbatim\nsay b", "say a");
        assert_eq!(
            findings("alone", &alone),
            ["keys: world-verbatim.jsonl is missing"]
        );
        let mut files = folder("say a", "say a");
        files.push((
            LIVE,
            "step 1: press a\nany a b\nallowed-by docs/parity/text.md\n".to_owned(),
        ));
        assert_eq!(
            findings("span", &files),
            ["keys: live.txt: a: no such span is expected"]
        );
    }

    #[test]
    fn the_walk_names_what_is_no_scenario_and_what_shares_a_name() {
        let repository = Repository::new("walk", &[]);
        let found = walk(&repository.0).expect("one scenario");
        assert_eq!(found.len(), 1);
        assert!(found[0].folder().ends_with("caret/scenarios/keys"));
        repository.write("extensions/builtin/b/scenarios/keys.scenario", SCENARIO);
        repository.write("extensions/builtin/b/scenarios/bad.scenario", "x");
        let problems = walk(&repository.0).expect_err("two problems");
        assert_eq!(problems.len(), 2);
        assert!(problems[0].contains("bad.scenario: line 1"));
        assert!(problems[1].ends_with("share a name"));
    }
}
