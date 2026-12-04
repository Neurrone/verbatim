//! The check of every recorded world in the repository: it loads in the
//! current format and holds nothing private (`verbatim_world::private`,
//! Claude, 2026-12-04).

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::process::Command;

/// Checks each world that is committed or waits to be.
///
/// # Errors
///
/// The findings, or why the files could not be read.
pub fn check(root: &Path) -> Result<(), String> {
    let listed = Command::new("git")
        .args(["ls-files", "-z", "--cached", "--others"])
        .arg("--exclude-standard")
        .current_dir(root)
        .output()
        .map_err(|error| format!("git could not list the worlds: {error}"))?;
    if !listed.status.success() {
        return Err(String::from_utf8_lossy(&listed.stderr).into_owned());
    }
    let mut findings = Vec::new();
    let listed = String::from_utf8_lossy(&listed.stdout);
    for path in listed.split_terminator('\0') {
        let failed = |error| format!("{path}: {error}");
        let file = root.join(path);
        // A file being deleted is still listed, as is a submodule's folder.
        if file.is_file() && is_world(&file).map_err(failed)? {
            let text = std::fs::read_to_string(file).map_err(failed)?;
            findings.extend(found(path, &text));
        }
    }
    if findings.is_empty() {
        return Ok(());
    }
    Err(findings.join("\n"))
}

/// What every world starts with, whatever its file is called.
const START: &[u8] = br#"{"header":"#;

fn is_world(file: &Path) -> std::io::Result<bool> {
    let mut start = Vec::new();
    let mut file = File::open(file)?.take(START.len() as u64);
    file.read_to_end(&mut start)?;
    Ok(start == START)
}

/// Why a world may not stay.
fn found(path: &str, text: &str) -> Vec<String> {
    match verbatim_world::private(text, &[]) {
        Ok(found) => {
            let found = found.iter();
            let found = found.map(|(line, what)| format!("{path}:{line}: {what}"));
            found.collect()
        }
        Err(error) => vec![format!("{path}: {error}")],
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{found, is_world};

    const WORLD: &str = include_str!("../../crates/verbatim-world/tests/worlds/notepad.jsonl");

    #[test]
    fn a_private_or_unreadable_world_is_found_and_another_file_is_not() {
        assert_eq!(found("a", WORLD), Vec::<String>::new());
        let private = WORLD.replace(r"C:\\notepad.exe", r"C:\\Users\\someone\\notepad.exe");
        assert_eq!(found("a", &private).len(), 1);
        let old = WORLD.replace(r#""format":1"#, r#""format":0"#);
        assert_eq!(found("a", &old).len(), 1);
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let notepad = root.join("../crates/verbatim-world/tests/worlds/notepad.jsonl");
        assert!(is_world(&notepad).expect("a file"));
        assert!(!is_world(&root.join("Cargo.toml")).expect("a file"));
    }
}
