//! The port list's check, part of `cargo xtask docs`: the committed list of
//! what NVDA's source holds is the one its generator makes from the pinned
//! source, and each ruling names an item of it.
//!
//! The `nvda/` submodule is not checked out on GitHub's runners, so the list
//! is not made again here. `generate.py` writes `stamp.txt` with the commit it
//! read and the Git hashes of itself and of the list, and those are compared
//! with the commit the index pins and the files as they stand.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::Command;

/// The list's folder.
const FOLDER: &str = "docs/porting/port-list";

/// What makes the list again.
const COMMAND: &str = "python -I docs/porting/port-list/generate.py";

/// Reads the port list under `root` and returns the violations.
pub fn check(root: &Path) -> Result<Vec<String>, String> {
    let read = |name: &str| {
        let path = root.join(FOLDER).join(name);
        fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let pinned = git(root, &["ls-files", "--stage", "--", "nvda"])?;
    let pin = pinned
        .split_whitespace()
        .nth(1)
        .ok_or("the index pins no commit of nvda")?;
    let mut made_from = vec![format!("nvda {pin}")];
    for name in ["generate.py", "items.tsv"] {
        let hash = git(root, &["hash-object", &format!("{FOLDER}/{name}")])?;
        made_from.push(format!("{name} {}", hash.trim()));
    }
    let mut violations = stale(&read("stamp.txt")?, &made_from);
    violations.extend(rulings(
        &read("items.tsv")?,
        &read("rulings.tsv")?,
        |phase| root.join(format!("docs/roadmap/{phase}.md")).is_file(),
    ));
    Ok(violations)
}

/// Runs git in `root` and returns what it printed.
fn git(root: &Path, arguments: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(root)
        .output()
        .map_err(|error| format!("git did not start: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            arguments.join(" "),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    String::from_utf8(output.stdout).map_err(|error| error.to_string())
}

/// A violation for each line of the stamp that differs from what the list
/// would be made from now.
fn stale(stamp: &str, made_from: &[String]) -> Vec<String> {
    made_from
        .iter()
        .filter(|now| !stamp.lines().any(|then| then == now.as_str()))
        .filter_map(|now| now.split(' ').next())
        .map(|changed| {
            format!("{FOLDER}/stamp.txt: {changed} changed since the list was made: run {COMMAND}")
        })
        .collect()
}

/// A violation for each row of `rulings.tsv` that names no item, repeats one,
/// or holds a value the list's readme does not allow.
fn rulings(items: &str, rulings: &str, is_phase: impl Fn(&str) -> bool) -> Vec<String> {
    let listed: HashSet<[&str; 3]> = items.lines().skip(1).filter_map(key).collect();
    let mut seen = HashSet::new();
    let mut violations = Vec::new();
    for (index, line) in rulings.lines().enumerate().skip(1) {
        let mut report = |what: &str| {
            violations.push(format!("{FOLDER}/rulings.tsv:{}: {what}", index + 1));
        };
        let columns: Vec<&str> = line.split('\t').collect();
        let &[kind, file, name, phase, ruling, reason] = columns.as_slice() else {
            report("a row has six columns");
            continue;
        };
        if !listed.contains(&[kind, file, name]) {
            report(
                "names no item of items.tsv: move the ruling to the item's new name, or delete it if NVDA dropped the item",
            );
        }
        if !seen.insert([kind, file, name]) {
            report("rules on an item a second time");
        }
        if !phase.is_empty() && !is_phase(phase) {
            report("names a phase with no file under docs/roadmap");
        }
        if !["", "core", "extension", "out"].contains(&ruling) {
            report("a ruling is core, extension or out, or is empty");
        }
        if ruling == "out" && reason.is_empty() {
            report("an item ruled out needs a reason");
        }
    }
    violations
}

/// A row's kind, file and name, which identify its item.
fn key(line: &str) -> Option<[&str; 3]> {
    let mut columns = line.split('\t');
    Some([columns.next()?, columns.next()?, columns.next()?])
}

#[cfg(test)]
mod tests {
    use super::*;

    const ITEMS: &str = "kind\tfile\tname\tlines\tform\tdetail\n\
                         script\ta.py\tA.script_x\t3\t\t\n\
                         setting\tb.py\tc.d\t4\t\tboolean()\n";

    fn made_from(pin: &str) -> [String; 2] {
        [format!("nvda {pin}"), "items.tsv 2".to_owned()]
    }

    fn ruled(rows: &str) -> Vec<String> {
        let table = format!("kind\tfile\tname\tphase\truling\treason\n{rows}");
        rulings(ITEMS, &table, |phase| phase == "browse")
    }

    #[test]
    fn a_stamp_of_the_current_source_is_no_violation() {
        assert_eq!(
            stale("nvda 1\nitems.tsv 2\n", &made_from("1")),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_moved_pin_is_a_violation() {
        assert_eq!(
            stale("nvda 1\nitems.tsv 2\n", &made_from("3")),
            [
                "docs/porting/port-list/stamp.txt: nvda changed since the list was made: run python -I docs/porting/port-list/generate.py"
            ]
        );
    }

    #[test]
    fn rulings_on_listed_items_are_no_violation() {
        assert_eq!(
            ruled(
                "script\ta.py\tA.script_x\tbrowse\t\t\nsetting\tb.py\tc.d\t\tout\tnot on Windows 11\n"
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn each_wrong_ruling_is_reported_with_its_line() {
        assert_eq!(
            ruled(
                "script\ta.py\tA.script_gone\t\tcore\t\n\
                 script\ta.py\tA.script_x\tnone\tlater\t\n\
                 script\ta.py\tA.script_x\t\tout\t\n\
                 setting\tb.py\tc.d\n"
            ),
            [
                "docs/porting/port-list/rulings.tsv:2: names no item of items.tsv: move the ruling to the item's new name, or delete it if NVDA dropped the item",
                "docs/porting/port-list/rulings.tsv:3: names a phase with no file under docs/roadmap",
                "docs/porting/port-list/rulings.tsv:3: a ruling is core, extension or out, or is empty",
                "docs/porting/port-list/rulings.tsv:4: rules on an item a second time",
                "docs/porting/port-list/rulings.tsv:4: an item ruled out needs a reason",
                "docs/porting/port-list/rulings.tsv:5: a row has six columns",
            ]
        );
    }
}
