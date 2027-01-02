//! The rules on a line of Rust.

use std::ops::RangeInclusive;

use super::prose::{Reads, catch_all_error_arm, prose_hits};
use super::{Corpus, DEFAULTS, Pattern};
use crate::{docs, waits};

/// A poisoned lock taken as it is, the usual answer to a panic elsewhere.
const POISONED: &str = "PoisonError::into_inner)";

/// What a line of Rust is, for [`rust_line`].
#[derive(Clone, Copy)]
pub(super) struct LineFacts {
    /// It is test code.
    pub(super) in_test: bool,
    /// Its comment is prose, outside a fenced code block of the comments.
    pub(super) prose: bool,
    /// It goes on with a `cfg_attr(` that an earlier line began.
    pub(super) in_cfg_attr: bool,
}

/// The types that later phases add cases to: properties, kinds of events, interfaces,
/// behaviours, what rules do and a batch's steps.
const GROWING: [&str; 23] = [
    "Backend",
    "Backends",
    "DesktopEvent",
    "DesktopKind",
    "Event",
    "EventKind",
    "EventWord",
    "FactOf",
    "FocusKind",
    "FollowedEvent",
    "FollowedKind",
    "Is",
    "MsaaKind",
    "NodeApi",
    "NodeRef",
    "OnEvent",
    "OpKind",
    "PropertyId",
    "ReaderNodeRef",
    "TextOp",
    "UiaKind",
    "WinEvent",
    "WindowFact",
];

/// Where the bracket closes that was opened just before `code`, which has no strings or
/// comments: its place, or the end of `code` where it does not close there.
fn closing(code: &str) -> usize {
    let mut open = 1_usize;
    code.find(|character| {
        match character {
            '(' => open += 1,
            ')' => open -= 1,
            _ => {}
        }
        open == 0
    })
    .unwrap_or(code.len())
}

/// What the brackets opened by one call or attribute hold.
struct Bracketed {
    /// The lines from its name to its closing bracket, by index.
    lines: RangeInclusive<usize>,
    /// What is between the brackets, without strings and comments.
    inside: String,
}

/// What each `opening` of Rust `text`, a name with its opening bracket, holds, over
/// as many lines as rustfmt split it into.
fn bracketed(text: &str, opening: &str) -> Vec<Bracketed> {
    let code: Vec<String> = text
        .lines()
        .map(|raw| {
            // A bracket or a quotation mark as a character opens and closes nothing.
            let raw = ["'('", "')'", "'\"'"]
                .iter()
                .fold(raw.to_owned(), |raw, character| {
                    raw.replace(character, "' '")
                });
            waits::strip_strings(&waits::strip_comments(&raw))
        })
        .collect();
    let code = code.join("\n");
    let mut found = Vec::new();
    let mut line = 0;
    let mut rest = &code[..];
    while let Some((before, after)) = rest.split_once(opening) {
        let (inside, left) = after.split_at(closing(after));
        let first = line + before.matches('\n').count();
        line = first + inside.matches('\n').count();
        found.push(Bracketed {
            lines: first..=line,
            inside: inside.to_owned(),
        });
        rest = left;
    }
    found
}

/// Each `matches!` of Rust `text` over a type of [`GROWING`]: its lines, by index, and
/// what the prompt on it says.
pub(super) fn silent_new_cases(text: &str) -> Vec<(RangeInclusive<usize>, String)> {
    let growing = |inside: &str| {
        let mut named = inside.split("::").filter_map(|before| {
            before
                .rsplit(|character: char| !(character.is_alphanumeric() || character == '_'))
                .next()
        });
        named.find_map(|name| GROWING.into_iter().find(|each| *each == name))
    };
    bracketed(text, "matches!(")
        .into_iter()
        .filter_map(|tested| {
            let growing = growing(&tested.inside)?;
            let detail = format!("`matches!` over `{growing}`: answer whether a case added later may be answered no with nothing logged; if not, write a full `match`");
            Some((tested.lines, detail))
        })
        .collect()
}

/// The first call of `code` that may give a default for a missing value.
fn default_call(code: &str) -> Option<&'static str> {
    DEFAULTS.iter().copied().find(|call| {
        code.split(call).skip(1).any(|argument| {
            !argument
                .split_inclusive(')')
                .next()
                .is_some_and(|argument| argument.ends_with(POISONED))
        })
    })
}

/// The trait of a hand-written `unsafe impl` of `Send` or `Sync` in `code`.
fn unsafe_send_sync(code: &str) -> Option<&'static str> {
    let (_, rest) = code.split_once("unsafe impl")?;
    let (header, _) = rest.split_once(" for ")?;
    let name = header
        .trim()
        .rsplit(|character: char| !(character.is_alphanumeric() || character == '_'))
        .next()?;
    ["Send", "Sync"].into_iter().find(|marker| *marker == name)
}

/// Whether `code` marks a test ignored, always or by a `cfg_attr`, its own or the
/// one that it is `in_cfg_attr` of.
fn ignores_a_test(code: &str, in_cfg_attr: bool) -> bool {
    let attributes = if in_cfg_attr {
        Some(code)
    } else {
        code.split_once("cfg_attr(").map(|(_, rest)| rest)
    };
    let ignores = |attribute: &str| {
        let rest = attribute.trim().strip_prefix("ignore");
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '=', ')']))
    };
    code.contains("#[ignore")
        || attributes.is_some_and(|attributes| attributes.split(',').any(ignores))
}

/// For each line of Rust `text`, whether it goes on with a `cfg_attr(` that an earlier
/// line began, as rustfmt splits a long one.
pub(super) fn in_cfg_attr(text: &str) -> Vec<bool> {
    let mut goes_on = vec![false; text.lines().count()];
    for attribute in bracketed(text, "cfg_attr(") {
        for index in attribute.lines.skip(1) {
            goes_on[index] = true;
        }
    }
    goes_on
}

/// For each line of Rust `text`, whether its comment is prose: it has a
/// comment, and the comment is not in, or a fence of, a fenced code block,
/// read as [`docs::without_fences`] reads Markdown.
pub(super) fn comment_prose(text: &str) -> Vec<bool> {
    let comments: Vec<&str> = text
        .lines()
        .map(|raw| {
            let code = waits::strip_comments(raw);
            raw[code.len()..].trim_start_matches(['/', '!'])
        })
        .collect();
    let unfenced = docs::without_fences(&comments.join("\n"));
    let unfenced: Vec<&str> = unfenced.lines().collect();
    comments
        .iter()
        .enumerate()
        .map(|(index, comment)| {
            !comment.trim().is_empty() && unfenced.get(index).is_some_and(|line| line == comment)
        })
        .collect()
}

/// The hits of one line of Rust, as `facts` describe it.
pub(super) fn rust_line(raw: &str, facts: LineFacts, corpus: &Corpus) -> Vec<(Pattern, String)> {
    let in_test = facts.in_test;
    let mut hits = Vec::new();
    let code = waits::strip_comments(raw);
    let comment = raw[code.len()..].trim_start_matches(['/', '!']);
    let bare = waits::strip_strings(&code);
    if let Some(arm) = catch_all_error_arm(&bare) {
        hits.push((Pattern::CatchAllErrorArm, arm));
    }
    if !in_test && let Some(call) = default_call(&bare) {
        hits.push((
            Pattern::Default,
            format!(
                "`{}`: answer whether the value can be missing from another process, the system, a file or the user",
                call.trim_matches(['.', '('])
            ),
        ));
    }
    if let Some(marker) = unsafe_send_sync(&bare) {
        hits.push((
            Pattern::UnsafeSendSync,
            format!("`unsafe impl {marker}`: answer why no owned type that is already {marker} can carry the value"),
        ));
    }
    if ignores_a_test(&bare, facts.in_cfg_attr) {
        hits.push((
            Pattern::IgnoredTest,
            "`#[ignore]`: answer what runs this test, since no check does or says so".to_owned(),
        ));
    }
    if facts.prose && code.len() < raw.len() {
        let reads = Reads {
            paths: true,
            symbols: true,
        };
        hits.extend(prose_hits(comment, reads, corpus));
    }
    hits
}

/// The hit of one line of a `snapshot.txt`: a `say` or `cut` line whose
/// speech no capture holds.
pub(super) fn snapshot_line(line: &str, corpus: &Corpus) -> Vec<(Pattern, String)> {
    line.strip_prefix("say ")
        .or_else(|| line.strip_prefix("cut "))
        .filter(|said| !corpus.captures.contains(*said))
        .map(|said| (Pattern::UncapturedSpeech, format!("{said:?}")))
        .into_iter()
        .collect()
}
