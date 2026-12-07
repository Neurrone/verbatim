//! The walk that finds every scenario, and the checks on the files beside
//! it (`docs/design/rewrite/scenarios.md`, "Checks on the files"), which
//! `cargo xtask ci` runs on every host.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use verbatim_world::World;

use crate::mockapp;
use crate::scenario::{Fixture, Scenario};
use crate::speech::{self, Both, Expected, Line, Steps};

/// The folders whose features hold scenarios, from the repository's root.
const ROOTS: [&str; 2] = [
    "crates/verbatim-core-rewrite/src/features",
    "extensions/builtin",
];

/// What Verbatim says, in a scenario's folder.
pub const SNAPSHOT: &str = "snapshot.txt";
/// What NVDA said.
pub const NVDA: &str = "nvda.txt";
/// The worlds of NVDA's two runs.
pub const WORLDS: [&str; 2] = ["world-1.jsonl", "world-2.jsonl"];

/// A line of NVDA's that Verbatim cannot say yet.
struct NotBuilt {
    scenario: &'static str,
    step: u32,
    /// The line, as `nvda.txt` has it.
    line: &'static str,
    /// The piece of Verbatim that is missing. The entry goes with it.
    piece: &'static str,
}

const NOT_BUILT: [NotBuilt; 1] = [NotBuilt {
    scenario: "switching_windows",
    step: 1,
    line: "cut This line goes on for long enough to be playing when another window comes forward",
    piece: "edit control text",
}];

/// What Verbatim is to say in a step, counted from 1, where NVDA said `nvda`:
/// the same, but for what is not built yet.
///
/// # Errors
///
/// When NVDA did not say a line that is not built yet.
pub fn expected(scenario: &str, step: u32, nvda: &[Line]) -> Result<Vec<Line>, String> {
    let mut lines = nvda.to_vec();
    let entries = NOT_BUILT.iter();
    for entry in entries.filter(|entry| (entry.scenario, entry.step) == (scenario, step)) {
        let at = lines.iter().position(|line| line.to_string() == entry.line);
        let at = at.ok_or_else(|| {
            let NotBuilt { line, piece, .. } = entry;
            format!("NVDA did not say {line:?}, which waits for {piece}")
        })?;
        lines.remove(at);
    }
    Ok(lines)
}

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
        problems.extend(check_folder(root, &found));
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
    for fixture in &scenario.fixtures {
        if let Fixture::Mockapp(mode) = fixture
            && let Err(error) = mockapp::Tree::load(root, mode)
        {
            problems.push(format!("its mockapp fixture: {error}"));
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

/// Checks the files in the scenario's folder, which has all of NVDA's as
/// soon as it has any file.
fn check_folder(root: &Path, found: &Found) -> Vec<String> {
    let scenario = &found.scenario;
    let folder = found.folder();
    let mut problems = Vec::new();
    for name in WORLDS {
        let load = |text: &str| World::load(text).map_err(|error| error.to_string());
        let Some(world) = read(&folder, name, load, &mut problems) else {
            continue;
        };
        let mut steps = world.steps().zip(&scenario.steps);
        if world.steps().count() != scenario.steps.len()
            || !steps.all(|(recorded, step)| *recorded == step.marker(recorded.t))
        {
            problems.push(format!("{name}: its steps are not the scenario's"));
        }
    }
    let nvda = read(&folder, NVDA, speech::parse_nvda, &mut problems);
    let snapshot = read(&folder, SNAPSHOT, speech::parse_snapshot, &mut problems);
    let recorded = [WORLDS[0], WORLDS[1], NVDA];
    let has = |name: &&str| folder.join(name).exists();
    if has(&SNAPSHOT) || recorded.iter().any(has) {
        let missing = recorded.iter().filter(|name| !has(name));
        problems.extend(missing.map(|name| format!("{name} is missing")));
    }
    if let Some(nvda) = &nvda {
        problems.extend(check_headings(NVDA, scenario, nvda));
    }
    if let Some(snapshot) = &snapshot {
        problems.extend(check_headings(SNAPSHOT, scenario, snapshot));
    }
    if problems.is_empty() {
        let steps = snapshot.iter().flatten().zip(nvda.iter().flatten());
        let steps = (1..).zip(steps);
        problems.extend(steps.filter_map(|(n, ((heading, expected), (_, nvda)))| {
            let step = (&*scenario.name, n);
            let error = check_differs(root, step, expected, nvda).err()?;
            Some(format!("{heading}: {error}"))
        }));
    }
    problems
}

fn check_headings<T>(name: &str, scenario: &Scenario, steps: &Steps<T>) -> Option<String> {
    let headings = steps.iter().map(|(heading, _)| heading);
    let same = headings.eq(&scenario.headings());
    (!same).then(|| format!("{name}: its headings are not the scenario's steps"))
}

/// A step cites a parity entry exactly where Verbatim differs from NVDA on
/// the world of one of its runs, but for what is not built yet.
fn check_differs(
    root: &Path,
    (scenario, step): (&str, u32),
    snapshot: &Expected,
    Both([one, two]): &Both,
) -> Result<(), String> {
    let nvda = Both([
        expected(scenario, step, one)?,
        expected(scenario, step, two)?,
    ]);
    match (snapshot.speech != nvda, &snapshot.differs) {
        (false, None) => Ok(()),
        (true, Some(entry)) => entry_exists(root, entry),
        (true, None) => Err("it differs from NVDA's and cites no parity entry".to_owned()),
        (false, Some(entry)) => Err(format!("it is NVDA's speech, so {entry} explains nothing")),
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
  until caret 0
press a
  until handled
";

    /// A repository with one scenario, `keys`, and `files` in its folder.
    struct Repository(verbatim_test_temp::TempFolder);

    impl Repository {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let repository = Self(verbatim_test_temp::TempFolder::new(&format!(
                "scenario-{name}"
            )));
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

    /// `WORLD` with the scenario's steps, or others.
    fn world(steps: &[&str]) -> String {
        let mut lines: Vec<String> = WORLD
            .lines()
            .filter(|line| !line.starts_with("{\"step\"") && !line.starts_with("{\"end\""))
            .map(str::to_owned)
            .collect();
        for (n, (step, until)) in (1..).zip(steps.iter().zip(["caret 0", "handled"])) {
            lines.push(format!(
                "{{\"step\":{{\"t\":{n},\"n\":{n},\"part\":\"body\",\"action\":\"press\",\"target\":\"{step}\",\"until\":\"{until}\"}}}}"
            ));
        }
        lines.join("\n")
    }

    fn folder(snapshot: &str, nvda: &str) -> Vec<(&'static str, String)> {
        let world = world(&["leftarrow", "a"]);
        let steps = |said| format!("step 1: press leftarrow\nnothing\nstep 2: press a\n{said}\n");
        vec![
            (WORLDS[0], world.clone()),
            (WORLDS[1], world),
            (SNAPSHOT, steps(snapshot)),
            (NVDA, steps(nvda)),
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
            ["keys: step 2: press a: it differs from NVDA's and cites no parity entry"]
        );
        let stale = folder("differs docs/parity/text.md#the-caret\nsay a", "say a");
        assert_eq!(
            findings("stale", &stale),
            [
                "keys: step 2: press a: it is NVDA's speech, so docs/parity/text.md#the-caret \
                 explains nothing"
            ]
        );
        let unknown = folder("differs docs/parity/text.md#no\nsay b", "say a");
        assert_eq!(
            findings("unknown", &unknown),
            [
                "keys: step 2: press a: docs/parity/text.md#no: no heading of \
                 docs/parity/text.md has that anchor"
            ]
        );
        // One run of NVDA's that differs needs its world's snapshot to.
        let runs = folder("say a", "run 1\nsay a\nrun 2\nsay b");
        assert_eq!(
            findings("runs", &runs),
            ["keys: step 2: press a: it differs from NVDA's and cites no parity entry"]
        );
    }

    /// Whether a snapshot that says `said` is right, without citing an entry,
    /// where NVDA said `nvda` in the step whose line is not built yet.
    fn without_entry(said: &[Line], nvda: &[Line]) -> Result<(), String> {
        let both = |lines: &[Line]| Both([lines.to_vec(), lines.to_vec()]);
        let snapshot = Expected {
            speech: both(said),
            differs: None,
        };
        let step = ("switching_windows", 1);
        check_differs(Path::new("."), step, &snapshot, &both(nvda))
    }

    #[test]
    fn a_line_that_is_not_built_yet_is_not_expected() {
        let text =
            "This line goes on for long enough to be playing when another window comes forward";
        let waits = Line::Cut(text.to_owned());
        let [title, item] = ["Items", "Inner"].map(|said| Line::Say(said.to_owned()));
        let nvda = [waits.clone(), title.clone(), item.clone()];
        let rest = vec![title.clone(), item];
        assert_eq!(expected("switching_windows", 1, &nvda), Ok(rest.clone()));
        assert_eq!(expected("switching_windows", 2, &nvda), Ok(nvda.to_vec()));
        assert_eq!(without_entry(&rest, &nvda), Ok(()));

        let differs = Err("it differs from NVDA's and cites no parity entry".to_owned());
        // Verbatim says it, or says too little.
        assert_eq!(without_entry(&nvda, &nvda), differs);
        assert_eq!(without_entry(&[title], &nvda), differs);
        // NVDA did not say it, or said it to its end.
        let said = [Line::Say(text.to_owned())];
        for nvda in [&rest[..], &said] {
            let error = without_entry(nvda, nvda).expect_err("a stale entry");
            let stale =
                format!("NVDA did not say \"cut {text}\", which waits for edit control text");
            assert_eq!(error, stale);
        }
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
            ["keys: nvda.txt: its headings are not the scenario's steps"]
        );
    }

    #[test]
    fn a_mockapp_mode_with_no_file_or_no_focus_is_found() {
        let repository = Repository::new("mockapp", &[]);
        let feature = format!("{}/caret/scenarios", ROOTS[0]);
        let scenario =
            |mode: &str| format!("fixture mockapp mode={mode}\n\nbody\npress a\n  until handled\n");
        repository.write(&format!("{feature}/gone.scenario"), &scenario("gone"));
        repository.write(&format!("{feature}/blur.scenario"), &scenario("blur"));
        repository.write(&format!("{feature}/fine.scenario"), &scenario("fine"));
        repository.write(
            "crates/mockapp/tests/fixtures/blur.json",
            r#"{"name": "x", "children": [{"name": "a"}]}"#,
        );
        repository.write(
            "crates/mockapp/tests/fixtures/fine.json",
            r#"{"name": "x", "states": ["focused"]}"#,
        );
        // The rest of the second is the system's message, in its language:
        // no file is there.
        let missing = std::io::Error::from_raw_os_error(2);
        assert_eq!(
            repository.findings(),
            [
                "blur: its mockapp fixture: crates/mockapp/tests/fixtures/blur.json: no element is focused"
                    .to_owned(),
                format!("gone: its mockapp fixture: crates/mockapp/tests/fixtures/gone.json: {missing}"),
            ]
        );
    }

    #[test]
    fn the_walk_names_what_is_no_scenario_and_what_shares_a_name() {
        let repository = Repository::new("walk", &[]);
        let found = walk(&repository.0).expect("one scenario");
        assert_eq!(found.len(), 1);
        let features = repository.0.join(ROOTS[0]);
        let keys = features.join("caret").join("scenarios").join("keys");
        assert_eq!(found[0].folder(), keys);
        repository.write("extensions/builtin/b/scenarios/keys.scenario", SCENARIO);
        repository.write("extensions/builtin/b/scenarios/bad.scenario", "x");
        let problems = walk(&repository.0).expect_err("two problems");
        assert_eq!(problems.len(), 2);
        let builtin = repository
            .0
            .join("extensions/builtin")
            .join("b")
            .join("scenarios");
        let bad = builtin.join("bad.scenario");
        let ours = keys.with_extension("scenario");
        let theirs = builtin.join("keys.scenario");
        assert_eq!(
            problems,
            [
                format!(
                    "{}: line 1: \"x\" says nothing after its first word",
                    bad.display()
                ),
                format!("{} and {} share a name", ours.display(), theirs.display()),
            ]
        );
    }
}
