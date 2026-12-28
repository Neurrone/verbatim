//! The committed rules load: the built-in modules of `extensions/builtin/`,
//! NVDA's corrections under `docs/porting/rules/`, and every example of the design, the
//! porting guide and the Extensions guide.
//!
//! What a file needs of a later step is refused as not supported yet. Those
//! refusals must be its only ones, and without what they name it must load,
//! so that every rule becomes typed.
//!
//! Verbatim's own rules are also all written alike: a brace in a match opens
//! only an entry of a list. TOML reads dots and braces as one, so the parser
//! takes both from anyone else.

#![expect(
    clippy::disallowed_methods,
    reason = "the rules are the repository's own files"
)]

use std::fs;
use std::path::{Path, PathBuf};

use crate::supported::{all, inline};
use toml::de::{DeTable, DeValue};
use toml::{Spanned, Table, Value};
use verbatim_extension_rules::{Module, load};
use verbatim_rule_types::Origin;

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

/// The keys in the matches of a file whose value opens a brace.
fn braces_in_matches(text: &str) -> Vec<String> {
    fn see(text: &str, path: &str, value: &Spanned<DeValue<'_>>, found: &mut Vec<String>) {
        match value.get_ref() {
            DeValue::Table(table) => {
                for (key, inner) in table {
                    let path = format!("{path}.{}", key.get_ref());
                    let is_table = inner.get_ref().is_table();
                    if is_table && text.get(inner.span()).unwrap().starts_with('{') {
                        found.push(path.clone());
                    }
                    see(text, &path, inner, found);
                }
            }
            DeValue::Array(list) => {
                for each in list {
                    see(text, path, each, found);
                }
            }
            _ => {}
        }
    }
    let file = DeTable::parse(text).unwrap();
    let mut found = Vec::new();
    for (kind, rules) in file.get_ref() {
        for rule in rules.get_ref().as_array().into_iter().flatten() {
            if let Some(matched) = rule.get_ref().get("match") {
                see(text, kind.get_ref(), matched, &mut found);
            }
        }
    }
    found
}

#[test]
fn a_brace_in_a_match_is_found_unless_it_opens_an_entry() {
    let text = r#"
        [[control-rules]]
        [control-rules.match]
        parent = { role = "a" }
        not.next = { name.prefix = "{" }
        any-of = [{ role = "a" }, { attributes.tag = { missing = true } }]
        role = "b"
        [control-rules.action]
        set.name = { from = "value" }
    "#;
    assert_eq!(
        braces_in_matches(text),
        ["any-of.attributes.tag", "not.next", "parent"].map(|path| format!("control-rules.{path}"))
    );
}

/// How many rules a module has.
fn rules_in(module: &Module) -> usize {
    let kinds = [
        module.window_rules.len(),
        module.event_rules.len(),
        module.control_rules.len(),
    ];
    kinds.into_iter().sum()
}

/// Loads a module, without what comes later if that is all it is refused
/// for.
fn loaded(place: &str, text: &str) -> Module {
    let refusals = match load(text, Origin::BuiltIn, &all()) {
        Ok(module) => {
            assert_eq!(braces_in_matches(text), [""; 0], "{place}");
            return module;
        }
        Err(refusals) => refusals,
    };
    for refusal in &refusals {
        let is_later = refusal
            .reason
            .ends_with("is not supported by this version of Verbatim yet");
        assert!(is_later, "{place}: {refusal}");
    }
    assert_eq!(braces_in_matches(text), [""; 0], "{place}");
    let mut table: Table = text.parse().unwrap();
    table.remove("typing-echo");
    let text = inline(&without_messages(Value::Table(table)));
    load(&text, Origin::BuiltIn, &all()).unwrap_or_else(|refusals| panic!("{place}: {refusals:#?}"))
}

/// The modules of a collection, each as its author would write it: a
/// collection holds several files, each below a `[[file]]`.
fn modules(collection: &str) -> Vec<String> {
    let mut modules = vec![String::new()];
    for line in collection.lines() {
        if line == "[[file]]" {
            modules.push(String::new());
        }
        let module = modules.last_mut().unwrap();
        // An empty line keeps a refusal's line that of the module.
        let line = match line.strip_prefix("[[file.") {
            _ if line == "[[file]]" => String::new(),
            Some(rest) => format!("[[{rest}"),
            None => match line.strip_prefix("[file.") {
                Some(rest) => format!("[{rest}"),
                None => line.to_owned(),
            },
        };
        module.push_str(&line);
        module.push('\n');
    }
    // What stands before the first is comments alone.
    assert_eq!(modules.remove(0).parse::<Table>().unwrap(), Table::new());
    modules
}

/// Every module of NVDA's corrections with where it is written, and how many
/// rules are written in them.
pub fn ported() -> (Vec<(String, Module)>, usize) {
    let mut found = Vec::new();
    let mut rules = 0;
    for path in files(&repository().join("docs/porting/rules"), ".rules.toml") {
        let collection = fs::read_to_string(&path).unwrap();
        for (number, text) in (1..).zip(modules(&collection)) {
            let place = format!("{}, file {number}", path.display());
            let written = text.lines().filter(|line| line.starts_with("[[")).count();
            let module = loaded(&place, &text);
            assert_eq!(module.warnings, [], "{place}");
            assert_eq!(rules_in(&module), written, "{place}");
            rules += written;
            found.push((place, module));
        }
    }
    (found, rules)
}

#[test]
fn every_rule_for_nvdas_corrections_loads() {
    let (_, rules) = ported();
    // As the folder's readme counts them, so that a folder read wrongly
    // does not pass. The count falls as rules move into built-in modules.
    assert_eq!(rules, 274);
}

/// The modules that ship are written as the rest are. That each loads in the
/// Verbatim it ships with is tested by Core's own loader
/// (`verbatim_core_shell_logic::modules`).
#[test]
fn every_built_in_module_loads() {
    for path in files(&repository().join("extensions/builtin"), "module.toml") {
        let text = fs::read_to_string(&path).unwrap();
        let place = path.display().to_string();
        assert_eq!(loaded(&place, &text).warnings, [], "{place}");
    }
}

/// The TOML blocks of a page that hold rules, each with whether the text
/// between its heading and the block says that it is for `any` application.
fn examples(page: &str) -> Vec<(usize, String, bool)> {
    let mut found = Vec::new();
    let mut section = String::new();
    let mut lines = (1..).zip(page.lines());
    while let Some((number, line)) = lines.next() {
        if line.trim() == "```toml" {
            let mut block = Vec::new();
            loop {
                let next = lines.next();
                let (_, line) =
                    next.unwrap_or_else(|| panic!("the block at line {number} never ends"));
                if line.trim() == "```" {
                    break;
                }
                block.push(line);
            }
            // By any heading of rules, so that a stale form is seen and refused.
            let is_of_rules = |line: &&str| line.trim().starts_with('[') && line.contains("rules");
            if block.iter().any(is_of_rules) {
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
    pages.extend(files(&repository().join("docs/porting"), ".md"));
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
            assert!(rules_in(&module) > 0, "{place}");
        }
    }
    assert!(count >= 16, "{count} examples");
}
