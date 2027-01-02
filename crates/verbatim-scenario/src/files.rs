//! The walk that finds every scenario, and the checks on the files beside it, which
//! `cargo xtask ci` runs on every host.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use verbatim_themes::{MANIFEST, parse_theme};

use crate::scenario::{Reference, Scenario};
use crate::speech::{self, Both, Expected, Steps};

/// The folder of Core's features, from the repository's root.
pub const CORE_FEATURES: &str = "crates/deterministic/verbatim-core/src/features";

/// The folders whose features hold scenarios, from the repository's root.
const ROOTS: [&str; 2] = [CORE_FEATURES, "extensions/builtin"];

/// What Verbatim says, in a scenario's folder.
pub const SNAPSHOT: &str = "snapshot.txt";
/// What NVDA said.
pub const NVDA: &str = "nvda.txt";

/// A scenario and where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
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

    /// The folder of the theme it runs with; none for the default theme.
    #[must_use]
    pub fn theme(&self) -> Option<PathBuf> {
        let name = self.scenario.theme.as_ref()?;
        Some(self.beside.join(name))
    }

    /// The scenario's snapshot; none while it has none.
    ///
    /// # Errors
    ///
    /// Its file cannot be read or is no snapshot, naming it.
    pub fn snapshot(&self) -> Result<Option<Steps<Expected>>, String> {
        let mut problems = Vec::new();
        let folder = self.folder();
        let snapshot = read(&folder, SNAPSHOT, speech::parse_snapshot, &mut problems);
        match problems.pop() {
            Some(problem) => Err(format!("{}: {problem}", folder.display())),
            None => Ok(snapshot),
        }
    }
}

/// Every scenario under `root`, sorted by path.
///
/// # Errors
///
/// Returns every folder of features that is missing or cannot be read, every scenario
/// file under one that is in no feature's `scenarios` folder, every file that is no
/// valid scenario, and every two that share a name.
pub fn walk(root: &Path) -> Result<Vec<Found>, Vec<String>> {
    let (mut files, mut problems) = (Vec::new(), Vec::new());
    for parent in ROOTS {
        let features = root.join(parent);
        let all = scenario_files(&features).map_err(|error| vec![error])?;
        let (placed, stray): (Vec<_>, Vec<_>) =
            (all.into_iter()).partition(|path| is_a_features(&features, path));
        files.extend(placed);
        problems.extend(stray.iter().map(|path| {
            format!(
                "{}: it belongs in the folder scenarios of a feature, itself in {}",
                path.display(),
                features.display()
            )
        }));
    }
    files.sort();
    let mut found = Vec::new();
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

/// Whether the scenario's file `path` is `<features>/<feature>/scenarios/<file>`.
fn is_a_features(features: &Path, path: &Path) -> bool {
    let scenarios = path.parent().filter(|folder| folder.ends_with("scenarios"));
    let holds = scenarios.and_then(|folder| folder.parent()?.parent());
    holds == Some(features)
}

/// Every scenario's file under `folder`, however deep.
fn scenario_files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for path in entries(folder)? {
        if path.is_dir() {
            found.extend(scenario_files(&path)?);
        } else if path.extension().is_some_and(|name| name == "scenario") {
            found.push(path);
        }
    }
    Ok(found)
}

/// What the folder at `path` holds.
fn entries(path: &Path) -> Result<Vec<PathBuf>, String> {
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
    let theme = found.theme().and_then(|theme| check_theme(&theme).err());
    problems.extend(theme.map(|problem| format!("theme {problem}")));
    problems
}

/// `folder` holds a theme's manifest, with nothing in it that Verbatim would
/// pass over. A sound file it lacks is no finding: a scenario may show that.
fn check_theme(folder: &Path) -> Result<(), String> {
    let path = folder.join(MANIFEST);
    let (_, problems) = fs::read_to_string(&path)
        .map_err(|error| error.to_string())
        .and_then(|text| parse_theme(&text).map_err(|error| error.to_string()))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    problems.first().map_or(Ok(()), |problem| {
        Err(format!("{}: {problem}", path.display()))
    })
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

/// Checks the files in the scenario's folder, which has NVDA's speech as
/// soon as it has any file.
fn check_folder(root: &Path, found: &Found) -> Vec<String> {
    let scenario = &found.scenario;
    let folder = found.folder();
    let mut problems = Vec::new();
    let nvda = read(&folder, NVDA, speech::parse_nvda, &mut problems);
    let snapshot = read(&folder, SNAPSHOT, speech::parse_snapshot, &mut problems);
    let recorded = [NVDA];
    let has = |name: &&str| folder.join(name).exists();
    match scenario.reference {
        // NVDA's speech comes as soon as any file does.
        Reference::Nvda if has(&SNAPSHOT) || recorded.iter().any(has) => {
            let missing = recorded.iter().filter(|name| !has(name));
            problems.extend(missing.map(|name| format!("{name} is missing")));
        }
        Reference::Nvda => {}
        // NVDA runs no such scenario, so its snapshot stands alone.
        Reference::None(_) => {
            let foreign = recorded.iter().filter(|name| has(name));
            problems.extend(
                foreign.map(|name| format!("{name}: NVDA runs no reference none scenario")),
            );
        }
    }
    if let Some(nvda) = &nvda {
        problems.extend(check_headings(NVDA, scenario, nvda));
    }
    let snapshot_steps = snapshot.as_ref().map(|snapshot| &snapshot[..]);
    if let Some(steps) = snapshot_steps {
        problems.extend(check_headings(SNAPSHOT, scenario, steps));
    }
    if problems.is_empty() {
        let steps = snapshot_steps
            .into_iter()
            .flatten()
            .zip(nvda.iter().flatten());
        problems.extend(steps.filter_map(|((heading, expected), (_, nvda))| {
            let error = check_differs(root, expected, nvda).err()?;
            Some(format!("{heading}: {error}"))
        }));
    }
    problems
}

fn check_headings<T>(name: &str, scenario: &Scenario, steps: &[(String, T)]) -> Option<String> {
    let headings = steps.iter().map(|(heading, _)| heading);
    let same = headings.eq(&scenario.headings());
    (!same).then(|| format!("{name}: its headings are not the scenario's steps"))
}

/// A step cites a parity entry exactly where Verbatim differs from NVDA in
/// one of its runs.
fn check_differs(root: &Path, snapshot: &Expected, nvda: &Both) -> Result<(), String> {
    match (snapshot.speech != *nvda, &snapshot.differs) {
        (false, None) => Ok(()),
        (true, Some(entry)) => entry_exists(root, entry),
        (true, None) => Err("it differs from NVDA's and cites no parity entry".to_owned()),
        (false, Some(entry)) => Err(format!("it is NVDA's speech, so {entry} explains nothing")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let feature = format!("{CORE_FEATURES}/caret/scenarios");
            repository.write(&format!("{feature}/keys.scenario"), SCENARIO);
            repository.write(&format!("{feature}/words.txt"), "a b");
            repository.write("docs/parity/text.md", "# Text\n\n## The caret\n");
            // A feature with no scenarios.
            repository.write("extensions/builtin/a/extension.toml", "");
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

    fn folder(snapshot: &str, nvda: &str) -> Vec<(&'static str, String)> {
        let steps = |said| format!("step 1: press leftarrow\nnothing\nstep 2: press a\n{said}\n");
        vec![(SNAPSHOT, steps(snapshot)), (NVDA, steps(nvda))]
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

    /// Nothing said before the first step is compared, so a snapshot holds
    /// no opening.
    #[test]
    fn a_snapshot_holds_no_opening() {
        let mut files = folder("say a", "say a");
        files[0].1 = format!("opening\nsay keys\n{}", files[0].1);
        assert_eq!(
            findings("opening", &files),
            ["keys: snapshot.txt: \"opening\" comes before any step"]
        );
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

    /// A `reference none` scenario's snapshot stands with no NVDA run, and
    /// one with any of NVDA's files is refused.
    #[test]
    fn a_reference_none_scenario_has_its_snapshot_alone() {
        let repository = Repository::new("none", &[]);
        let feature = format!("{CORE_FEATURES}/caret/scenarios");
        let scenario = format!("reference none no counterpart in NVDA\n{SCENARIO}");
        repository.write(&format!("{feature}/keys.scenario"), &scenario);
        let snapshot = "step 1: press leftarrow\nnothing\nstep 2: press a\nsay a\n";
        repository.write(&format!("{feature}/keys/{SNAPSHOT}"), snapshot);
        assert_eq!(repository.findings(), Vec::<String>::new());
        repository.write(&format!("{feature}/keys/{NVDA}"), snapshot);
        assert_eq!(
            repository.findings(),
            ["keys: nvda.txt: NVDA runs no reference none scenario"]
        );
    }

    #[test]
    fn a_theme_is_a_folder_beside_the_scenario_with_a_sound_manifest() {
        let repository = Repository::new("theme", &[]);
        let feature = format!("{CORE_FEATURES}/caret/scenarios");
        let scenario = format!("reference none no themes in NVDA\ntheme loud\n{SCENARIO}");
        repository.write(&format!("{feature}/keys.scenario"), &scenario);
        let finding = |error: &str| {
            let found = repository.findings().join("\n");
            assert!(found.starts_with("keys: theme "), "{found}");
            assert!(found.contains("loud") && found.contains(error), "{found}");
        };
        finding("theme.toml");
        let manifest = format!("{feature}/loud/{MANIFEST}");
        repository.write(&manifest, "id = 3");
        finding("string");
        let role = "id = \"loud\"\n[indications.role-buton]\nreport = \"off\"\n";
        repository.write(&manifest, role);
        finding("role-buton");
        // A sound that is nowhere is what a scenario may be of.
        let button = "[indications.role-button]\nreport = \"sound\"\nsound = \"none.wav\"\n";
        repository.write(&manifest, &format!("id = \"loud\"\n{button}"));
        assert_eq!(repository.findings(), Vec::<String>::new());
    }

    #[test]
    fn a_missing_or_foreign_file_is_found() {
        let mut files = folder("say a", "say a");
        files.remove(1);
        assert_eq!(findings("missing", &files), ["keys: nvda.txt is missing"]);
        let mut files = folder("say a", "say a");
        files[1].1 = "step 2: press a\nsay a\n".to_owned();
        assert_eq!(
            findings("headings", &files),
            ["keys: nvda.txt: its headings are not the scenario's steps"]
        );
    }

    /// A scenario that a move of its feature takes out of the walk's reach is named, and
    /// so is a folder of features that is gone.
    #[test]
    fn the_walk_names_a_scenario_out_of_its_place_and_a_missing_folder() {
        for stray in ["focus/caret/scenarios", "caret", "caret/scenarios/keys", ""] {
            let repository = Repository::new("stray", &[]);
            let features = repository.0.join(CORE_FEATURES);
            repository.write(&format!("{CORE_FEATURES}/{stray}/b.scenario"), SCENARIO);
            let problems = walk(&repository.0).expect_err("a stray scenario");
            let [problem] = &problems[..] else {
                panic!("{stray}: {problems:?}");
            };
            let path = features.join(stray).join("b.scenario");
            let named = Path::new(problem.split(": it belongs").next().expect("a path"));
            assert_eq!(named, path, "{problem}");
        }
        let repository = Repository::new("gone", &[]);
        let builtin = repository.0.join("extensions/builtin");
        fs::remove_dir_all(&builtin).expect("removes it");
        let problems = walk(&repository.0).expect_err("a missing folder");
        assert!(
            matches!(&problems[..], [one] if one.starts_with(&builtin.display().to_string())),
            "{problems:?}"
        );
    }

    #[test]
    fn the_walk_names_what_is_no_scenario_and_what_shares_a_name() {
        let repository = Repository::new("walk", &[]);
        let found = walk(&repository.0).expect("one scenario");
        assert_eq!(found.len(), 1);
        let features = repository.0.join(CORE_FEATURES);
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
