//! The format's cases: files that load, and broken ones, each with one
//! mistake, the check it fails and the key that is refused.

pub use verbatim_extension_rules::Check;

pub mod action;
pub mod file;
pub mod matching;
pub mod moment;
pub mod rule;
pub mod valid;

/// What it shows, the check, the key it must name, and the file.
pub type Broken = (&'static str, Check, &'static str, String);

pub const NOTEPAD: &str = "applications = [\"notepad\"]\n";
pub const ANY: &str = "applications = \"any\"\n";

/// A file with one rule. `action` is one word in quotes, or the lines of
/// its table.
pub fn file(head: &str, backend: &str, matched: &str, action: &str) -> String {
    let backend = match backend {
        "" => String::new(),
        name => format!("backend = \"{name}\""),
    };
    let rule = format!("{head}\n[[rules]]\nid = \"a\"\n{backend}\n");
    if action.starts_with('"') {
        format!("{rule}action = {action}\n[rules.match]\n{matched}\n")
    } else {
        format!("{rule}[rules.match]\n{matched}\n[rules.action]\n{action}\n")
    }
}

/// A rule for Notepad in both backends.
pub fn rule(matched: &str, action: &str) -> String {
    file(NOTEPAD, "", matched, action)
}

/// A rule for Notepad in UI Automation.
pub fn uia(matched: &str, action: &str) -> String {
    file(NOTEPAD, "uia", matched, action)
}

/// A rule for Notepad in MSAA.
pub fn msaa(matched: &str, action: &str) -> String {
    file(NOTEPAD, "msaa", matched, action)
}

/// Every broken file.
pub fn broken() -> Vec<Broken> {
    let mut all = file::cases();
    all.extend(rule::cases());
    all.extend(matching::cases());
    all.extend(moment::cases());
    all.extend(action::cases());
    all
}
