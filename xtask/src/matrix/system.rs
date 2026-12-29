//! The last list of the matrix's file: what Verbatim relies on of Windows
//! beside the accessibility APIs. No list in the build names these calls, so a
//! row left out is found only in review.
//!
//! A block is a line `system <area>` and a line for each fact, indented by two
//! spaces, `<fact>: <state>`, in one of three states:
//!
//! - `supported <crate> <test path>`: GitHub runs the test, which is not
//!   ignored, or is in the matrix crate, whose ignored tests its `api-matrix`
//!   job runs.
//! - `by hand <crate> <test path>, <reason>`: the test is ignored, and run
//!   where there is what GitHub lacks.
//! - `planned <phase>`: a file in `docs/roadmap/`.
//!
//! A test's path is its modules from the crate's root, or from the root of its
//! test program of that name, and its function.

/// The matrix crate.
const MATRIX: &str = "verbatim-api-matrix";

/// The word a block of this list starts with.
pub const WORD: &str = "system ";

/// The files that may hold the module `modules` of the crate at `folder`, the
/// names of its path: its own, or, for a module `tests`, the one it is written
/// inside.
fn files(folder: &str, modules: &[&str]) -> Vec<String> {
    let mut files = Vec::new();
    let mut add = |modules: &[&str]| {
        let path = modules.join("/");
        if path.is_empty() {
            files.push(format!("{folder}/src/lib.rs"));
            return;
        }
        for root in ["src", "tests"] {
            files.push(format!("{folder}/{root}/{path}.rs"));
        }
        files.push(format!("{folder}/src/{path}/mod.rs"));
        files.push(format!("{folder}/tests/{path}/main.rs"));
    };
    add(modules);
    if let [outer @ .., "tests"] = modules {
        add(outer);
    }
    files
}

/// Whether the test at `path` of `package` is ignored, or none when there is
/// no such test.
fn ignored(package: &str, path: &str, read: &dyn Fn(&str) -> Option<String>) -> Option<bool> {
    let mut modules: Vec<&str> = path.split("::").collect();
    let name = modules.pop()?;
    crate::waits::CRATE_FOLDERS
        .iter()
        .flat_map(|folder| files(&format!("{folder}/{package}"), &modules))
        .collect::<Vec<_>>()
        .iter()
        .filter_map(|file| read(file))
        .flat_map(|source| super::tests(&source).0)
        .find(|test| test.name == name)
        .map(|test| test.ignored)
}

/// The problem with the state of one fact, if any, and the path of the matrix
/// crate's test it names.
fn state<'a>(
    state: &'a str,
    read: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<&'a str>, String> {
    if let Some(phase) = state.strip_prefix("planned ") {
        return match read(&format!("docs/roadmap/{phase}.md")) {
            Some(_) => Ok(None),
            None => Err(format!(
                "plans phase `{phase}`, which has no file in docs/roadmap/"
            )),
        };
    }
    let (named, by_hand) = if let Some(named) = state.strip_prefix("supported ") {
        (named, false)
    } else if let Some((named, reason)) = state
        .strip_prefix("by hand ")
        .and_then(|rest| rest.split_once(", "))
        && !reason.trim().is_empty()
    {
        (named, true)
    } else {
        return Err(format!(
            "`{state}` is none of `supported <crate> <test path>`, `by hand <crate> <test path>, <reason>` and `planned <phase>`"
        ));
    };
    let Some((package, path)) = named.split_once(' ') else {
        return Err(format!("`{named}` is not a crate and a test's path"));
    };
    let Some(ignored) = ignored(package, path, read) else {
        return Err(format!("`{package}` has no test `{path}`"));
    };
    if by_hand && !ignored {
        return Err(format!(
            "`{path}` is by hand, but is not ignored, so GitHub runs it"
        ));
    }
    if !by_hand && ignored && package != MATRIX {
        return Err(format!(
            "`{path}` is supported, but is ignored, so GitHub does not run it"
        ));
    }
    Ok((package == MATRIX).then_some(path))
}

/// Each problem of this list in the matrix file's `text`, one line each, and
/// the paths of the matrix crate's tests it names; `read` gives a file by its
/// path from the workspace root.
pub fn check<'a>(
    text: &'a str,
    read: &dyn Fn(&str) -> Option<String>,
) -> (Vec<&'a str>, Vec<String>) {
    let mut named = Vec::new();
    let mut problems = Vec::new();
    let rows = (1..)
        .zip(text.lines())
        .skip_while(|(_, line)| !line.starts_with(WORD))
        .filter(|(_, line)| {
            !(line.trim().is_empty() || line.starts_with('#') || line.starts_with(WORD))
        });
    for (number, line) in rows {
        let fact = line
            .strip_prefix("  ")
            .and_then(|fact| fact.split_once(": "));
        let found = match fact {
            Some((_, found)) => state(found, read),
            None => Err(format!("`{line}` is not `<fact>: <state>`, indented")),
        };
        match found {
            Ok(test) => named.extend(test),
            Err(problem) => problems.push(format!("{}:{number}: {problem}", super::FILE)),
        }
    }
    (named, problems)
}

#[cfg(test)]
mod tests {
    /// Each state is held to the tests and the phases there are, and a line
    /// that is no fact is refused.
    #[test]
    fn each_state_is_held_to_its_test_or_its_phase() {
        let read = |path: &str| {
            let run = "#[test]\nfn run() {}\n";
            let both =
                "mod tests {\n#[test]\nfn run() {}\n#[test]\n#[ignore = \"x\"]\nfn left() {}\n}\n";
            match path {
                "crates/sound/src/lib.rs" => Some(both),
                "crates/sound/tests/heard/main.rs" => Some(run),
                "crates/verbatim-api-matrix/src/system/hook.rs" => {
                    Some("#[test]\n#[ignore]\nfn given() {}\n")
                }
                "docs/roadmap/keys.md" => Some(""),
                _ => None,
            }
            .map(str::to_owned)
        };
        let good = "step Read\n  uia: anything\n\nsystem sound\n  a: supported sound tests::run\n  b: supported sound heard::run\n  c: by hand sound tests::left, needs a device\n  d: planned keys\n\nsystem hook\n  e: supported verbatim-api-matrix system::hook::given\n";
        assert_eq!(
            super::check(good, &read),
            (vec!["system::hook::given"], Vec::new())
        );
        let refused = |line: &str, problem: &str| {
            assert_eq!(
                super::check(&format!("system sound\n{line}\n"), &read),
                (
                    Vec::new(),
                    vec![format!("{}:2: {problem}", super::super::FILE)]
                )
            );
        };
        for (state, problem) in [
            (
                "supported sound tests::gone",
                "`sound` has no test `tests::gone`",
            ),
            (
                "supported quiet tests::run",
                "`quiet` has no test `tests::run`",
            ),
            (
                "supported sound",
                "`sound` is not a crate and a test's path",
            ),
            (
                "supported sound tests::left",
                "`tests::left` is supported, but is ignored, so GitHub does not run it",
            ),
            (
                "by hand sound tests::run, needs a device",
                "`tests::run` is by hand, but is not ignored, so GitHub runs it",
            ),
            (
                "planned nothing",
                "plans phase `nothing`, which has no file in docs/roadmap/",
            ),
            (
                "by hand sound tests::left",
                "`by hand sound tests::left` is none of `supported <crate> <test path>`, `by hand <crate> <test path>, <reason>` and `planned <phase>`",
            ),
        ] {
            refused(&format!("  a: {state}"), problem);
        }
        refused(
            "step Read",
            "`step Read` is not `<fact>: <state>`, indented",
        );
    }
}
