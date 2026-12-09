//! The check of every recorded world in the repository: it loads in the
//! current format (Claude, 2026-12-04). `cargo xtask worlds` runs it alone,
//! and `cargo xtask worlds --convert` first carries every world of the
//! format before the current one into it, once, as the corpus ruling asks
//! (`docs/design/rewrite/design.md`, "Run recording"; Dickson, 2026-11-28).

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use verbatim_world::World;
use verbatim_world::format::{Element, Line};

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

/// Converts every world of format 3, answering how many there were.
fn convert_all(root: &Path) -> Result<usize, String> {
    let mut converted = 0;
    for (path, file) in worlds(root)? {
        let failed = |error: String| format!("{path}: {error}");
        let text = std::fs::read_to_string(&file).map_err(|error| failed(error.to_string()))?;
        if let Some(text) = converted_from_3(&text).map_err(failed)? {
            std::fs::write(&file, text).map_err(|error| failed(error.to_string()))?;
            converted += 1;
        }
    }
    Ok(converted)
}

/// What a world of format 3 starts with.
const FORMAT_3: &str = r#"{"header":{"format":3,"#;

/// The property the recorder of format 3 left out of an element read only
/// in a children list.
const UNREAD: &str = "IsOffscreen";

/// A world of format 3 in format 4, none for any other. Format 4 adds an
/// element's `unread`, the properties its read did not ask for, which the
/// element's read that ended before it answers; in format 3 they were a
/// miss. The recorder of
/// format 3 asked every read for `IsOffscreen` but a child's, and never
/// made it a default, so an element line without it, in a world where
/// another line has it, was a child's read and gets it as `unread`. A world
/// in which no line has it was not written by that recorder, and only its
/// header changes. Every other line stays as it is. This one-way function is
/// deleted at the next format change.
fn converted_from_3(text: &str) -> Result<Option<String>, String> {
    let Some(rest) = text.strip_prefix(FORMAT_3) else {
        return Ok(None);
    };
    let text = format!(r#"{{"header":{{"format":4,{rest}"#);
    let mut elements = Vec::new();
    for (number, line) in text.lines().enumerate().skip(1) {
        let failed = |error: &str| format!("line {}: {error}", number + 1);
        let line: Line = serde_json::from_str(line).map_err(|error| failed(&error.to_string()))?;
        if let Line::Element(element) = line {
            elements.push((number, element));
        }
    }
    let read = |element: &Element| element.props.contains_key(UNREAD);
    if !elements.iter().any(|(_, element)| read(element)) {
        return Ok(Some(text));
    }
    let mut changed = std::collections::BTreeMap::new();
    for (number, mut element) in elements {
        if !read(&element) {
            element.unread = vec![UNREAD.to_owned()];
            let line = serde_json::to_string(&Line::Element(element));
            changed.insert(number, line.map_err(|error| error.to_string())?);
        }
    }
    let mut out = String::with_capacity(text.len() + changed.len() * 32);
    for (number, line) in text.split_inclusive('\n').enumerate() {
        match changed.get(&number) {
            Some(element) => {
                out.push_str(element);
                if line.ends_with('\n') {
                    out.push('\n');
                }
            }
            None => out.push_str(line),
        }
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use verbatim_world::format::{ElementId, Line, Value};
    use verbatim_world::{Access, Server, SimTime, World};

    use super::{converted_from_3, found, is_world};

    const WORLD: &str = include_str!("../../crates/verbatim-world/tests/worlds/notepad.jsonl");

    #[test]
    fn an_unreadable_world_is_found_and_another_file_is_not() {
        assert_eq!(found("a", WORLD), None);
        let old = WORLD.replace(r#""format":4"#, r#""format":0"#);
        assert!(found("a", &old).is_some());
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let notepad = root.join("../crates/verbatim-world/tests/worlds/notepad.jsonl");
        assert!(is_world(&notepad).expect("a file"));
        assert!(!is_world(&root.join("Cargo.toml")).expect("a file"));
    }

    /// A world written by hand, whose elements have no `IsOffscreen`.
    #[test]
    fn a_world_of_format_3_with_no_offscreen_read_changes_only_its_headers_version() {
        let old = WORLD.replacen(r#""format":4"#, r#""format":3"#, 1);
        assert!(found("a", &old).is_some());
        let converted = converted_from_3(&old).expect("lines").expect("format 3");
        assert_eq!(converted, WORLD);
        assert_eq!(found("a", &converted), None);
        assert_eq!(converted_from_3(WORLD), Ok(None), "one in format 4 is left");
    }

    /// An element line with a name and, unless it was read as a child,
    /// whether it is off screen, as the recorder of format 3 wrote it.
    fn element(t0: u64, name: &str, offscreen: Option<bool>) -> String {
        let both = |value: String| format!(r#"{{"plain":{value},"ex":{value}}}"#);
        let name = both(format!(r#"{{"text":"{name}"}}"#));
        let offscreen = offscreen.map_or(String::new(), |offscreen| {
            let offscreen = both(format!(r#"{{"bool":{offscreen}}}"#));
            format!(r#","IsOffscreen":{offscreen}"#)
        });
        format!(
            r#"{{"element":{{"t0":{t0},"t1":{t0},"id":"c","runtime_id":[1],"view":{{"control":true,"content":true}},"raw_parent":"unrecorded","raw_children":{{"complete":false,"items":[]}},"props":{{"Name":{name}{offscreen}}},"patterns":{{}}}}}}"#
        )
    }

    /// A child's read without `IsOffscreen` after a whole read: in format 3
    /// its `IsOffscreen` was a miss, and in format 4 the whole read's.
    #[test]
    fn a_childs_line_of_format_3_takes_offscreen_from_the_line_before() {
        let header = WORLD.lines().next().expect("a header");
        let header = header.replacen(r#""format":4"#, r#""format":3"#, 1);
        let (whole, child) = (element(10, "c.txt", Some(true)), element(50, "d.txt", None));
        let old = format!(
            "{header}
{whole}
{child}
"
        );
        let converted = converted_from_3(&old).expect("lines").expect("format 3");
        let lines: Vec<_> = converted.lines().collect();
        assert_eq!(lines[1], whole, "a whole read is left");
        let parse = |line: &str| match serde_json::from_str(line).expect("a line") {
            Line::Element(element) => element,
            other @ (Line::Header(_)
            | Line::Process(_)
            | Line::Window(_)
            | Line::Foreground(_)
            | Line::Thread(_)
            | Line::Desktop(_)
            | Line::Focus(_)
            | Line::Gone(_)
            | Line::Msaa(_)
            | Line::Text(_)
            | Line::Message(_)
            | Line::Event(_)
            | Line::Key(_)
            | Line::Act(_)
            | Line::Step(_)
            | Line::End(_)
            | Line::Resumed(_)
            | Line::Reader(_)
            | Line::Say(_)
            | Line::Speech(_)
            | Line::Clipboard(_)) => panic!("{other:?}"),
        };
        let (old_child, mut new_child) = (parse(&child), parse(lines[2]));
        assert_eq!(new_child.unread, ["IsOffscreen"]);
        new_child.unread.clear();
        assert_eq!(new_child, old_child, "nothing else changes");
        let mut server = Server::new(World::load(&converted).expect("it loads"));
        let id = ElementId("c".to_owned());
        let name = "IsOffscreen".to_owned();
        let offscreen = server.property(SimTime(60), id, name, Access::Plain);
        assert_eq!(offscreen, Ok(Value::Bool(true)));
    }
}
