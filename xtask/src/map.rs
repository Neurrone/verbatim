//! `cargo xtask map [<crate>]`: each module of the crates, on every host, so
//! that the file holding something is found without repeated searches.
//!
//! It prints one line per `.rs` file of the crates under `crates/` and of
//! xtask, or of the one crate named: the file's path from the workspace
//! root, its line count, and the first line of its `//!` doc, or that it has
//! none. A library's, a binary's, a test's or a build script's root is a
//! module like any other. A module written inside another's file is part of
//! that file's line. Nothing it prints is committed, and it lists no public
//! names, whose upkeep would be a burden.
//!
//! The crate name is optional because the whole map is about a thousand
//! lines, more than a reader looking inside one crate wants (Claude,
//! 2026-12-16).

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use crate::waits::{collect_crate_files, collect_rust_files, crate_folder};

/// Prints the map of the crate `rest` names, or of every crate.
pub fn run(rest: &[String]) -> ExitCode {
    let name = match rest {
        [] => None,
        [name] if !name.starts_with('-') => Some(name.as_str()),
        _ => {
            eprintln!("usage: cargo xtask map [<crate>]");
            return ExitCode::from(2);
        }
    };
    let printed = map(crate::workspace_root(), name).and_then(|map| {
        std::io::stdout()
            .write_all(map.as_bytes())
            .map_err(|error| format!("could not print the map: {error}"))
    });
    match printed {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask map: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Writes one file per crate, `target/map/<crate>.txt`, holding that crate's
/// map, for `cargo xtask check` to leave where an agent reads it before
/// searching; returns each file's name and line count.
#[cfg(any(windows, test))]
pub fn write_maps(root: &Path) -> Result<Vec<(String, usize)>, String> {
    let mut by_crate = std::collections::BTreeMap::<String, String>::new();
    for line in map(root, None)?.lines() {
        let mut parts = line.split('/');
        let name = match (parts.next(), parts.next()) {
            (Some("xtask"), _) => "xtask",
            (Some(_), Some(name)) => name,
            _ => continue,
        };
        let text = by_crate.entry(name.to_owned()).or_default();
        text.push_str(line);
        text.push('\n');
    }
    let folder = root.join("target").join("map");
    fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let mut written = Vec::new();
    for (name, text) in by_crate {
        let path = folder.join(format!("{name}.txt"));
        fs::write(&path, &text).map_err(|error| format!("{}: {error}", path.display()))?;
        written.push((name, text.lines().count()));
    }
    Ok(written)
}

/// The map of the crate `name` under `root`, or of every crate: a line per
/// module, in the order of their paths.
fn map(root: &Path, name: Option<&str>) -> Result<String, String> {
    let mut files = Vec::new();
    match name {
        None => {
            collect_crate_files(root, &mut files)?;
            collect_rust_files(&root.join("xtask"), &mut files)?;
        }
        Some("xtask") => collect_rust_files(&root.join("xtask"), &mut files)?,
        Some(name) => {
            let folder =
                crate_folder(root, name).ok_or_else(|| format!("no crate is named {name}"))?;
            collect_rust_files(&root.join(folder), &mut files)?;
        }
    }
    let mut modules = files
        .into_iter()
        .map(|file| {
            let source = fs::read_to_string(&file)
                .map_err(|error| format!("{}: {error}", file.display()))?;
            let path = file
                .strip_prefix(root)
                .map_err(|error| format!("{}: {error}", file.display()))?;
            Ok((path.display().to_string().replace('\\', "/"), source))
        })
        .collect::<Result<Vec<_>, String>>()?;
    modules.sort();
    let mut map = String::new();
    for (path, source) in modules {
        let _ = writeln!(map, "{}", module_line(&path, &source));
    }
    Ok(map)
}

/// The map's line for the module at `path` holding `source`.
fn module_line(path: &str, source: &str) -> String {
    let count = source.lines().count();
    let unit = if count == 1 { "line" } else { "lines" };
    let doc = first_doc_line(source).unwrap_or("no module doc");
    format!("{path}, {count} {unit}: {doc}")
}

/// The first line with text of the `//!` doc opening `source`, if it has
/// one. Only comments and the file's own attributes come before it, so the
/// search ends at the first item, and a `//!` further down, in a string or
/// in a module inside the file, is not taken for the file's.
fn first_doc_line(source: &str) -> Option<&str> {
    let mut in_attribute = false;
    for line in source.lines() {
        if let Some(doc) = line.strip_prefix("//!") {
            let doc = doc.trim();
            if !doc.is_empty() {
                return Some(doc);
            }
        } else if in_attribute {
            // rustfmt closes an attribute over several lines at the margin.
            in_attribute = !line.starts_with([')', ']']);
        } else if line.starts_with("#![") {
            in_attribute = !line.trim_end().ends_with(']');
        } else if !line.trim().is_empty() && !line.starts_with("//") {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_modules_line_is_its_path_its_line_count_and_its_docs_first_line() {
        assert_eq!(
            module_line(
                "crates/a/src/b.rs",
                "//! What b does,\n//! and more.\n\nfn b() {}\n"
            ),
            "crates/a/src/b.rs, 4 lines: What b does,"
        );
    }

    #[test]
    fn a_module_with_no_doc_is_shown_as_having_none() {
        for source in [
            "fn b() {}",
            "//!",
            "mod inner {\n    //! The inner module's.\n}\n",
            "const TEXT: &str = \"\n//! In a string.\n\";\n",
        ] {
            let line = module_line("crates/a/src/b.rs", source);
            assert!(line.ends_with(": no module doc"), "{line}");
        }
        assert_eq!(
            module_line("crates/a/src/b.rs", "fn b() {}"),
            "crates/a/src/b.rs, 1 line: no module doc"
        );
        assert_eq!(
            module_line("crates/a/src/b.rs", ""),
            "crates/a/src/b.rs, 0 lines: no module doc"
        );
    }

    /// A notice, the file's own attributes and an empty doc line may come
    /// before the doc's first text.
    #[test]
    fn a_doc_after_a_notice_and_attributes_is_found() {
        assert_eq!(
            first_doc_line(
                "// A notice.\n\n#![forbid(unsafe_code)]\n#![cfg_attr(\n    test,\n    allow(unused)\n)]\n//!\n//! The doc.\n"
            ),
            Some("The doc.")
        );
    }

    /// The map of a small tree: every file of every crate and of xtask,
    /// roots included and build output left out, or one crate's alone.
    #[test]
    fn the_map_holds_every_module_or_one_crates() {
        let root = verbatim_test_temp::TempFolder::new("xtask-map");
        for (path, source) in [
            ("crates/a/src/lib.rs", "//! A.\n"),
            ("crates/a/src/lib/part.rs", "fn part() {}\n"),
            ("crates/a/target/out.rs", "//! Built.\n"),
            ("crates/b/build.rs", "//! B's build.\n"),
            ("crates/b/src/main.rs", "//! B.\n"),
            ("xtask/src/main.rs", "//! The tasks.\n"),
        ] {
            let path = root.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
        }
        let a =
            "crates/a/src/lib.rs, 1 line: A.\ncrates/a/src/lib/part.rs, 1 line: no module doc\n";
        let b = "crates/b/build.rs, 1 line: B's build.\ncrates/b/src/main.rs, 1 line: B.\n";
        let xtask = "xtask/src/main.rs, 1 line: The tasks.\n";
        let of = |name| map(root.path(), name);
        assert_eq!(of(None), Ok(format!("{a}{b}{xtask}")));
        assert_eq!(of(Some("a")), Ok(a.to_owned()));
        assert_eq!(of(Some("xtask")), Ok(xtask.to_owned()));
        assert_eq!(of(Some("c")), Err("no crate is named c".to_owned()));
        let written = write_maps(root.path()).unwrap();
        assert_eq!(
            written,
            [
                ("a".to_owned(), 2),
                ("b".to_owned(), 2),
                ("xtask".to_owned(), 1)
            ]
        );
        let file = root.path().join("target/map/a.txt");
        assert_eq!(fs::read_to_string(file).unwrap(), a);
    }
}
