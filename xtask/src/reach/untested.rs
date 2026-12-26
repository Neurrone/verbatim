//! The targets a build makes no test program of (`test = false`, and an
//! example without `test = true`), so that a build does not link one with no
//! test in it. Cargo says nothing of a test added to such a target, which
//! would never run: this check refuses it instead.
//!
//! A test is `#[test]` or `proptest!` anywhere on a line, outside a line
//! comment and a string that ends on its line. One that another macro makes, or
//! that is in a file a `#[path]` or an `include!` names, is not seen. Build
//! scripts are left out: cargo never tests one, whatever its manifest says.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::waits::{strip_comments, strip_strings};

/// Each target of a package of `metadata` that is not tested though its
/// sources, from `sources_of`, hold a test, or whose sources cannot be told.
///
/// A library or program whose package tests no library or program has every
/// file under `src` for its sources. Where another is tested, which file is
/// whose is not worked out: one with its tests off is then its root file
/// alone, with no `mod name;`. So is any target whose root is outside `src`,
/// but for a `main.rs`, whose whole folder is read.
pub fn untested(
    metadata: &Value,
    sources_of: &BTreeMap<String, Vec<(String, String)>>,
) -> Vec<String> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let mut problems = Vec::new();
    for package in list(&metadata["packages"]) {
        let name = text(&package["name"]);
        let Some(sources) = sources_of.get(&name) else {
            continue;
        };
        let targets = list(&package["targets"]);
        let is = |target: &Value, kinds: &[&str]| {
            list(&target["kind"])
                .iter()
                .any(|kind| kinds.iter().any(|wanted| kind == wanted))
        };
        // A library's kinds are its crate types, so it is what is left.
        let of_src = |target: &Value| !is(target, &["test", "example", "bench", "custom-build"]);
        let one_tested = targets
            .iter()
            .any(|target| of_src(target) && target["test"] != false);
        for target in &targets {
            if target["test"] != false || is(target, &["custom-build"]) {
                continue;
            }
            let called = format!("{name}'s {}", text(&target["name"]));
            let src_path = text(&target["src_path"]).replace('\\', "/");
            let Some((root, _)) = sources
                .iter()
                .find(|(path, _)| src_path.ends_with(&format!("/{path}")))
            else {
                problems.push(format!(
                    "{called} has `test = false`, and its root file {src_path} is none of the package's sources read, so a test there would go unseen"
                ));
                continue;
            };
            let in_src = root.contains("/src/");
            let folder = root.strip_suffix("main.rs").filter(|_| !in_src);
            let all_of_src = of_src(target) && !one_tested;
            for (path, source) in sources {
                let of_root = path == root || folder.is_some_and(|folder| path.starts_with(folder));
                let of_target = of_root || (all_of_src && path.contains("/src/"));
                if !of_target {
                    continue;
                }
                if source.lines().any(is_test) {
                    problems.push(format!(
                        "{path} holds a test, which never runs: {called} has `test = false`"
                    ));
                }
                let modules_read = folder.is_some() || (in_src && all_of_src);
                if path == root && !modules_read && source.lines().any(is_module_file) {
                    problems.push(format!(
                        "{path} declares a module file, so {called} may not have `test = false`"
                    ));
                }
            }
        }
    }
    problems
}

/// Whether `line` makes a test.
fn is_test(line: &str) -> bool {
    let line = strip_strings(&strip_comments(line));
    line.contains("#[test]") || line.contains("proptest!")
}

/// Whether `line` declares a module held in a file of its own: `mod name;`,
/// whatever else is on the line.
fn is_module_file(line: &str) -> bool {
    let code = strip_strings(&strip_comments(line));
    let mut statements: Vec<&str> = code.split(';').collect();
    // What follows the last `;` is no whole statement.
    statements.pop();
    statements
        .iter()
        .any(|statement| statement.split_whitespace().rev().nth(1) == Some("mod"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A test or a module file is refused where the manifest leaves its
    /// target out of the tests, and nowhere else.
    #[test]
    fn a_test_in_a_target_left_out_of_the_tests_is_refused() {
        let target = |kind: &str, name: &str, file: &str, test: bool| json!({"kind": [kind], "name": name, "src_path": format!(r"F:\w\crates\{file}"), "test": test});
        let metadata = json!({"packages": [
            {"name": "none", "targets": [target("lib", "none", r"none\src\lib.rs", false)]},
            {"name": "some", "targets": [
                target("lib", "some", r"some\src\lib.rs", true),
                target("bin", "tool", r"some\src\main.rs", false),
                target("test", "t", r"some\tests\t.rs", true),
            ]},
        ]});
        let found = |files: &[(&str, &str, &str)]| {
            let mut sources = BTreeMap::<_, Vec<_>>::new();
            for (package, path, source) in files {
                sources
                    .entry((*package).to_owned())
                    .or_default()
                    .push((format!("crates/{path}"), (*source).to_owned()));
            }
            untested(&metadata, &sources)
        };
        let test = "    #[test]\n    fn a() {}\n";
        assert_eq!(
            found(&[
                ("none", "none/src/lib.rs", "mod a;\n"),
                ("none", "none/tests/t.rs", test),
                ("some", "some/src/lib.rs", test),
                ("some", "some/src/a.rs", test),
                ("some", "some/src/main.rs", "fn main() {}\n"),
            ]),
            Vec::<String>::new()
        );
        assert_eq!(
            found(&[
                ("none", "none/src/lib.rs", "mod a;\n"),
                ("none", "none/src/a.rs", test),
                ("some", "some/src/main.rs", &format!("mod a;\n{test}")),
            ]),
            [
                "crates/none/src/a.rs holds a test, which never runs: none's none has `test = false`",
                "crates/some/src/main.rs holds a test, which never runs: some's tool has `test = false`",
                "crates/some/src/main.rs declares a module file, so some's tool may not have `test = false`",
            ]
        );
    }

    /// What the check finds in one package `p` whose one untested target is of
    /// `kind` with the root file `file`, beside a tested library, given the
    /// package's sources.
    fn found_in(kind: &str, file: &str, sources: &[(&str, &str)]) -> Vec<String> {
        let metadata = json!({"packages": [{"name": "p", "targets": [
            {"kind": ["lib"], "name": "p", "src_path": r"F:\w\crates\p\src\lib.rs", "test": true},
            {"kind": [kind], "name": "t", "src_path": format!(r"F:\w\crates\p\{file}"), "test": false},
        ]}]});
        let sources = sources
            .iter()
            .map(|(path, source)| (format!("crates/p/{path}"), (*source).to_owned()))
            .collect();
        untested(&metadata, &BTreeMap::from([("p".to_owned(), sources)]))
    }

    /// A target of any kind is judged, by its root file wherever that lies.
    #[test]
    fn a_target_of_any_kind_is_judged_by_its_root() {
        let test = "#[test] fn a() {}\n";
        for (kind, file, path) in [
            ("test", r"tests\t.rs", "tests/t.rs"),
            ("example", r"examples\t.rs", "examples/t.rs"),
            ("bench", r"benches\t.rs", "benches/t.rs"),
            ("cdylib", r"src\t.rs", "src/t.rs"),
            ("rlib", r"src\t.rs", "src/t.rs"),
            ("dylib", r"src\t.rs", "src/t.rs"),
            ("bin", r"tools\t.rs", "tools/t.rs"),
        ] {
            assert_eq!(
                found_in(kind, file, &[("src/lib.rs", test), (path, test)]),
                [format!(
                    "crates/p/{path} holds a test, which never runs: p's t has `test = false`"
                )],
                "{kind}"
            );
            assert_eq!(
                found_in(kind, file, &[(path, "mod a;\n")]),
                [format!(
                    "crates/p/{path} declares a module file, so p's t may not have `test = false`"
                )],
                "{kind}"
            );
        }
        assert_eq!(
            found_in("custom-build", "build.rs", &[("build.rs", test)]),
            Vec::<String>::new()
        );
    }

    /// A `main.rs` outside `src` has its folder's files for its modules.
    #[test]
    fn a_main_file_outside_src_is_read_with_its_folder() {
        assert_eq!(
            found_in(
                "example",
                r"examples\t\main.rs",
                &[
                    ("examples/t/main.rs", "mod a;\n"),
                    ("examples/t/a.rs", "#[test]\n"),
                    ("examples/other/a.rs", "#[test]\n"),
                ]
            ),
            ["crates/p/examples/t/a.rs holds a test, which never runs: p's t has `test = false`"]
        );
    }

    /// A root file that is not among the sources read is a problem, not a
    /// target with no test.
    #[test]
    fn a_root_that_was_not_read_is_refused() {
        assert_eq!(
            found_in("bin", r"..\shared\t.rs", &[("src/lib.rs", "")]),
            [
                "p's t has `test = false`, and its root file F:/w/crates/p/../shared/t.rs is none of the package's sources read, so a test there would go unseen"
            ]
        );
    }

    /// A test is seen anywhere on its line, but not in a comment or a string.
    #[test]
    fn a_test_is_seen_anywhere_in_a_line_of_code() {
        assert!(is_test("mod tests { #[test] fn a() {} }"));
        assert!(is_test("#[cfg(windows)] #[test]"));
        assert!(is_test("    proptest! {"));
        assert!(!is_test("// #[test]"));
        assert!(!is_test(r##"let text = "#[test]";"##));
    }

    /// A module file is seen beside an attribute and before a comment, and a
    /// module with its body on the line is none.
    #[test]
    fn a_module_file_is_seen_beside_other_text() {
        let missed: Vec<&str> = [
            "mod tool;",
            "pub(crate) mod a;",
            "mod tool; // the parser",
            "#[cfg(windows)] pub mod a;",
            "mod a; mod b;",
            "#[rustfmt::skip] mod a; use a::B;",
        ]
        .into_iter()
        .filter(|line| !is_module_file(line))
        .collect();
        assert_eq!(missed, Vec::<&str>::new());
        for line in [
            "// mod tool;",
            "mod tests { use super::*; }",
            r#"let text = "mod a;";"#,
            "model;",
            "use a::mod_b;",
        ] {
            assert!(!is_module_file(line), "{line}");
        }
    }
}
