//! The determinism rule: no crate it covers reads a clock, a lock or another
//! hidden state, and nothing silences the lints that say so.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use super::{Checked, findings, names, uses};
use crate::waits::{DETERMINISTIC, collect_rust_files, strip_comments, strip_strings};

/// The files that may `expect` `clippy::disallowed_types` and
/// `clippy::disallowed_methods`, with a reason, and no other file of a
/// covered crate may: the
/// cost measurement, which times with `Instant`; the mint's own test;
/// the conformance corpus's reader and its test; and the test that loads the
/// committed rules. The rule of whole
/// modules excepts them too, but for the mint's test, which names no module.
/// [`RIGS`] may `expect` the two lints as well.
const EXCEPTIONS: [&str; 5] = [
    "crates/deterministic/verbatim-text/tests/terminal_cost.rs",
    MINT_TEST,
    "crates/deterministic/verbatim-term-sim/src/conformance.rs",
    "crates/deterministic/verbatim-term-sim/tests/integration/conformance.rs",
    "crates/deterministic/verbatim-extension-rules/tests/integration/files.rs",
];

/// The reducer rigs of Core, the outpost and the listener, and the
/// readers' rig and scripted platform, which may `expect` the two disallowed
/// lints to name [`PANICKING`] and nothing else of a forbidden module: each
/// rig's end fails a test with an effect, or a scripted call, left
/// unasserted unless the test already failed, since a second panic would
/// abort every test (Claude, 2026-12-07).
const RIGS: [&str; 5] = [
    "crates/deterministic/verbatim-core/src/tests/rig.rs",
    "crates/deterministic/verbatim-outpost-logic/tests/integration/served/mod.rs",
    "crates/deterministic/verbatim-listener-logic/tests/integration/protocol/rig.rs",
    "crates/deterministic/verbatim-reader-process/src/rig.rs",
    "crates/deterministic/verbatim-reading/src/scripted.rs",
];

/// The one path of a forbidden module that [`RIGS`] may name.
const PANICKING: &str = "std::thread::panicking";

/// The mint's own test, in [`EXCEPTIONS`] but held to the rule of whole
/// modules.
const MINT_TEST: &str = "crates/deterministic/verbatim-model/src/lib.rs";

/// The lint names a covered crate may not `allow` or `expect`, since each
/// silences a disallowed lint.
const SILENCING: [&str; 6] = [
    "warnings",
    "clippy::all",
    "clippy::style",
    "clippy::disallowed_types",
    "clippy::disallowed_methods",
    "clippy::disallowed_macros",
];

/// The two lints the listed exceptions may `expect`.
const DISALLOWED: [&str; 2] = ["clippy::disallowed_types", "clippy::disallowed_methods"];

/// The modules of `std` a covered crate may name no path in, beside
/// `std::time`, of which only `Duration` is allowed: Clippy names
/// functions one by one, so a function the standard library adds later
/// would pass it.
const FORBIDDEN_MODULES: [&str; 5] = [
    "std::fs",
    "std::net",
    "std::process",
    "std::env",
    "std::thread",
];

/// What a covered crate may not name: `tracing`'s questions to its
/// dispatcher, whose answer is the subscriber's state, and `proptest`'s
/// macro and default configuration, which read `PROPTEST_` environment
/// variables, seed at random and persist failures to files; the prelude's
/// `ProptestConfig` is listed by name, since a match after a letter is not
/// a match.
const FORBIDDEN_CALLS: [&str; 9] = [
    "enabled!",
    "event_enabled!",
    "span_enabled!",
    "proptest!",
    "Config::default",
    "ProptestConfig::default",
    "Config::with_cases",
    "ProptestConfig::with_cases",
    "TestRunner::default",
];

/// The file outside the covered crates that the live process and the replay both run as
/// a reducer's path, held to the rule by itself ([`held_findings`]), since Clippy holds
/// only whole crates: the turn of speech's thread. Any path in it begins as one it may
/// `use`: in a covered crate, or a type of speech's reducer, so nothing of `std`, and
/// nothing else of its crate or of `verbatim-recording`. It names no number whose
/// functions are the platform's library's, and brings in no code that is not held.
const HELD: Checked = Checked {
    path: "crates/verbatim-speech/src/thread.rs",
    allowed: &[
        "serde",
        "serde_json",
        // `verbatim-log`, as it is renamed there.
        "log",
        "verbatim_log",
        "verbatim_model",
        "verbatim_protocol",
        "verbatim_recording::line",
        "verbatim_windows_calls",
        "crate::hosting",
        "crate::reducer",
    ],
    forbidden: &[&["f32", "f64", "as_secs_f32", "as_secs_f64", "mod", "extern"]],
    skip_tests: false,
    within: None,
};

/// The methods of a path that ask the disk, for [`READ_THROUGH_FILES`]: a
/// covered crate's `clippy.toml` names them, by the path's type. A theme's missing sound was once found by `is_file`, so the
/// replay of a run without it could not know that it was missing.
const DISK_METHODS: [&str; 10] = [
    "is_file",
    "is_dir",
    "is_symlink",
    "exists",
    "try_exists",
    "metadata",
    "symlink_metadata",
    "read_dir",
    "read_link",
    "canonicalize",
];

/// The code outside the covered crates that Core's shell and the replay of its
/// recording both run at the start: what it reads of the disk, it reads
/// through `FilesApi`. It may write.
const READ_THROUGH_FILES: [&str; 5] = [
    "crates/verbatim-themes/src",
    "crates/verbatim-i18n/src",
    "crates/verbatim-speech/src/render.rs",
    "crates/verbatim-speech/src/theme.rs",
    "crates/verbatim-speech/src/theme",
];

/// The calls of `std` that read the disk, for [`READ_THROUGH_FILES`].
const DISK_CALLS: [&str; 10] = [
    "fs::read",
    "fs::read_to_string",
    "fs::read_dir",
    "fs::read_link",
    "fs::metadata",
    "fs::symlink_metadata",
    "fs::canonicalize",
    "fs::exists",
    "fs::copy",
    "File::open",
];

/// The one file of [`READ_THROUGH_FILES`] that reads the disk itself: a
/// theme's package, unpacked within its limits without being held whole, which
/// nothing that is replayed does.
const READS_ITSELF: &str = "crates/verbatim-themes/src/package.rs";

/// The lint flags `.cargo/config.toml` may not pass.
const LINT_FLAGS: [&str; 8] = [
    "\"-A",
    "\"-W",
    "\"-D",
    "--allow",
    "--warn",
    "--deny",
    "--force-warn",
    "--cap-lints",
];

/// Runs the determinism rule over the `covered` crates, each in
/// [`DETERMINISTIC`], from the workspace root `root`, returning the findings
/// as the error.
pub fn determinism(root: &Path, covered: &BTreeSet<String>) -> Result<(), String> {
    let mut report = String::new();
    let mut note = |finding: String| {
        let _ = writeln!(report, "  {finding}");
    };
    let read = |path: &str| {
        fs::read_to_string(root.join(path)).map_err(|error| format!("{path}: {error}"))
    };
    for finding in folder_findings(root, covered)? {
        note(finding);
    }
    for name in covered {
        let directory = crate::waits::crate_folder(root, name)
            .ok_or_else(|| format!("{name}: no crate folder holds it"))?;
        let manifest = format!("{directory}/Cargo.toml");
        for finding in manifest_findings(&read(&manifest)?) {
            note(format!("{manifest}: {finding}"));
        }
        for path in rust_files(root, &directory)? {
            let source = read(&path)?;
            for finding in determinism_findings(&path, &source) {
                note(format!("{path}:{finding}"));
            }
        }
    }
    let clippy = read(&format!("{DETERMINISTIC}/clippy.toml"))?;
    for finding in held_findings(&read(HELD.path)?, &clippy) {
        note(format!("{}:{finding}", HELD.path));
    }
    for place in READ_THROUGH_FILES {
        let files = if root.join(place).is_dir() {
            rust_files(root, place)?
        } else {
            vec![place.to_owned()]
        };
        for path in files.iter().filter(|path| *path != READS_ITSELF) {
            for finding in disk_findings(path, &read(path)?) {
                note(format!("{path}:{finding}"));
            }
        }
    }
    for finding in workspace_lint_findings(&read("Cargo.toml")?) {
        note(format!("Cargo.toml: {finding}"));
    }
    if let Ok(config) = read(".cargo/config.toml") {
        for flag in LINT_FLAGS {
            if config.contains(flag) {
                note(format!(".cargo/config.toml: passes the lint flag {flag}"));
            }
        }
    }
    if report.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "a crate on a reducer's path breaks the determinism rule (books/dev/src/reference/testing.md, \"The crates on a reducer's path\"):\n{report}"
        ))
    }
}

/// What is wrong with where the crates are: Clippy reads the nearest
/// `clippy.toml` at or above a crate's folder, and a `.clippy.toml` before it,
/// so the `covered` crates, and no other, are in [`DETERMINISTIC`], which has
/// the first and not the second, and none of them has either of its own.
fn folder_findings(root: &Path, covered: &BTreeSet<String>) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    let settings = format!("{DETERMINISTIC}/clippy.toml");
    if !root.join(&settings).is_file() {
        found.push(format!(
            "{settings}: missing, so no covered crate is held to the rule"
        ));
    }
    let hidden = format!("{DETERMINISTIC}/.clippy.toml");
    if root.join(&hidden).exists() {
        found.push(format!(
            "{hidden}: Clippy would read it instead of {settings}"
        ));
    }
    for name in covered {
        if !root.join(DETERMINISTIC).join(name).is_dir() {
            found.push(format!(
                "{name}: on a reducer's path, but not in {DETERMINISTIC}/"
            ));
        }
    }
    let folder = root.join(DETERMINISTIC);
    let failed = |error: std::io::Error| format!("{DETERMINISTIC}: {error}");
    for entry in fs::read_dir(folder).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !covered.contains(&name) {
            found.push(format!(
                "{DETERMINISTIC}/{name}: not on a reducer's path, so it belongs outside"
            ));
        }
        for own in ["clippy.toml", ".clippy.toml"] {
            if entry.path().join(own).exists() {
                found.push(format!(
                    "{DETERMINISTIC}/{name}/{own}: Clippy would read it instead of {settings}"
                ));
            }
        }
    }
    found.sort();
    Ok(found)
}

/// What is wrong with a covered crate's manifest `manifest`: its `[lints]`
/// table must be `workspace = true` alone, and it may have no other lint
/// table.
fn manifest_findings(manifest: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut in_lints = false;
    let mut lints: Vec<&str> = Vec::new();
    let mut has_lints = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_lints = line == "[lints]";
            has_lints |= in_lints;
            if line.starts_with("[lints.") {
                found.push(format!("has a lint table of its own, `{line}`"));
            }
            continue;
        }
        if in_lints && !line.is_empty() && !line.starts_with('#') {
            lints.push(line);
        }
    }
    if !has_lints || lints != ["workspace = true"] {
        found.push("its `[lints]` table must be `workspace = true` alone".to_owned());
    }
    found
}

/// Each key of the workspace's lint tables in `manifest` that names a lint
/// group or lint that would silence the disallowed lints.
fn workspace_lint_findings(manifest: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut in_lints = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_lints = line.starts_with("[workspace.lints");
            continue;
        }
        if !in_lints || line.starts_with('#') {
            continue;
        }
        let Some((key, _)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().trim_matches('"').replace('-', "_");
        if [
            "all",
            "style",
            "warnings",
            "disallowed_types",
            "disallowed_methods",
            "disallowed_macros",
        ]
        .contains(&key.as_str())
        {
            found.push(format!("the workspace's lints name `{key}`"));
        }
    }
    found
}

/// Every `.rs` file under `directory` of `root`, by its path from `root`
/// with `/` between names, a `target` directory left out.
fn rust_files(root: &Path, directory: &str) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    collect_rust_files(&root.join(directory), &mut files)?;
    let mut paths = files
        .iter()
        .map(|file| {
            file.strip_prefix(root)
                .map(|relative| relative.to_string_lossy().replace('\\', "/"))
                .map_err(|error| format!("{}: {error}", file.display()))
        })
        .collect::<Result<Vec<String>, String>>()?;
    paths.sort();
    Ok(paths)
}

/// The determinism rule's findings in the source `source` of the file at
/// `path`, each its line number and what was found: an attribute that
/// silences the disallowed lints, a path in a forbidden module of `std`,
/// and a forbidden macro or call.
fn determinism_findings(path: &str, source: &str) -> Vec<String> {
    let code: Vec<String> = source
        .lines()
        .map(|line| strip_strings(&strip_comments(line)))
        .collect();
    let excepted = EXCEPTIONS.contains(&path);
    let rig = RIGS.contains(&path);
    let mut found = silencing_findings(&code, excepted || rig);
    if !excepted || path == MINT_TEST {
        for (line, used) in uses(&code) {
            if forbidden_std(&used) {
                found.push(format!("{line}: uses `{used}`"));
            }
        }
        for (index, line) in code.iter().enumerate() {
            for written in std_paths(line) {
                if forbidden_std(&written) && !(rig && written == PANICKING) {
                    found.push(format!("{}: names `{written}`", index + 1));
                }
            }
        }
    }
    for (index, line) in code.iter().enumerate() {
        for forbidden in FORBIDDEN_CALLS {
            if names_call(line, forbidden) {
                found.push(format!("{}: names `{forbidden}`", index + 1));
            }
        }
    }
    found
}

/// The determinism rule's findings in the source `source` of the file [`HELD`]: what its
/// row finds, a path written out that begins as none it may `use`, and any method with the
/// name of one that `clippy`, the covered crates' `clippy.toml`, refuses.
fn held_findings(source: &str, clippy: &str) -> Vec<String> {
    let code: Vec<String> = source
        .lines()
        .map(|line| strip_strings(&strip_comments(line)))
        .collect();
    let mut found = silencing_findings(&code, false);
    found.extend(findings(source, &HELD));
    let refused: BTreeSet<&str> = (clippy.split("path = \"").skip(1))
        .filter_map(|rest| rest.split('"').next()?.rsplit("::").next())
        .collect();
    for (line, text) in (1..).zip(&code) {
        for path in text.split(|next: char| !(next.is_ascii_alphanumeric() || "_:".contains(next)))
        {
            let path = path.trim_matches(':');
            let of_a_type = path.starts_with(|first: char| first.is_ascii_uppercase());
            let allowed = HELD.allowed.iter().any(|module| within(path, module));
            if path.contains("::") && !of_a_type && !allowed {
                found.push(format!("{line}: names `{path}`"));
            }
        }
        for method in refused
            .iter()
            .filter(|name| calls(text, &format!(".{name}")))
        {
            found.push(format!("{line}: calls `{method}`"));
        }
    }
    found
}

/// What of the source `source` of the file at `path` reads the disk itself,
/// each its line number and what was found; nothing in a test, which makes and
/// reads files of its own.
fn disk_findings(path: &str, source: &str) -> Vec<String> {
    if path.ends_with("tests.rs") {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (index, line) in source.lines().enumerate() {
        if line.starts_with("mod tests {") {
            break;
        }
        let line = strip_strings(&strip_comments(line));
        for call in DISK_CALLS {
            if calls(&line, call) {
                found.push(format!("{}: calls `{call}`", index + 1));
            }
        }
        found.extend(disk_method(&line).map(|name| format!("{}: calls `{name}`", index + 1)));
    }
    found
}

/// The first of [`DISK_METHODS`] that `line` calls.
fn disk_method(line: &str) -> Option<&'static str> {
    DISK_METHODS
        .into_iter()
        .find(|name| calls(line, &format!(".{name}")) || calls(line, &format!("Path::{name}")))
}

/// Whether `line` names `call` with nothing but its end or no letter after it.
fn calls(line: &str, call: &str) -> bool {
    line.match_indices(call).any(|(at, _)| {
        !line[at + call.len()..]
            .starts_with(|next: char| next.is_ascii_alphanumeric() || next == '_')
    })
}

/// Each attribute of `code` that `allow`s or `expect`s a lint of
/// [`SILENCING`], unless `excepted` and it is an `expect` of the
/// disallowed lints alone with a reason, each its first line.
fn silencing_findings(code: &[String], excepted: bool) -> Vec<String> {
    let mut found = Vec::new();
    let mut index = 0;
    while index < code.len() {
        let trimmed = code[index].trim_start();
        if !(trimmed.starts_with("#[") || trimmed.starts_with("#![")) {
            index += 1;
            continue;
        }
        let start = index;
        let mut attribute = String::new();
        let mut depth = 0_i32;
        while index < code.len() {
            for character in code[index].chars() {
                match character {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    _ => {}
                }
            }
            attribute.push_str(&code[index]);
            attribute.push(' ');
            index += 1;
            if depth <= 0 {
                break;
            }
        }
        if !(attribute.contains("allow(") || attribute.contains("expect(")) {
            continue;
        }
        let silences: Vec<&str> = SILENCING
            .iter()
            .copied()
            .filter(|lint| names(&attribute, lint))
            .collect();
        if silences.is_empty() {
            continue;
        }
        let expected = attribute.trim_start().starts_with("#[expect(")
            || attribute.trim_start().starts_with("#![expect(");
        let allowed = excepted
            && expected
            && attribute.contains("reason")
            && silences.iter().all(|lint| DISALLOWED.contains(lint));
        if !allowed {
            found.push(format!(
                "{}: silences `{}`",
                start + 1,
                silences.join("`, `")
            ));
        }
    }
    found
}

/// Whether `path` names `module`, or a path in it.
fn within(path: &str, module: &str) -> bool {
    path.strip_prefix(module)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
}

/// Whether `path` names a forbidden module of `std`, or a path in it.
fn forbidden_std(path: &str) -> bool {
    FORBIDDEN_MODULES.iter().any(|module| within(path, module))
        || (within(path, "std::time") && !within(path, "std::time::Duration"))
}

/// The paths beginning `std::` written out in `line`, each as far as it
/// goes.
fn std_paths(line: &str) -> Vec<String> {
    line.match_indices("std::")
        .filter(|(at, _)| {
            !line[..*at]
                .chars()
                .next_back()
                .is_some_and(|character| character.is_ascii_alphanumeric() || character == '_')
        })
        .map(|(at, _)| {
            line[at..]
                .chars()
                .take_while(|character| {
                    character.is_ascii_alphanumeric() || *character == '_' || *character == ':'
                })
                .collect::<String>()
                .trim_end_matches(':')
                .to_owned()
        })
        .collect()
}

/// Whether `code` names the macro or call `forbidden`: a macro as
/// [`names`] finds it, a path as written with no identifier character
/// before it.
fn names_call(code: &str, forbidden: &str) -> bool {
    if !forbidden.contains("::") {
        return names(code, forbidden);
    }
    code.match_indices(forbidden).any(|(at, _)| {
        !code[..at]
            .chars()
            .next_back()
            .is_some_and(|character| character.is_ascii_alphanumeric() || character == '_')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A covered crate's code: a silencing attribute is found, by group or
    /// by lint, unless it is a listed exception's `expect` of the two
    /// disallowed lints with a reason.
    #[test]
    fn an_attribute_that_silences_the_disallowed_lints_is_found_outside_the_exceptions() {
        let code = |source: &str| -> Vec<String> {
            source
                .lines()
                .map(|line| strip_strings(&strip_comments(line)))
                .collect()
        };
        let style = code("#[allow(clippy::style)]\nfn a() {}\n");
        assert_eq!(
            silencing_findings(&style, false),
            ["1: silences `clippy::style`"]
        );
        let warnings = code("#![allow(warnings)]\n");
        assert_eq!(
            silencing_findings(&warnings, true),
            ["1: silences `warnings`"]
        );
        let expected = code(
            "#![expect(\n    clippy::disallowed_types,\n    clippy::disallowed_methods,\n    reason = \"a measurement\"\n)]\n",
        );
        assert_eq!(silencing_findings(&expected, true), Vec::<String>::new());
        assert_eq!(
            silencing_findings(&expected, false),
            ["1: silences `clippy::disallowed_types`, `clippy::disallowed_methods`"]
        );
        let allowed = code("#[allow(clippy::disallowed_methods)]\n");
        assert_eq!(
            silencing_findings(&allowed, true),
            ["1: silences `clippy::disallowed_methods`"]
        );
        let other = code("#[expect(clippy::cast_possible_truncation, reason = \"fits\")]\n");
        assert_eq!(silencing_findings(&other, false), Vec::<String>::new());
    }

    /// A disk read is found, as a method of a path or a call of `std`, and
    /// neither a write, a field of that name nor a test's own read is.
    #[test]
    fn a_read_of_the_disk_that_is_no_recorded_read_is_found() {
        let source = "fn a(path: &Path) {\n    if path.is_file() {}\n    fs::read_to_string(path);\n    fs::write(path, b\"\");\n    let exists = x.exists_already();\n    paths.find(Path::exists)\n}\nmod tests {\n    fs::read(path);\n";
        assert_eq!(
            disk_findings("crates/x/src/a.rs", source),
            [
                "2: calls `is_file`",
                "3: calls `fs::read_to_string`",
                "6: calls `exists`"
            ]
        );
        assert_eq!(disk_findings("crates/x/src/tests.rs", source), [""; 0]);
    }

    /// The file held by itself is refused what Clippy refuses a covered crate, and every
    /// path into a crate or a module that is not covered.
    #[test]
    fn a_held_file_names_nothing_that_is_not_covered() {
        let held = |source| {
            let clippy = "{ path = \"std::path::Path::exists\" },\n{ path = \"f64::sin\" },\n";
            held_findings(source, clippy)
        };
        let found = |source, expected: &[&str]| assert_eq!(held(source), expected, "{source}");
        found(
            "use std::collections::HashMap;",
            &[
                "1: uses `std::collections::HashMap`",
                "1: names `std::collections::HashMap`",
            ],
        );
        found("fn a(at: f64, path: &Path) {", &["1: names `f64`"]);
        found(
            "let at = std::time::Instant::now();",
            &["1: names `std::time::Instant::now`"],
        );
        found("path.exists();", &["1: calls `exists`"]);
        found(
            "let global = verbatim_recording::before::recorder();",
            &["1: names `verbatim_recording::before::recorder`"],
        );
        found(
            "use verbatim_recording::{before as line};",
            &["1: uses `verbatim_recording::before`"],
        );
        found(
            "let mixed = std::time::Duration::from_micros(now.0).as_secs_f64().sin();",
            &[
                "1: names `as_secs_f64`",
                "1: names `std::time::Duration::from_micros`",
                "1: calls `sin`",
            ],
        );
        found("let given = number.get().sin();", &["1: calls `sin`"]);
        found("mod beside;", &["1: names `mod`"]);
        found(
            "use verbatim_log::{self as log, Category};\nuse verbatim_recording::line::Recorded;\nlog::debug!(Category::Speech, \"f64\");",
            &[],
        );
    }

    /// A path in a forbidden module of `std` is found in a `use` tree or
    /// written out, `std::time::Duration` alone allowed; a listed
    /// exception is not read for it.
    #[test]
    fn a_path_in_a_forbidden_module_of_std_is_found() {
        let source = "use std::{fs, time::Duration};\nfn a() {\n    let at = std::time::Instant::now();\n    let zero = std::time::Duration::ZERO;\n    let me = ::std::process::id();\n}\n";
        assert_eq!(
            determinism_findings("crates/deterministic/verbatim-core/src/a.rs", source),
            [
                "1: uses `std::fs`",
                "3: names `std::time::Instant::now`",
                "5: names `std::process::id`"
            ]
        );
        assert_eq!(
            determinism_findings(
                "crates/deterministic/verbatim-text/tests/terminal_cost.rs",
                source
            ),
            Vec::<String>::new()
        );
    }

    /// A reducer rig may name whether its thread is panicking, and no other
    /// path of a forbidden module; a file beside the rig may name neither.
    #[test]
    fn a_rig_names_only_whether_its_thread_is_panicking() {
        let source = "use std::env;\nfn a() {\n    let failed = std::thread::panicking();\n    let at = std::time::Instant::now();\n}\n";
        assert_eq!(
            determinism_findings(RIGS[1], source),
            [
                "1: uses `std::env`",
                "1: names `std::env`",
                "4: names `std::time::Instant::now`"
            ]
        );
        for path in [
            "crates/deterministic/verbatim-core/src/a.rs",
            "crates/deterministic/verbatim-core/src/tests/effects.rs",
            "crates/deterministic/verbatim-listener-logic/tests/integration/protocol.rs",
        ] {
            assert_eq!(
                determinism_findings(path, source),
                [
                    "1: uses `std::env`",
                    "1: names `std::env`",
                    "3: names `std::thread::panicking`",
                    "4: names `std::time::Instant::now`"
                ]
            );
        }
    }

    /// `proptest!`, `tracing`'s `enabled!` and a default `proptest`
    /// configuration are found; a longer name ending the same is not.
    #[test]
    fn the_calls_that_read_hidden_state_are_found() {
        let source = "proptest! {}\nfn a() {\n    let on = tracing::enabled!(Level::INFO);\n    let config = Config::default();\n    let theme = ThemeConfig::default();\n    let runner = TestRunner::new(ProptestConfig::with_cases(64));\n    let other = TestRunner::default();\n}\n";
        assert_eq!(
            determinism_findings("crates/deterministic/verbatim-core/src/a.rs", source),
            [
                "1: names `proptest!`",
                "3: names `enabled!`",
                "4: names `Config::default`",
                "6: names `ProptestConfig::with_cases`",
                "7: names `TestRunner::default`"
            ]
        );
    }

    /// The covered crates, and no other, are in the folder that has the
    /// rule's `clippy.toml`, and none has one of its own.
    #[test]
    fn the_covered_crates_alone_are_in_the_folder_with_the_one_clippy_toml() {
        let root = verbatim_test_temp::TempFolder::new("xtask-determinism");
        let make = |path: &str| root.write(path, "");
        make("crates/deterministic/clippy.toml");
        make("crates/deterministic/a/Cargo.toml");
        let covered = BTreeSet::from(["a".to_owned()]);
        assert_eq!(folder_findings(root.path(), &covered), Ok(Vec::new()));
        make("crates/deterministic/.clippy.toml");
        make("crates/deterministic/a/.clippy.toml");
        make("crates/deterministic/b/Cargo.toml");
        fs::remove_file(root.path().join("crates/deterministic/clippy.toml")).unwrap();
        let covered = BTreeSet::from(["a".to_owned(), "c".to_owned()]);
        assert_eq!(
            folder_findings(root.path(), &covered).unwrap(),
            [
                "c: on a reducer's path, but not in crates/deterministic/",
                "crates/deterministic/.clippy.toml: Clippy would read it instead of crates/deterministic/clippy.toml",
                "crates/deterministic/a/.clippy.toml: Clippy would read it instead of crates/deterministic/clippy.toml",
                "crates/deterministic/b: not on a reducer's path, so it belongs outside",
                "crates/deterministic/clippy.toml: missing, so no covered crate is held to the rule",
            ]
        );
    }

    /// A covered crate's manifest takes the workspace's lints alone, and
    /// the workspace names no lint that silences the disallowed lints.
    #[test]
    fn the_lint_tables_are_the_workspaces_and_silence_nothing() {
        assert_eq!(
            manifest_findings("[package]\nname = \"a\"\n\n[lints]\nworkspace = true\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            manifest_findings("[lints]\nworkspace = true\n\n[lints.clippy]\nstyle = \"allow\"\n"),
            ["has a lint table of its own, `[lints.clippy]`"]
        );
        assert_eq!(
            manifest_findings("[package]\nname = \"a\"\n"),
            ["its `[lints]` table must be `workspace = true` alone"]
        );
        assert_eq!(
            workspace_lint_findings(
                "[workspace.lints.clippy]\npedantic = { level = \"warn\", priority = -1 }\ndisallowed-methods = \"allow\"\n"
            ),
            ["the workspace's lints name `disallowed_methods`"]
        );
    }
}
