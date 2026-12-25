//! The committed rules load: NVDA's corrections under
//! `docs/porting/rules/`, and every example of the design and the
//! Extensions guide.
//!
//! What a file needs of a later step is refused as not supported yet. Those
//! refusals must be its only ones, and without what they name it must load,
//! so that every rule becomes typed.

#![allow(clippy::panic, clippy::unwrap_used, clippy::wildcard_enum_match_arm)]

mod supported;

use std::fs;
use std::path::{Path, PathBuf};

use supported::{all, inline};
use toml::{Table, Value};
use verbatim_extension_rules::{Module, Origin, load};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every file under `folder` whose name ends in `ending`, in its folders
/// too.
fn files(folder: &Path, ending: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path, ending));
        } else if path.to_string_lossy().ends_with(ending) {
            found.push(path);
        }
    }
    found.sort();
    found
}

/// The value with a plain text in place of every message of a module's own.
fn without_messages(value: Value) -> Value {
    match value {
        Value::Table(table) if table.len() == 1 && table.contains_key("message") => {
            Value::String("a message".to_owned())
        }
        Value::Table(table) => Value::Table(
            table
                .into_iter()
                .map(|(key, value)| (key, without_messages(value)))
                .collect(),
        ),
        Value::Array(list) => Value::Array(list.into_iter().map(without_messages).collect()),
        other @ (Value::String(_)
        | Value::Integer(_)
        | Value::Float(_)
        | Value::Boolean(_)
        | Value::Datetime(_)) => other,
    }
}

/// Loads a module, without what comes later if that is all it is refused
/// for.
fn loaded(place: &str, text: &str) -> Module {
    let refusals = match load(text, Origin::BuiltIn, &all()) {
        Ok(module) => return module,
        Err(refusals) => refusals,
    };
    for refusal in &refusals {
        let is_later = refusal
            .reason
            .ends_with("is not supported by this version of Verbatim yet");
        assert!(is_later, "{place}: {refusal}");
    }
    let mut table: Table = text.parse().unwrap();
    table.remove("typing-echo");
    let text = inline(&without_messages(Value::Table(table)));
    load(&text, Origin::BuiltIn, &all()).unwrap_or_else(|refusals| panic!("{place}: {refusals:#?}"))
}

#[test]
fn every_rule_for_nvdas_corrections_loads() {
    let mut rules = 0;
    for path in files(&repository().join("docs/porting/rules"), ".rules.toml") {
        let collection: Table = fs::read_to_string(&path).unwrap().parse().unwrap();
        // A file of comments alone is a part of NVDA with no rule.
        let Some(modules) = collection.get("file").and_then(Value::as_array) else {
            assert!(collection.is_empty(), "{}", path.display());
            continue;
        };
        for (number, module) in modules.iter().enumerate() {
            let place = format!("{}, file {}", path.display(), number + 1);
            let written = module.get("rules").and_then(Value::as_array);
            let module = loaded(&place, &inline(module));
            assert_eq!(module.warnings, [], "{place}");
            assert_eq!(module.rules.len(), written.map_or(0, Vec::len), "{place}");
            rules += module.rules.len();
        }
    }
    // As the folder's readme counts them, so that a folder read wrongly
    // does not pass. The count falls as rules move into built-in modules.
    assert_eq!(rules, 274);
}

/// The TOML blocks of a page that hold rules, each with whether the text
/// between its heading and the block says that it is for `any` application.
fn examples(page: &str) -> Vec<(usize, String, bool)> {
    let mut found = Vec::new();
    let mut section = String::new();
    let mut lines = (1..).zip(page.lines());
    while let Some((number, line)) = lines.next() {
        if line.trim() == "```toml" {
            let block: Vec<&str> = lines
                .by_ref()
                .map(|(_, line)| line)
                .take_while(|line| line.trim() != "```")
                .collect();
            if block.iter().any(|line| line.trim() == "[[rules]]") {
                found.push((number, block.join("\n"), section.contains("`any`")));
            }
        } else if line.starts_with('#') {
            section.clear();
        } else {
            section.push_str(line);
        }
    }
    found
}

#[test]
fn every_documented_example_loads() {
    let mut pages = files(&repository().join("books/extensions/src"), ".md");
    pages.extend(files(&repository().join("docs/design"), ".md"));
    let mut count = 0;
    for path in pages {
        let page = fs::read_to_string(&path).unwrap();
        for (line, block, is_any) in examples(&page) {
            count += 1;
            // An example of one rule leaves out what its file starts with.
            let has_applications = block.lines().any(|line| line.starts_with("applications ="));
            let head = match (has_applications, is_any) {
                (true, _) => "",
                (false, true) => "applications = \"any\"\n",
                (false, false) => "applications = [\"an-application\"]\n",
            };
            let place = format!("{}, line {line}", path.display());
            let module = loaded(&place, &format!("{head}{block}"));
            assert!(!module.rules.is_empty(), "{place}");
        }
    }
    assert!(count >= 8, "{count} examples");
}
