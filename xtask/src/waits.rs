//! The `cargo xtask ci` check that test code waits for evidence, never for
//! time: it fails on a fixed sleep or a retry loop anywhere in test code.
//!
//! Test code is every file [`is_test_file`] names and every item marked as it
//! ([`requires_test`]), found by matching its braces. A fixed sleep is one of
//! [`SLEEPS`] outside comments, in strings too, so a script a test writes is
//! checked as well. A retry loop is a loop variable, binding or constant
//! with a retry or an attempt among its words (`for attempt in`, `let mut
//! retries`, `const MAX_ATTEMPTS`), outside comments and strings.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) use xtask::{CRATE_FOLDERS, DETERMINISTIC};

/// What a fixed sleep looks like.
const SLEEPS: [&str; 5] = [
    "thread::sleep",
    "Sleep(",
    "Start-Sleep",
    "park_timeout",
    "timeout /t",
];

/// The wake of Core's wait for a job's `cx.sleep`, whose name ends as Win32's
/// `Sleep` does.
const CORE_WAKE: &str = "Wake::Sleep(";

/// The words a retry loop's counter is named with.
const RETRIES: [&str; 4] = ["retry", "retries", "attempt", "attempts"];

/// The keywords that bind a name: a loop variable, a binding, a constant.
const BINDERS: [&str; 4] = ["for", "let", "const", "static"];

/// Folders whose every source file is test code.
const TEST_CRATES: [&str; 2] = ["crates/verbatim-e2e", "crates/verbatim-agent"];

/// Runs the check from the workspace root `root`. Returns the findings in
/// test code as the error.
pub fn check(root: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    collect_crate_files(root, &mut files)?;
    collect_rust_files(&root.join("xtask"), &mut files)?;
    let mut findings = String::new();
    for file in files {
        // This check names what it looks for, in its own tests too.
        if file.ends_with(Path::new("xtask").join("src").join("waits.rs")) {
            continue;
        }
        let source =
            fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        let relative = file.strip_prefix(root).unwrap_or(&file);
        for (line, text) in waits_in(relative, &source) {
            let _ = writeln!(findings, "  {}:{line}: {text}", relative.display());
        }
    }
    if findings.is_empty() {
        return Ok(());
    }
    Err(format!(
        "test code must wait for evidence, not for time or by retrying (books/dev/src/reference/testing.md):\n{findings}"
    ))
}

/// The fixed sleeps and retry loops in the test code of `source`, the file at
/// `relative` from the workspace root: each one's line number and text.
fn waits_in<'a>(relative: &Path, source: &'a str) -> Vec<(usize, &'a str)> {
    let whole = is_test_file(relative);
    let marked = cfg_test_lines(source);
    source
        .lines()
        .zip(marked)
        .zip(1..)
        .filter(|((line, marked), _)| {
            let code = strip_comments(line);
            (whole || *marked) && (names_a_sleep(&code) || names_a_retry(&strip_strings(&code)))
        })
        .map(|((line, _), number)| (number, line.trim()))
        .collect()
}

/// Whether every line of the file at `relative` (from the workspace root)
/// is test code.
pub(crate) fn is_test_file(relative: &Path) -> bool {
    let path = relative.to_string_lossy().replace('\\', "/");
    TEST_CRATES
        .iter()
        .any(|folder| path.starts_with(&format!("{folder}/")))
        || path
            .split('/')
            .map(|part| part.strip_suffix(".rs").unwrap_or(part))
            .any(|part| part == "tests" || part.ends_with("_tests"))
}

/// Every `.rs` file of every crate under `root`.
pub(crate) fn collect_crate_files(root: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    collect_rust_files(&root.join(CRATE_FOLDERS[0]), files)
}

/// The name of the crate that holds the file at `path`, from the workspace
/// root with `/` between names, or `None` outside [`CRATE_FOLDERS`].
pub(crate) fn crate_of(path: &str) -> Option<&str> {
    CRATE_FOLDERS
        .iter()
        .rev()
        .find_map(|folder| path.strip_prefix(folder)?.strip_prefix('/'))?
        .split('/')
        .next()
}

/// The folder of crate `name` under `root`, from `root` with `/` between
/// names, or `None` when no crate folder holds it.
pub(crate) fn crate_folder(root: &Path, name: &str) -> Option<String> {
    CRATE_FOLDERS
        .iter()
        .map(|folder| format!("{folder}/{name}"))
        .find(|path| root.join(path).is_dir())
}

/// Every `.rs` file under `folder`, skipping build output.
pub(crate) fn collect_rust_files(folder: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", folder.display()))?;
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name == "target") {
                continue;
            }
            collect_rust_files(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

/// For each line of `source`, whether it lies in an item marked as
/// test code ([`cfg_test_marks`]), outside comments and strings.
pub(crate) fn cfg_test_lines(source: &str) -> Vec<bool> {
    let code: Vec<String> = source
        .lines()
        .map(|line| strip_strings(&strip_comments(line)))
        .collect();
    cfg_test_marks(&code)
}

/// For each line of `code`, already stripped of comments and strings,
/// whether it lies in an item marked as test code ([`requires_test`]): from the
/// attribute to the item's end ([`item_end`]), or, for a field or a variant on one line,
/// to the end of that line ([`one_line_field`]).
pub(crate) fn cfg_test_marks(code: &[String]) -> Vec<bool> {
    let mut marked = vec![false; code.len()];
    let mut index = 0;
    while index < code.len() {
        if requires_test(&code[index]) {
            let end = one_line_field(code, index).unwrap_or_else(|| item_end(code, index));
            marked[index..end].fill(true);
            index = end;
        } else {
            index += 1;
        }
    }
    marked
}

/// Whether `line` is an attribute that only a test build meets:
/// `#[cfg(test)]`, or a `#[cfg(all(...))]` with `test` itself among its
/// conditions. One inside an `any` or a `not` requires nothing.
pub(crate) fn requires_test(line: &str) -> bool {
    let attribute = line.trim().strip_prefix("#[cfg(");
    let Some(condition) = attribute.and_then(|rest| rest.strip_suffix(")]")) else {
        return false;
    };
    let all = condition.strip_prefix("all(");
    let all = all.and_then(|rest| rest.strip_suffix(')'));
    let mut depth = 0_i64;
    let separates = |character: char| {
        match character {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        character == ',' && depth == 0
    };
    let mut conditions = all.unwrap_or(condition).split(separates);
    conditions.any(|condition| condition.trim() == "test")
}

/// The line after a field or a variant that the attributes on line `start`
/// and on, already stripped of comments and strings, mark, where it stands on
/// one line: its first line after them ends in a comma outside any
/// parentheses or brackets. A field's comma ends it, as `item_end` would read
/// past it to the struct's end; none for any other item.
fn one_line_field(code: &[String], start: usize) -> Option<usize> {
    let mut after = (start..code.len()).skip_while(|line| code[*line].trim().starts_with("#["));
    let line = after.next()?;
    let text = code[line].trim_end();
    let mut depth = 0_i64;
    for character in text.chars() {
        match character {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    (depth == 0 && text.ends_with(',')).then_some(line + 1)
}

/// The line after the end of the item that starts on line `start` of
/// `code`, already stripped of comments and strings: the line on which the
/// first brace it opens closes, or, when a line ends in `;` before any
/// brace opens, that line, as a `mod name;` or a `use` does.
pub(crate) fn item_end(code: &[String], start: usize) -> usize {
    let mut depth = 0_i64;
    let mut opened = false;
    let mut end = start;
    while end < code.len() {
        let line = &code[end];
        for character in line.chars() {
            match character {
                '{' => {
                    depth += 1;
                    opened = true;
                }
                '}' => depth -= 1,
                _ => {}
            }
        }
        end += 1;
        if (opened && depth <= 0) || (!opened && line.trim_end().ends_with(';')) {
            break;
        }
    }
    end
}

/// `line` without a `//` comment, ignoring `//` inside a string.
pub(crate) fn strip_comments(line: &str) -> String {
    let mut in_string = false;
    let mut escaped = false;
    let characters: Vec<char> = line.chars().collect();
    for (index, &character) in characters.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            continue;
        }
        if character == '"' {
            in_string = true;
        } else if character == '/' && characters.get(index + 1) == Some(&'/') {
            return characters[..index].iter().collect();
        }
    }
    line.to_owned()
}

/// `code` with the contents of its string literals removed.
pub(crate) fn strip_strings(code: &str) -> String {
    let mut out = String::new();
    let mut in_string = false;
    let mut escaped = false;
    for character in code.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
                out.push('"');
            }
            continue;
        }
        if character == '"' {
            in_string = true;
        }
        out.push(character);
    }
    out
}

/// Whether `code` holds a fixed sleep ([`SLEEPS`]). Core's [`CORE_WAKE`]
/// is none: it is a time Core's wait is given, not a call that sleeps.
fn names_a_sleep(code: &str) -> bool {
    let code = code.replace(CORE_WAKE, "");
    SLEEPS.iter().any(|sleep| code.contains(sleep))
}

/// Whether `code` binds a name with one of [`RETRIES`] among its words: the
/// name after one of [`BINDERS`], or after its `mut`.
fn names_a_retry(code: &str) -> bool {
    let mut words = code
        .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .filter(|word| !word.is_empty() && *word != "mut")
        .peekable();
    while let Some(word) = words.next() {
        let bound = words.peek().filter(|_| BINDERS.contains(&word));
        if bound.is_some_and(|name| {
            name.split('_')
                .any(|part| RETRIES.contains(&part.to_ascii_lowercase().as_str()))
        }) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A field marked `#[cfg(test)]` is test code to its comma, the fields
    /// after it product code, as a record's `NotSend` marker after one is; a
    /// marked function whose signature or `where` clause spans lines is test
    /// code to its closing brace.
    #[test]
    fn a_cfg_test_field_is_test_code_to_its_comma() {
        let source = "struct A {\n    #[cfg(test)]\n    #[serde(with = \"x\")]\n    kept: Vec<(u32, u32)>,\n    _not_send: NotSend,\n}\n";
        assert_eq!(
            cfg_test_lines(source),
            [false, true, true, true, false, false]
        );
        let source = "#[cfg(test)]\nfn a<T>(\n    t: T,\n) -> u32\nwhere\n    T: Clone,\n{\n    1\n}\nfn after() {}\n";
        assert_eq!(
            cfg_test_lines(source),
            [true, true, true, true, true, true, true, true, true, false]
        );
        // A test module in a file of its own ends at its declaration, and a
        // marked item after it is test code too.
        let source = "#[cfg(test)]\nmod tests;\nuse self::charge::{Abandoned, InCharge};\n#[cfg(test)]\nfn helper() {\n}\nfn after() {}\n";
        assert_eq!(
            cfg_test_lines(source),
            [true, true, false, true, true, true, false]
        );
    }

    /// Of the conditions that name `test`, only those no other build meets
    /// mark test code.
    #[test]
    fn a_condition_marks_test_code_only_when_it_requires_test() {
        for marks in [
            "#[cfg(test)]",
            "    #[cfg(all(test, windows))]",
            "#[cfg(all(any(unix, windows), test))]",
        ] {
            assert!(requires_test(marks), "{marks}");
        }
        for other in [
            "#[cfg(any(test, windows))]",
            "#[cfg(not(test))]",
            "#[cfg(all(any(unix, test, windows), windows))]",
            "#[cfg(all(not(test), windows))]",
            "#[cfg(windows)]",
            "mod test;",
        ] {
            assert!(!requires_test(other), "{other}");
        }
    }

    #[test]
    fn retries_are_found_in_identifiers_not_in_comments_or_strings() {
        assert!(names_a_retry(&strip_strings(&strip_comments(
            "for attempt in 0..3 {"
        ))));
        assert!(names_a_retry("let mut retries = 0;"));
        assert!(names_a_retry("const MAX_ATTEMPTS: u32 = 3;"));
        assert!(!names_a_retry(
            "fn a_failed_enumeration_presents_nothing_and_allows_a_retry() {"
        ));
        assert!(!names_a_retry(&strip_strings(&strip_comments(
            "// a retry would be wrong"
        ))));
        assert!(!names_a_retry(&strip_strings(
            "panic!(\"retry with --port\");"
        )));
    }

    /// Every kind of wait is found in a test file and in a `#[cfg(test)]`
    /// item, by its line; product code and comments are left alone.
    #[test]
    fn each_kind_of_wait_is_found_in_test_code_alone() {
        let waits = "std::thread::sleep(x);\nunsafe { Sleep(10) };\nrun(\"Start-Sleep 1\");\nstd::thread::park_timeout(x);\nrun(\"timeout /t 5\");\nfor attempt in 0..3 {}\nlet mut retries = 0;\n// thread::sleep, for attempt in\n";
        let lines = |file, source: &str| -> Vec<usize> {
            let found = waits_in(Path::new(file), source);
            found.into_iter().map(|(line, _)| line).collect()
        };
        assert_eq!(
            lines("crates/mockapp/tests/events.rs", waits),
            [1, 2, 3, 4, 5, 6, 7]
        );
        assert_eq!(lines("crates/mockapp/src/main.rs", waits), [] as [usize; 0]);
        // A block that closes in the module does not end it.
        let module = format!(
            "fn a() {{}}\n#[cfg(test)]\nmod tests {{\n    fn b() {{\n    }}\n{waits}}}\nfn after() {{ std::thread::sleep(x); }}\n"
        );
        assert_eq!(
            lines("crates/mockapp/src/main.rs", &module),
            [6, 7, 8, 9, 10, 11, 12]
        );
    }

    #[test]
    fn win32s_sleep_is_found_and_cores_wake_is_not() {
        assert!(names_a_sleep("unsafe { Threading::Sleep(10) };"));
        assert!(names_a_sleep(
            "shell.wait(Some(Wake::Sleep(at))); Sleep(10);"
        ));
        assert!(!names_a_sleep("shell.wait(Some(Wake::Sleep(at)))"));
    }

    #[test]
    fn a_test_module_in_a_file_of_its_own_and_the_suites_crates_are_test_code() {
        assert!(is_test_file(Path::new("crates/verbatim-e2e/src/speech.rs")));
        assert!(is_test_file(Path::new("crates/verbatim-agent/src/wait.rs")));
        assert!(!is_test_file(Path::new(
            "crates/verbatim-e2e-commands/src/suite.rs"
        )));
        assert!(is_test_file(Path::new(
            "crates/verbatim-control/src/plane/tests.rs"
        )));
        assert!(is_test_file(Path::new(
            "crates/verbatim-process-record/src/log_tests.rs"
        )));
        assert!(is_test_file(Path::new(
            "crates/deterministic/verbatim-reading/src/execute/calls_tests/objects.rs"
        )));
        assert!(!is_test_file(Path::new(
            "crates/verbatim-control/src/plane/serving.rs"
        )));
    }
}
