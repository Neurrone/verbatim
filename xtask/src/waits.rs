//! The `cargo xtask ci` check that test code waits for evidence, never for
//! time: it fails on a fixed
//! sleep or a retry loop anywhere in test code.
//!
//! Test code is every file under a folder named `tests` or `*_tests`, every
//! file named `tests.rs` or `*_tests.rs`, which holds a test module,
//! everything in the end-to-end
//! suite (`crates/verbatim-e2e`) and its agent (`crates/verbatim-agent`),
//! and every item marked `#[cfg(test)]` in any crate's or the xtask's
//! sources, found by matching its braces. A fixed
//! sleep is `thread::sleep`, `Sleep(`, PowerShell's `Start-Sleep`,
//! `park_timeout`, or `timeout /t`, wherever it appears, in strings too, so
//! a script a test writes is checked as well. A retry loop is a loop
//! variable, binding, or constant that counts retries or attempts (`for
//! attempt in`, `let mut retries`, `const MAX_ATTEMPTS`), outside comments
//! and strings.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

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

/// One finding: where, and what.
struct Finding {
    file: PathBuf,
    line: usize,
    text: String,
}

/// Runs the check from the workspace root `root`. Returns the findings in
/// test code as the error.
pub fn check(root: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    collect_crate_files(root, &mut files)?;
    collect_rust_files(&root.join("xtask"), &mut files)?;
    let mut in_tests = Vec::new();
    for file in files {
        // This check names what it looks for, in its own tests too.
        if file.ends_with(Path::new("xtask").join("src").join("waits.rs")) {
            continue;
        }
        let source =
            fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        let relative = file.strip_prefix(root).unwrap_or(&file).to_path_buf();
        let whole_file_is_test = is_test_file(&relative);
        let test_lines = if whole_file_is_test {
            vec![true; source.lines().count()]
        } else {
            cfg_test_lines(&source)
        };
        for (index, line) in source.lines().enumerate() {
            let code = strip_comments(line);
            let is_test = test_lines.get(index).copied().unwrap_or(false);
            let finding = || Finding {
                file: relative.clone(),
                line: index + 1,
                text: line.trim().to_owned(),
            };
            let sleeps = names_a_sleep(&code);
            let retries = is_test && names_a_retry(&strip_strings(&code));
            if is_test && (sleeps || retries) {
                in_tests.push(finding());
            }
        }
    }
    if in_tests.is_empty() {
        return Ok(());
    }
    let mut report = String::from(
        "test code must wait for evidence, not for time or by retrying (books/dev/src/reference/testing.md):\n",
    );
    for finding in &in_tests {
        let _ = writeln!(
            report,
            "  {}:{}: {}",
            finding.file.display(),
            finding.line,
            finding.text
        );
    }
    Err(report)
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

/// The folders that hold the workspace's crates.
pub(crate) const CRATE_FOLDERS: [&str; 1] = ["crates"];

/// Every `.rs` file of every crate under `root`, in each of
/// [`CRATE_FOLDERS`].
pub(crate) fn collect_crate_files(root: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    for folder in CRATE_FOLDERS {
        collect_rust_files(&root.join(folder), files)?;
    }
    Ok(())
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

/// For each line of `source`, whether it lies in an item marked
/// `#[cfg(test)]` ([`cfg_test_marks`]), outside comments and strings.
pub(crate) fn cfg_test_lines(source: &str) -> Vec<bool> {
    let code: Vec<String> = source
        .lines()
        .map(|line| strip_strings(&strip_comments(line)))
        .collect();
    cfg_test_marks(&code)
}

/// For each line of `code`, already stripped of comments and strings,
/// whether it lies in an item marked `#[cfg(test)]`: from the attribute to
/// the item's end ([`item_end`]), or, for a field or a variant on one line,
/// to the end of that line ([`one_line_field`]).
pub(crate) fn cfg_test_marks(code: &[String]) -> Vec<bool> {
    let mut marked = vec![false; code.len()];
    let mut index = 0;
    while index < code.len() {
        if code[index].trim() == "#[cfg(test)]" {
            let end = one_line_field(code, index).unwrap_or_else(|| item_end(code, index));
            marked[index..end].fill(true);
            index = end;
        } else {
            index += 1;
        }
    }
    marked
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

/// Whether `code` binds a name that counts retries or attempts: the name
/// after `for`, `let`, `let mut`, `const`, or `static` has a retry or an
/// attempt among its words.
fn names_a_retry(code: &str) -> bool {
    let words: Vec<&str> = code
        .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .filter(|word| !word.is_empty())
        .collect();
    words.iter().enumerate().any(|(index, word)| {
        if !BINDERS.contains(word) {
            return false;
        }
        let name = match words.get(index + 1) {
            Some(&"mut") => words.get(index + 2),
            other => other,
        };
        name.is_some_and(|name| {
            name.split('_')
                .flat_map(split_camel)
                .any(|part| RETRIES.contains(&part.to_ascii_lowercase().as_str()))
        })
    })
}

/// The words of an identifier written in camel case, as well as itself
/// when it has none; snake case is already split at its underscores.
fn split_camel(word: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    for character in word.chars() {
        if character.is_ascii_uppercase()
            && current
                .chars()
                .last()
                .is_some_and(|last| last.is_ascii_lowercase())
        {
            words.push(std::mem::take(&mut current));
        }
        current.push(character);
    }
    words.push(current);
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cfg_test_module_is_test_code_to_its_closing_brace() {
        let source = "fn production() {}\n#[cfg(test)]\nmod tests {\n    fn a() {\n    }\n}\nfn after() {}\n";
        assert_eq!(
            cfg_test_lines(source),
            [false, true, true, true, true, true, false]
        );
    }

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

    #[test]
    fn a_sleep_in_a_script_a_test_writes_is_found() {
        let code = strip_comments("const SCRIPT: &str = \"Start-Sleep 1\"; // nothing");
        assert!(names_a_sleep(&code));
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
    fn the_end_to_end_suite_and_its_agent_are_test_code() {
        assert!(is_test_file(Path::new("crates/verbatim-e2e/src/speech.rs")));
        assert!(is_test_file(Path::new("crates/verbatim-agent/src/wait.rs")));
        assert!(is_test_file(Path::new("crates/mockapp/tests/events.rs")));
        assert!(!is_test_file(Path::new("old/verbatim-app/src/main.rs")));
    }

    #[test]
    fn a_test_module_in_a_file_of_its_own_is_test_code() {
        assert!(is_test_file(Path::new(
            "crates/verbatim-control/src/plane/tests.rs"
        )));
        assert!(is_test_file(Path::new(
            "crates/verbatim-process/src/log_tests.rs"
        )));
        assert!(is_test_file(Path::new(
            "crates/verbatim-reader-rules-rewrite/src/execute/calls_tests/objects.rs"
        )));
        assert!(!is_test_file(Path::new(
            "crates/verbatim-control/src/plane/serving.rs"
        )));
    }
}
