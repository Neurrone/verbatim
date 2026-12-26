//! The targets a manifest gives no test program (`test = false`), so that a
//! build does not link one with no test in it. Cargo says nothing of a test
//! added to such a target, which would never run: this check refuses it
//! instead.

use std::collections::BTreeMap;

use serde_json::Value;

/// Each target of a package of `metadata` whose manifest turns its tests off
/// though its sources, from `sources_of`, hold one. Where another library or
/// program of the package is tested, which file is whose is not worked out: a
/// program with its tests off is then its one file, with no `mod name;`.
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
        let targets: Vec<Value> = list(&package["targets"])
            .into_iter()
            .filter(|target| {
                list(&target["kind"])
                    .iter()
                    .any(|kind| kind == "bin" || kind == "lib" || kind == "proc-macro")
            })
            .collect();
        let own = || sources.iter().filter(|(path, _)| path.contains("/src/"));
        let one_tested = targets.iter().any(|target| target["test"] != false);
        for target in &targets {
            let called = format!("{name}'s {}", text(&target["name"]));
            if target["test"] == false {
                let root = text(&target["src_path"]).replace('\\', "/");
                for (path, source) in own() {
                    if one_tested && !root.ends_with(path.as_str()) {
                        continue;
                    }
                    if source.lines().any(is_test) {
                        problems.push(format!(
                            "{path} holds a test, which never runs: {called} has `test = false`"
                        ));
                    }
                    if one_tested && source.lines().any(is_module_file) {
                        problems.push(format!(
                            "{path} declares a module file, so {called} may not have `test = false`"
                        ));
                    }
                }
            }
        }
    }
    problems
}

/// Whether `line` makes a test.
fn is_test(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("#[test]") || line.starts_with("proptest!")
}

/// Whether `line` declares a module held in a file of its own.
fn is_module_file(line: &str) -> bool {
    let line = line.trim();
    line.ends_with(';') && line.split_whitespace().take(2).any(|word| word == "mod")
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
}
