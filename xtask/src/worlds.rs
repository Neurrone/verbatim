//! The check of every recorded world in the repository: it loads in the
//! current format (Claude, 2026-12-04). `cargo xtask worlds` runs it alone,
//! and `cargo xtask worlds --convert` first carries every world of the
//! format before the current one into it, once, as the corpus ruling asks
//! (`docs/design/rewrite/design.md`, "World capture"; Dickson, 2026-11-28).

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use verbatim_world::World;

/// `cargo xtask worlds [--convert]`.
pub fn run(args: &[String]) -> ExitCode {
    let root = crate::workspace_root();
    let convert = match args {
        [] => false,
        [flag] if flag == "--convert" => true,
        _ => {
            eprintln!("usage: cargo xtask worlds [--convert]");
            return ExitCode::from(2);
        }
    };
    if convert {
        match convert_all(root) {
            Ok(count) => println!("xtask worlds: {count} worlds converted"),
            Err(error) => {
                eprintln!("xtask worlds: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    match check(root) {
        Ok(()) => {
            println!("xtask worlds: every world loads");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("xtask worlds: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Checks each world that is committed or waits to be.
///
/// # Errors
///
/// The findings, or why the files could not be read.
pub fn check(root: &Path) -> Result<(), String> {
    let mut findings = Vec::new();
    for (path, file) in worlds(root)? {
        let text = std::fs::read_to_string(file).map_err(|error| format!("{path}: {error}"))?;
        findings.extend(found(&path, &text));
    }
    if findings.is_empty() {
        return Ok(());
    }
    Err(findings.join("\n"))
}

/// Each world that is committed or waits to be, by its path in the tree and
/// on disk.
fn worlds(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let listed = Command::new("git")
        .args(["ls-files", "-z", "--cached", "--others"])
        .arg("--exclude-standard")
        .current_dir(root)
        .output()
        .map_err(|error| format!("git could not list the worlds: {error}"))?;
    if !listed.status.success() {
        return Err(String::from_utf8_lossy(&listed.stderr).into_owned());
    }
    let mut worlds = Vec::new();
    let listed = String::from_utf8_lossy(&listed.stdout);
    for path in listed.split_terminator('\0') {
        let failed = |error| format!("{path}: {error}");
        let file = root.join(path);
        // A file being deleted is still listed, as is a submodule's folder.
        if file.is_file() && is_world(&file).map_err(failed)? {
            worlds.push((path.to_owned(), file));
        }
    }
    Ok(worlds)
}

/// What every world starts with, whatever its file is called.
const START: &[u8] = br#"{"header":"#;

fn is_world(file: &Path) -> std::io::Result<bool> {
    let mut start = Vec::new();
    let mut file = File::open(file)?.take(START.len() as u64);
    file.read_to_end(&mut start)?;
    Ok(start == START)
}

/// Why a world does not load.
fn found(path: &str, text: &str) -> Option<String> {
    let error = World::load(text).err()?;
    Some(format!("{path}: {error}"))
}

/// Converts every world of format 1, answering how many there were.
fn convert_all(root: &Path) -> Result<usize, String> {
    let mut converted = 0;
    for (path, file) in worlds(root)? {
        let failed = |error| format!("{path}: {error}");
        let text = std::fs::read_to_string(&file).map_err(failed)?;
        if let Some(text) = converted_from_1(&text) {
            std::fs::write(&file, text).map_err(failed)?;
            converted += 1;
        }
    }
    Ok(converted)
}

/// What a world of format 1 starts with.
const FORMAT_1: &str = r#"{"header":{"format":1,"#;

/// A world of format 1 in format 2, none for any other: its header's version
/// alone changes. Format 2 changes only what a held step's lines and the
/// header's defaults mean. A held step of format 1 was read throughout, and
/// format 2's rule for it can only turn an answer into a miss, never a miss
/// into an answer; and its defaults are facts its recorder read. So its
/// other lines stay as they are. This one-way function is deleted at the
/// next format change.
fn converted_from_1(text: &str) -> Option<String> {
    let rest = text.strip_prefix(FORMAT_1)?;
    Some(format!(r#"{{"header":{{"format":2,{rest}"#))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{converted_from_1, found, is_world};

    const WORLD: &str = include_str!("../../crates/verbatim-world/tests/worlds/notepad.jsonl");

    #[test]
    fn an_unreadable_world_is_found_and_another_file_is_not() {
        assert_eq!(found("a", WORLD), None);
        let old = WORLD.replace(r#""format":2"#, r#""format":0"#);
        assert!(found("a", &old).is_some());
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let notepad = root.join("../crates/verbatim-world/tests/worlds/notepad.jsonl");
        assert!(is_world(&notepad).expect("a file"));
        assert!(!is_world(&root.join("Cargo.toml")).expect("a file"));
    }

    #[test]
    fn a_world_of_format_1_changes_only_its_headers_version() {
        let old = WORLD.replacen(r#""format":2"#, r#""format":1"#, 1);
        assert!(found("a", &old).is_some());
        let converted = converted_from_1(&old).expect("a world of format 1");
        assert_eq!(converted, WORLD);
        assert_eq!(found("a", &converted), None);
        let (old_lines, new_lines) = (old.split('\n'), converted.split('\n'));
        let changed = old_lines.zip(new_lines).filter(|(old, new)| old != new);
        assert_eq!(changed.count(), 1, "the header alone");
        assert_eq!(converted_from_1(WORLD), None, "one in format 2 is left");
    }
}
