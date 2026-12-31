//! The format's cases: files that load, and broken ones with one mistake
//! each. `valid.txt` and `broken.txt` hold them, a blank line between two:
//!
//! - what the case shows, after `# `;
//! - the file: the rule's `backend`, or `both` for none, its match, and its
//!   action if that is not `clear = "name"`, with ` | ` between them. The
//!   action's first word says the rule's kind. `any` before the backend is a
//!   file for every application. `file` stands before a whole file. ` ; `
//!   ends a line of any of them;
//! - for a broken file, its one refusal, without the rule's name. `<names>` in it
//!   stands for a list that the refusal takes from the declarations, so that a new
//!   name changes no case that is not about it. What is refused is not in a list of
//!   what there is, and is in a list of what is not read yet.
//!
//! `advice.txt` holds broken files with what they are told to write: a piece
//! of the refusal, the same file with that done, and in some a third with the
//! same meaning in other words.

/// One case.
pub struct Case {
    pub shows: &'static str,
    pub file: String,
    /// Empty for a file that loads.
    pub refusal: &'static str,
}

impl Case {
    /// Whether `found` is its one refusal.
    pub fn is_refused_by(&self, found: &[String]) -> bool {
        let [found] = found else { return false };
        match self.refusal.split_once("<names>") {
            Some((before, after)) => found
                .strip_prefix(before)
                .and_then(|rest| rest.strip_suffix(after))
                .is_some_and(|names| !names.is_empty() && lists_rightly(before, names)),
            None => found == self.refusal,
        }
    }
}

/// Whether `names`, which follow `before` in a refusal, lack what it refuses if they
/// are what there is instead, and have it if they are what is not read yet.
fn lists_rightly(before: &str, names: &str) -> bool {
    let (path, reason) = before.split_once(": ").unwrap();
    let refused = match reason.strip_prefix('"') {
        Some(value) => value.split('"').next().unwrap(),
        None => path.rsplit('.').next().unwrap(),
    };
    let mut names = names.split(", ").flat_map(|names| names.split(" and "));
    let is_offer = before.ends_with("there are ");
    names.any(|name| name == refused) != is_offer
}

const NOTEPAD: &str = "applications = [\"notepad\"]";

/// The heading of a rule with this action; a control rule's if its first word
/// is no action's.
fn heading(action: &str) -> &'static str {
    let first = action.split([' ', '.', '=']).next().unwrap_or_default();
    match first {
        "read-with" | "read-class-as" => "window-rules",
        "event" | "redirect-focus" => "event-rules",
        _ => "control-rules",
    }
}

/// A file with one rule, named `a`.
pub fn file(head: &str, backend: &str, matched: &str, action: &str) -> String {
    let backend = match backend {
        "both" => String::new(),
        name => format!("backend = \"{name}\""),
    };
    let heading = heading(action);
    format!(
        "{head}\n[[{heading}]]\nid = \"a\"\n{backend}\n[{heading}.match]\n{matched}\n\
         [{heading}.action]\n{action}\n"
    )
}

/// A rule for Notepad in both backends.
pub fn rule(matched: &str, action: &str) -> String {
    file(NOTEPAD, "both", matched, action)
}

fn written(line: &str) -> String {
    let parts: Vec<String> = line
        .split(" |")
        .map(|part| part.trim().replace(" ; ", "\n"))
        .collect();
    let (kind, matched, action) = match parts.as_slice() {
        [kind, matched] => (kind.as_str(), matched, "clear = \"name\""),
        [kind, matched, action] => (kind.as_str(), matched, action.as_str()),
        _ => panic!("{line}"),
    };
    match kind.strip_prefix("any ") {
        _ if kind == "file" => matched.clone(),
        Some(backend) => file("applications = \"any\"", backend, matched, action),
        None => file(NOTEPAD, kind, matched, action),
    }
}

fn cases(text: &'static str) -> Vec<Case> {
    text.split("\n\n")
        .map(|case| {
            let mut lines = case.lines();
            let shows = lines.next().and_then(|line| line.strip_prefix("# "));
            Case {
                shows: shows.unwrap_or_else(|| panic!("{case}")),
                file: written(lines.next().unwrap()),
                refusal: lines.next().unwrap_or_default(),
            }
        })
        .collect()
}

/// The files that load.
pub fn valid() -> Vec<Case> {
    cases(include_str!("valid.txt"))
}

/// The broken ones.
pub fn broken() -> Vec<Case> {
    cases(include_str!("broken.txt"))
}

/// A broken file and what it is told to write.
pub struct Advice {
    pub shows: &'static str,
    pub broken: String,
    /// A piece of its refusal.
    pub advice: &'static str,
    /// The file with that done, then any other that means the same.
    pub mended: Vec<String>,
}

pub fn advice() -> Vec<Advice> {
    let cases = include_str!("advice.txt").split("\n\n").map(str::lines);
    cases
        .map(|mut lines| Advice {
            shows: lines.next().unwrap(),
            broken: written(lines.next().unwrap()),
            advice: lines.next().unwrap(),
            mended: lines.map(written).collect(),
        })
        .collect()
}
