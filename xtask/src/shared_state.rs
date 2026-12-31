//! The `cargo xtask ci` ratchet on shared state (CLAUDE.md, "Design
//! principles": one owner and one representation per fact): every
//! declaration of product code whose type names an atomic, a cell, a lock
//! or a once-initialized value is listed by its file and name in the
//! committed baseline, `xtask/ownership-baseline/shared-state.txt`.
//!
//! A new one fails the run, because a flag or a lock beside the record that
//! owns a fact is how a copy of that fact is usually kept. The check writes
//! everything else into the baseline itself: a declaration
//! gone, one of the same name moved to another file of its crate, and one
//! that takes the place of another in its file, such as a renamed one, which it
//! names, old and new, since the new one may be no rename and the old one's
//! reason not its own. `cargo xtask ownership` passes then; `cargo xtask check`
//! and `ci` fail, so that the list is committed before a push. On
//! GitHub, where nothing written is kept, a baseline to be rewritten
//! fails too, since a list that names what is gone would let the next new
//! one through. `cargo xtask ownership --update-baseline` adds the new ones
//! too, and a rewrite keeps each entry's `#` lines.
//!
//! Product code is every crate's `src` folder but [`EXCLUDED`]'s, its
//! `#[cfg(test)]` items and test modules in files of their own left out;
//! `tests`, `benches` and `examples` folders are outside `src`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::items::{Declaration, crate_sources, items, product_code, statics, words};

/// The baseline, from the workspace root.
pub(crate) const BASELINE: &str = "xtask/ownership-baseline/shared-state.txt";

/// The workspace's crates whose code is not product code: the test
/// harness and its agent, the stand-ins tests drive (`mockapp`, the
/// simulated terminal, the test console), the
/// fault points compiled only into tests, the developer tools (the
/// inspection CLI, the event recorder, the trace reader), and the
/// generated workspace-hack crate. `uia-facts` is a workspace of its own.
pub(crate) const EXCLUDED: [&str; 12] = [
    "mockapp",
    "verbatim-agent",
    "verbatim-e2e",
    "verbatim-e2e-commands",
    "verbatim-matrix-scan",
    "verbatim-term-sim",
    "verbatim-test-console",
    "verbatim-faults",
    "verbatim-inspect",
    "verbatim-event-record",
    "verbatim-trace-waits",
    "workspace-hack",
];

/// The type names counted as shared state, matched as whole identifiers;
/// any identifier starting `Atomic` is counted as well. `Lock` is an
/// outpost's lock, and `CheckedLock` the checked lock of `verbatim-win32`'s `held_locks`.
const SHARED: [&str; 9] = [
    "Cell",
    "RefCell",
    "Mutex",
    "RwLock",
    "OnceLock",
    "OnceCell",
    "LazyLock",
    "Lock",
    "CheckedLock",
];

/// Whether the type `ty` names shared state. `props::Cell`, a grid's cell in
/// the property table, is none.
pub(crate) fn is_shared(ty: &str) -> bool {
    words(&ty.replace("props::Cell", ""))
        .any(|word| word.starts_with("Atomic") || SHARED.contains(&word))
}

/// The declarations of shared state in `source`: fields, variants' fields
/// and statics, in line order.
pub(crate) fn shared_declarations(source: &str) -> Vec<Declaration> {
    let code = product_code(source);
    let mut found: Vec<Declaration> = items(&code)
        .into_iter()
        .flat_map(|item| item.fields)
        .chain(statics(&code))
        .filter(|declaration| is_shared(&declaration.ty))
        .collect();
    found.sort_by_key(|declaration| declaration.line);
    found
}

/// Every product file with shared state under `root`, by path, with its
/// declarations.
fn current(root: &Path) -> Result<BTreeMap<String, Vec<Declaration>>, String> {
    let mut found = BTreeMap::new();
    for name in crate_names(root)? {
        if EXCLUDED.contains(&name.as_str()) {
            continue;
        }
        for (path, source) in crate_sources(root, &name)? {
            let declarations = shared_declarations(&source);
            if !declarations.is_empty() {
                found.insert(path, declarations);
            }
        }
    }
    Ok(found)
}

/// The names of the folders under each of
/// [`crate::waits::CRATE_FOLDERS`].
pub(crate) fn crate_names(root: &Path) -> Result<Vec<String>, String> {
    use crate::waits::CRATE_FOLDERS;
    let mut names = Vec::new();
    for folder in CRATE_FOLDERS {
        let path = root.join(folder);
        if !path.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&path).map_err(|error| format!("{}: {error}", path.display()))? {
            let entry = entry.map_err(|error| format!("{}: {error}", path.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let holds_crates = CRATE_FOLDERS.contains(&format!("{folder}/{name}").as_str());
            if entry.path().is_dir() && !holds_crates {
                names.push(name);
            }
        }
    }
    names.sort();
    Ok(names)
}

/// A parsed baseline: its header, the `#` lines before the first entry and
/// the blank line after them, and each file's entry.
#[derive(Debug, Default, PartialEq, Eq)]
struct Baseline {
    header: Vec<String>,
    entries: BTreeMap<String, Entry>,
}

/// One file's declarations in the baseline.
#[derive(Debug, Default, PartialEq, Eq)]
struct Entry {
    /// The `#` lines just above it.
    comments: Vec<String>,
    /// Its declarations' keys ([`Declaration::key`]), sorted.
    keys: Vec<String>,
}

/// The keys of `declarations`, sorted.
fn keys(declarations: &[Declaration]) -> Vec<String> {
    let mut keys: Vec<String> = declarations.iter().map(Declaration::key).collect();
    keys.sort();
    keys
}

/// Parses the baseline's text; a line that is neither a comment, blank,
/// nor `path: key, key` is an error.
fn parse_baseline(text: &str) -> Result<Baseline, String> {
    let mut baseline = Baseline::default();
    let mut comments = Vec::new();
    let mut in_header = true;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim_end();
        if line.starts_with('#') {
            comments.push(line.to_owned());
            continue;
        }
        if line.is_empty() {
            if in_header {
                baseline.header.append(&mut comments);
                in_header = false;
            }
            continue;
        }
        in_header = false;
        let Some((path, keys)) = line.split_once(": ") else {
            return Err(format!(
                "{BASELINE}:{}: `{line}` is not `path: declaration, declaration`",
                index + 1
            ));
        };
        let entry = Entry {
            comments: std::mem::take(&mut comments),
            keys: keys.split(", ").map(str::to_owned).collect(),
        };
        if baseline.entries.insert(path.to_owned(), entry).is_some() {
            return Err(format!(
                "{BASELINE}:{}: `{path}` is listed twice",
                index + 1
            ));
        }
    }
    if in_header {
        baseline.header.append(&mut comments);
    }
    Ok(baseline)
}

/// The baseline's text.
fn write_baseline(baseline: &Baseline) -> String {
    let mut text = String::new();
    for line in &baseline.header {
        let _ = writeln!(text, "{line}");
    }
    if !baseline.header.is_empty() {
        text.push('\n');
    }
    for (path, entry) in &baseline.entries {
        for comment in &entry.comments {
            let _ = writeln!(text, "{comment}");
        }
        let _ = writeln!(text, "{path}: {}", entry.keys.join(", "));
    }
    text
}

/// The code held to the baseline.
struct Judged<'a> {
    /// The new declarations, each with its file.
    new: Vec<(&'a str, &'a Declaration)>,
    /// Those that take the place of one their file no longer has.
    replaced: Vec<Replaced<'a>>,
    /// The baseline of the code as it is, the new ones in it. An entry keeps
    /// its `#` lines, and one whose file has none left gives them to the files
    /// its declarations moved to.
    baseline: Baseline,
}

/// A declaration taken as another's new form.
struct Replaced<'a> {
    path: &'a str,
    /// The key of the one gone.
    old: String,
    /// The key of the one in its place.
    new: String,
}

/// What a check does with a baseline to be rewritten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stale {
    /// Writes nothing and fails: nothing written is kept.
    Refused,
    /// Rewrites it and fails, so that it is committed before a push.
    WrittenAndFailed,
    /// Rewrites it and passes.
    Written,
}

/// The crate of the file `path`, its path up to its `src` folder.
fn crate_of(path: &str) -> &str {
    path.split_once("/src/").map_or(path, |(krate, _)| krate)
}

/// Holds `current` to `baseline`. A declaration is not new when its file's
/// entry has its key, when the entry of another file of its crate has the key
/// and that file no longer the declaration, or when it takes the place of
/// one its own file no longer has.
fn judge<'a>(baseline: &Baseline, current: &'a BTreeMap<String, Vec<Declaration>>) -> Judged<'a> {
    // What each entry has that its file no longer does.
    let mut gone: BTreeMap<&str, Vec<&str>> = baseline
        .entries
        .iter()
        .map(|(path, entry)| {
            let keys = entry.keys.iter().map(String::as_str).collect();
            (path.as_str(), keys)
        })
        .collect();
    let mut unlisted = Vec::new();
    for (path, declarations) in current {
        for declaration in declarations {
            let listed = gone.get_mut(path.as_str());
            if !listed.is_some_and(|listed| take(listed, &declaration.key())) {
                unlisted.push((path.as_str(), declaration));
            }
        }
    }
    let mut moved_from: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    unlisted.retain(|(path, declaration)| {
        let from = gone.iter_mut().find_map(|(from, gone)| {
            let moved = crate_of(from) == crate_of(path) && take(gone, &declaration.key());
            moved.then_some(*from)
        });
        if let Some(from) = from {
            moved_from.entry(path).or_default().insert(from);
        }
        from.is_none()
    });
    let mut replaced = Vec::new();
    unlisted.retain(|(path, declaration)| {
        let old = gone.get_mut(path).and_then(Vec::pop);
        if let Some(old) = old {
            replaced.push(Replaced {
                path,
                old: old.to_owned(),
                new: declaration.key(),
            });
        }
        old.is_none()
    });

    let mut entries = BTreeMap::new();
    for (path, declarations) in current {
        let mut comments = Vec::new();
        for from in moved_from.get(path.as_str()).into_iter().flatten() {
            if !current.contains_key(*from)
                && let Some(entry) = baseline.entries.get(*from)
            {
                comments.extend(entry.comments.iter().cloned());
            }
        }
        if let Some(entry) = baseline.entries.get(path) {
            comments.extend(entry.comments.iter().cloned());
        }
        let keys = keys(declarations);
        entries.insert(path.clone(), Entry { comments, keys });
    }
    Judged {
        new: unlisted,
        replaced,
        baseline: Baseline {
            header: baseline.header.clone(),
            entries,
        },
    }
}

/// Takes `key` out of `keys`, once; whether it was there.
fn take(keys: &mut Vec<&str>, key: &str) -> bool {
    let at = keys.iter().position(|each| *each == key);
    at.map(|at| keys.remove(at)).is_some()
}

/// The finding of the `new` declarations, written as instructions to whoever
/// reads the failed run.
fn finding(new: &[(&str, &Declaration)]) -> String {
    let mut found = format!("shared state that {BASELINE} does not list:\n");
    for (path, declaration) in new {
        let _ = writeln!(
            found,
            "  {path}:{}: {}: {}",
            declaration.line,
            declaration.key(),
            declaration.ty
        );
    }
    found.push_str(
        "A fact has one owner and one representation (CLAUDE.md, \"Design principles\"). Do not keep a flag, cell, lock or once-value beside the record that owns the fact: read the fact from its owner, pass it in the call or message that needs it, or make it a variant of the owner's one state value. A genuinely new handle, one that is itself the hand-off between threads and copies no fact, is added in the same commit by `cargo xtask ownership --update-baseline`, with a `# reason` line above its file's entry saying why the hand-off cannot be removed.",
    );
    found
}

/// Runs the ratchet from the workspace root `root`: the finding of what is
/// new as the error, or what it wrote into the baseline. `stale` says what a
/// baseline to be rewritten does.
pub fn check(root: &Path, stale: Stale) -> Result<String, String> {
    let path = root.join(BASELINE);
    let text = fs::read_to_string(&path).map_err(|error| format!("{BASELINE}: {error}"))?;
    let baseline = parse_baseline(&text)?;
    let current = current(root)?;
    let judged = judge(&baseline, &current);
    if !judged.new.is_empty() {
        return Err(finding(&judged.new));
    }
    if judged.baseline == baseline {
        return Ok(String::new());
    }
    if stale == Stale::Refused {
        return Err(format!(
            "{BASELINE} lists shared state that has moved or gone: run `cargo xtask ownership`, which rewrites it, and commit it"
        ));
    }
    fs::write(&path, write_baseline(&judged.baseline))
        .map_err(|error| format!("{BASELINE}: {error}"))?;
    let replaced = replacements(&judged.replaced);
    match stale {
        Stale::Refused | Stale::WrittenAndFailed => Err(format!(
            "shared state has moved or gone, so {BASELINE} is rewritten: commit it and run this again{replaced}"
        )),
        Stale::Written => Ok(format!(
            "shared state has moved or gone, so {BASELINE} is rewritten: commit it with the change{replaced}"
        )),
    }
}

/// What a rewrite says of each of `replaced`, by name; nothing of none.
fn replacements(replaced: &[Replaced<'_>]) -> String {
    let mut said = String::new();
    for Replaced { path, old, new } in replaced {
        let _ = write!(
            said,
            "; in {path}, {new} takes the place of {old}, so see that any `# reason` line there is true of it"
        );
    }
    said
}

/// Rewrites the baseline from the code under `root`, what is new too.
pub fn update(root: &Path) -> Result<String, String> {
    let path = root.join(BASELINE);
    let text = fs::read_to_string(&path).map_err(|error| format!("{BASELINE}: {error}"))?;
    let current = current(root)?;
    let judged = judge(&parse_baseline(&text)?, &current);
    fs::write(&path, write_baseline(&judged.baseline))
        .map_err(|error| format!("{BASELINE}: {error}"))?;
    let replaced = replacements(&judged.replaced);
    let mut report = format!("{BASELINE} is rewritten{replaced}");
    for (path, declaration) in judged.new {
        let _ = write!(
            report,
            "\nnew, so give {path}'s entry a `# reason` line: {}",
            declaration.key()
        );
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn current_of(files: &[(&str, &str)]) -> BTreeMap<String, Vec<Declaration>> {
        files
            .iter()
            .map(|(path, source)| ((*path).to_owned(), shared_declarations(source)))
            .filter(|(_, declarations)| !declarations.is_empty())
            .collect()
    }

    #[test]
    fn atomics_cells_locks_and_once_values_are_counted_and_other_types_are_not() {
        let source = "struct Notices {\n    property_changed: AtomicBool,\n    shared: Arc<Mutex<Vec<u8>>>,\n    cell: OnceLock<u8>,\n    held: Lock<Mailbox>,\n    reads: Arc<Reads>,\n    grid: props::Cell,\n    locked: Locked,\n}\nstatic STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);\nstatic NAMES: [&str; 1] = [\"a\"];\n";
        let keys: Vec<String> = shared_declarations(source)
            .iter()
            .map(Declaration::key)
            .collect();
        assert_eq!(
            keys,
            [
                "Notices.property_changed",
                "Notices.shared",
                "Notices.cell",
                "Notices.held",
                "static STARTED"
            ]
        );
    }

    const BEFORE: &str = "# The list.\n\n# The notices' hand-off.\ncrates/a/src/one.rs: A.one\ncrates/a/src/two.rs: B.one, B.two\n";

    /// The keys of what is new in `files` against [`BEFORE`], and the baseline
    /// written after.
    fn judged(files: &[(&str, &str)]) -> (Vec<String>, String) {
        let baseline = parse_baseline(BEFORE).unwrap();
        let current = current_of(files);
        let judged = judge(&baseline, &current);
        let new = judged
            .new
            .iter()
            .map(|(path, declaration)| format!("{path} {}", declaration.key()));
        (new.collect(), write_baseline(&judged.baseline))
    }

    const ONE: &str = "struct A {\n    one: AtomicBool,\n}\n";
    const TWO: &str = "struct B {\n    two: Cell<u8>,\n    one: AtomicBool,\n}\n";

    #[test]
    fn a_baseline_is_written_as_it_is_read() {
        let files = [("crates/a/src/one.rs", ONE), ("crates/a/src/two.rs", TWO)];
        assert_eq!(judged(&files), (Vec::new(), BEFORE.to_owned()));
    }

    /// A new handle is found in a listed file, in a new one, and when it has
    /// the name of one that stays, or of one gone from another crate.
    #[test]
    fn only_a_new_handle_is_found() {
        let more = "struct A {\n    one: AtomicBool,\n    two: Cell<u8>,\n}\n";
        for (files, new) in [
            (
                vec![("crates/a/src/one.rs", more), ("crates/a/src/two.rs", TWO)],
                "crates/a/src/one.rs A.two",
            ),
            (
                vec![
                    ("crates/a/src/one.rs", ONE),
                    ("crates/a/src/other.rs", ONE),
                    ("crates/a/src/two.rs", TWO),
                ],
                "crates/a/src/other.rs A.one",
            ),
            (
                vec![("crates/a/src/two.rs", TWO), ("crates/b/src/one.rs", ONE)],
                "crates/b/src/one.rs A.one",
            ),
        ] {
            assert_eq!(judged(&files).0, [new]);
        }
        let held = shared_declarations(more);
        let finding = finding(&[("crates/a/src/one.rs", &held[1])]);
        assert!(
            finding.starts_with(&format!(
                "shared state that {BASELINE} does not list:\n  crates/a/src/one.rs:3: A.two: Cell<u8>\nA fact has one owner"
            )),
            "{finding}"
        );
    }

    /// What moved to another file of its crate takes its file's reason along,
    /// what is gone leaves the list, and a renamed one takes the old one's
    /// place.
    #[test]
    fn a_move_a_fall_and_a_rename_are_written_and_not_found() {
        let renamed = "struct B {\n    three: Cell<u8>,\n}\n";
        let files = [
            ("crates/a/src/two.rs", renamed),
            ("crates/a/src/x/new.rs", ONE),
        ];
        assert_eq!(
            judged(&files),
            (
                Vec::new(),
                "# The list.\n\ncrates/a/src/two.rs: B.three\n# The notices' hand-off.\ncrates/a/src/x/new.rs: A.one\n"
                    .to_owned()
            )
        );
    }

    #[test]
    fn a_malformed_baseline_line_is_an_error() {
        assert_eq!(
            parse_baseline("a.rs 2\n"),
            Err(format!(
                "{BASELINE}:1: `a.rs 2` is not `path: declaration, declaration`"
            ))
        );
    }

    /// A rewrite is written here and refused where nothing written is kept.
    #[test]
    fn a_stale_baseline_is_written_refused_or_written_and_failed_and_a_new_handle_fails_either_way()
    {
        let temp = verbatim_test_temp::TempFolder::new("xtask-shared-state");
        let root = temp.path();
        let source = root.join("crates/a/src");
        fs::create_dir_all(&source).expect("the crate's folder");
        fs::create_dir_all(root.join("xtask/ownership-baseline")).expect("the baseline's folder");
        fs::write(root.join(BASELINE), BEFORE).expect("the baseline");
        fs::write(source.join("two.rs"), TWO).expect("the source");
        assert!(check(root, Stale::Refused).is_err_and(|error| error.contains("moved or gone")));
        assert_eq!(
            fs::read_to_string(root.join(BASELINE)).expect("the baseline"),
            BEFORE
        );
        assert!(check(root, Stale::Written).is_ok_and(|report| report.contains("is rewritten")));
        assert_eq!(check(root, Stale::Refused), Ok(String::new()));
        assert_eq!(
            fs::read_to_string(root.join(BASELINE)).expect("the baseline"),
            "# The list.\n\ncrates/a/src/two.rs: B.one, B.two\n"
        );
        fs::write(source.join("one.rs"), ONE).expect("the source");
        assert!(check(root, Stale::Written).is_err_and(|error| error.contains("one.rs:2: A.one")));
        assert!(update(root).is_ok_and(|report| report.contains("`# reason` line: A.one")));
        assert_eq!(check(root, Stale::Refused), Ok(String::new()));
        // `cargo xtask check` fails once it has rewritten the list, and the one
        // line it prints names what took another's place.
        let renamed = ONE.replace("one", "gate");
        fs::write(source.join("one.rs"), renamed).expect("the source");
        let error = check(root, Stale::WrittenAndFailed).expect_err("a list to commit");
        assert!(error.contains("commit it and run this again"), "{error}");
        assert!(
            error.contains("in crates/a/src/one.rs, A.gate takes the place of A.one"),
            "{error}"
        );
        assert_eq!(error.lines().count(), 1);
        assert_eq!(check(root, Stale::WrittenAndFailed), Ok(String::new()));
    }
}
