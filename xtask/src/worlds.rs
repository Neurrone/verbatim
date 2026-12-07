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

/// Converts every world of format 2, answering how many there were.
fn convert_all(root: &Path) -> Result<usize, String> {
    let mut converted = 0;
    for (path, file) in worlds(root)? {
        let failed = |error: String| format!("{path}: {error}");
        let text = std::fs::read_to_string(&file).map_err(|error| failed(error.to_string()))?;
        if let Some(text) = converted_from_2(&text).map_err(failed)? {
            std::fs::write(&file, text).map_err(|error| failed(error.to_string()))?;
            converted += 1;
        }
    }
    Ok(converted)
}

/// What a world of format 2 starts with.
const FORMAT_2: &str = r#"{"header":{"format":2,"#;

/// A world of format 2 in format 3, none for any other. Format 3 adds the
/// `resumed` line, which the recorder writes as its read at the end of a
/// step that held a key begins. The recorder of format 2 read throughout a
/// held step, so it made no read at the step's end, and what the step
/// changed was known by its `end`: the `resumed` line follows the `end`, at
/// its time. A held step with no `end`, which held to the recording's end,
/// gets none. Every other line stays as it is. This one-way function is
/// deleted at the next format change.
fn converted_from_2(text: &str) -> Result<Option<String>, String> {
    let Some(rest) = text.strip_prefix(FORMAT_2) else {
        return Ok(None);
    };
    let text = format!(r#"{{"header":{{"format":3,{rest}"#);
    let mut held = Vec::new();
    let mut after = std::collections::BTreeMap::new();
    for (number, line) in text.lines().enumerate() {
        let failed = |error: &str| format!("line {}: {error}", number + 1);
        let line: serde_json::Value =
            serde_json::from_str(line).map_err(|error| failed(&error.to_string()))?;
        let Some((kind, fields)) = line.as_object().and_then(|line| line.iter().next()) else {
            return Err(failed("no kind"));
        };
        let field = |name: &str| fields.get(name).and_then(serde_json::Value::as_u64);
        match kind.as_str() {
            "step" if fields.get("action").and_then(|a| a.as_str()) == Some("hold") => {
                held.push(field("n").ok_or_else(|| failed("a step with no number"))?);
            }
            "end" => {
                let (Some(t), Some(n)) = (field("t"), field("n")) else {
                    return Err(failed("an end with no time or number"));
                };
                if held.contains(&n) {
                    after.insert(number, format!(r#"{{"resumed":{{"t":{t},"n":{n}}}}}"#));
                }
            }
            _ => {}
        }
    }
    let mut out = String::with_capacity(text.len());
    for (number, line) in text.split_inclusive('\n').enumerate() {
        out.push_str(line);
        if let Some(resumed) = after.get(&number) {
            if !line.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(resumed);
            out.push('\n');
        }
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{converted_from_2, found, is_world};

    const WORLD: &str = include_str!("../../crates/verbatim-world/tests/worlds/notepad.jsonl");

    #[test]
    fn an_unreadable_world_is_found_and_another_file_is_not() {
        assert_eq!(found("a", WORLD), None);
        let old = WORLD.replace(r#""format":3"#, r#""format":0"#);
        assert!(found("a", &old).is_some());
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let notepad = root.join("../crates/verbatim-world/tests/worlds/notepad.jsonl");
        assert!(is_world(&notepad).expect("a file"));
        assert!(!is_world(&root.join("Cargo.toml")).expect("a file"));
    }

    #[test]
    fn a_world_of_format_2_with_no_held_step_changes_only_its_headers_version() {
        let old = WORLD.replacen(r#""format":3"#, r#""format":2"#, 1);
        assert!(found("a", &old).is_some());
        let converted = converted_from_2(&old).expect("lines").expect("format 2");
        assert_eq!(converted, WORLD);
        assert_eq!(found("a", &converted), None);
        let (old_lines, new_lines) = (old.split('\n'), converted.split('\n'));
        let changed = old_lines.zip(new_lines).filter(|(old, new)| old != new);
        assert_eq!(changed.count(), 1, "the header alone");
        assert_eq!(converted_from_2(WORLD), Ok(None), "one in format 3 is left");
    }

    /// Two held steps, which the recorder of format 2 read throughout:
    /// each holds until its `end`, whatever is written after it.
    #[test]
    fn a_held_step_of_format_2_resumes_at_its_end() {
        let header = WORLD.lines().next().expect("a header");
        let header = header.replacen(r#""format":3"#, r#""format":2"#, 1);
        let lines = [
            header.as_str(),
            r#"{"step":{"t":300,"n":1,"part":"body","action":"hold","target":"downarrow 3","until":"handled"}}"#,
            r#"{"end":{"t":690,"n":1,"evidence_t":400,"handled_t":500}}"#,
            r#"{"element":{"t0":700,"t1":710,"id":"box","runtime_id":[1],"view":{"control":true,"content":true},"raw_parent":"none","raw_children":{"complete":true,"items":[]},"patterns":{},"props":{}}}"#,
            r#"{"step":{"t":800,"n":2,"part":"body","action":"hold","target":"downarrow 3","until":"handled"}}"#,
            r#"{"end":{"t":900,"n":2,"evidence_t":850,"handled_t":850}}"#,
            r#"{"step":{"t":924,"n":3,"part":"body","action":"press","target":"x","until":"handled"}}"#,
            r#"{"end":{"t":990,"n":3,"evidence_t":950,"handled_t":950}}"#,
        ];
        let old = lines.join("\n") + "\n";
        let converted = converted_from_2(&old).expect("lines").expect("format 2");
        let converted: Vec<_> = converted.lines().collect();
        assert_eq!(converted[3], r#"{"resumed":{"t":690,"n":1}}"#);
        assert_eq!(converted[7], r#"{"resumed":{"t":900,"n":2}}"#);
        assert_eq!(converted.len(), lines.len() + 2);
        assert_eq!(found("a", &(converted.join("\n") + "\n")), None);
    }
}
