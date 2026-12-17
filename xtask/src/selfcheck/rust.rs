//! The rules on a line of Rust.

use super::prose::{
    Reads, catch_all_error_arm, doomed_cited, doomed_detail, prose_hits, string_fragments,
};
use super::{Corpus, DEFAULTS, DEFECT_DECISION, DEFECT_HELPER, MANIFEST, Pattern};
use crate::{docs, waits};

/// What a line of Rust is, for [`rust_line`].
#[derive(Clone, Copy)]
pub(super) struct LineFacts {
    /// It is test code.
    pub(super) in_test: bool,
    /// What it is part of.
    pub(super) within: Within,
    /// Its comment is prose, outside a fenced code block of the comments.
    pub(super) prose: bool,
}

/// What a line of Rust is part of, for [`rust_line`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Within {
    /// Code of no construct the patterns read apart.
    Code,
    /// An end-to-end scenario's `speech().expect(` call.
    SpeechCall,
    /// An attribute that allows or expects lints.
    LintAttribute,
}

/// For each line of Rust `text`, whether it is part of an attribute that
/// allows or expects lints: an attribute, from the line whose code starts
/// with `#[` or `#![` to the bracket that closes it, that holds `allow(` or
/// `expect(` on any of its lines. An attribute whose predicate is exactly
/// `test`, `cfg_attr(test, ..)`, is not one: it applies only to the test
/// build, and the build without tests still denies the lint for every line
/// of code outside the tests.
pub(super) fn lint_attributes(text: &str) -> Vec<bool> {
    let mut marks = Vec::new();
    let mut open: Option<(usize, String)> = None;
    let mut depth = 0_i64;
    for raw in text.lines() {
        let bare = waits::strip_strings(&waits::strip_comments(raw));
        let trimmed = bare.trim_start();
        marks.push(false);
        if open.is_none() && (trimmed.starts_with("#[") || trimmed.starts_with("#![")) {
            open = Some((marks.len() - 1, String::new()));
            depth = 0;
        }
        let Some((first, attribute)) = open.as_mut() else {
            continue;
        };
        attribute.push_str(&bare);
        for character in bare.chars() {
            match character {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                _ => {}
            }
        }
        if depth > 0 {
            continue;
        }
        let compact: String = attribute
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();
        let allows = compact.contains("allow(") || compact.contains("expect(");
        let test_only =
            compact.starts_with("#![cfg_attr(test,") || compact.starts_with("#[cfg_attr(test,");
        if allows && !test_only {
            for mark in &mut marks[*first..] {
                *mark = true;
            }
        }
        open = None;
    }
    marks
}

/// The lints the root manifest's `[workspace.lints.<tool>]` tables set to
/// `deny` or `forbid`, a Clippy lint as `clippy::name` and a compiler lint
/// by its name.
pub(super) fn denied_lints(manifest: &str) -> Result<Vec<String>, String> {
    let mut denied = Vec::new();
    let mut tool: Option<&str> = None;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            tool = line
                .strip_prefix("[workspace.lints.")
                .and_then(|rest| rest.strip_suffix(']'));
            continue;
        }
        let Some(tool) = tool else { continue };
        let Some((name, level)) = line.split_once('=') else {
            continue;
        };
        if line.starts_with('#') {
            continue;
        }
        let level = level.trim();
        if ["\"deny\"", "\"forbid\""]
            .iter()
            .any(|word| level == *word || level.contains(&format!("level = {word}")))
        {
            let name = name.trim();
            denied.push(if tool == "rust" {
                name.to_owned()
            } else {
                format!("{tool}::{name}")
            });
        }
    }
    if denied.is_empty() {
        return Err(format!(
            "{MANIFEST} denies no lint in a `[workspace.lints.<tool>]` table, so its form has changed"
        ));
    }
    Ok(denied)
}

/// The denied lints of `denied` that `code` names as a whole name.
fn names_lints<'a>(code: &str, denied: &'a [String]) -> Vec<&'a str> {
    let is_name =
        |character: char| character.is_alphanumeric() || character == '_' || character == ':';
    denied
        .iter()
        .filter(|lint| {
            code.match_indices(lint.as_str()).any(|(at, _)| {
                !code[..at].chars().next_back().is_some_and(is_name)
                    && !code[at + lint.len()..].chars().next().is_some_and(is_name)
            })
        })
        .map(String::as_str)
        .collect()
}

/// Whether `code`, stripped of comments and strings, calls `defect!`, or
/// calls or defines a function whose name starts with `defect`, such as
/// `defect(` or `defect_holding(`: the name is not the end of a longer one,
/// and an opening bracket follows it.
fn calls_defect(code: &str) -> bool {
    let in_name = |character: char| character.is_alphanumeric() || character == '_';
    code.match_indices(DEFECT_HELPER).any(|(at, _)| {
        let rest = &code[at..];
        !code[..at].chars().next_back().is_some_and(in_name) && {
            let after = rest.trim_start_matches(in_name);
            after.starts_with('(') || after.starts_with("!(")
        }
    })
}

/// Whether `code`, stripped of comments, holds a bare `return`: the word
/// followed by `;` or `}`.
fn bare_return(code: &str) -> bool {
    code.match_indices("return").any(|(at, word)| {
        let before = code[..at].chars().next_back();
        let after = code[at + word.len()..].trim_start().chars().next();
        !before.is_some_and(|character| character.is_alphanumeric() || character == '_')
            && matches!(after, Some(';' | '}'))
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

/// For each line of Rust `text`, whether it is part of a
/// `speech().expect(` call, from that text to the bracket that closes it.
pub(super) fn speech_calls(text: &str) -> Vec<bool> {
    const CALL: &str = "speech().expect(";
    let mut marks = Vec::new();
    let mut depth = 0_i64;
    for raw in text.lines() {
        let bare = waits::strip_strings(&waits::strip_comments(raw));
        let mut rest = bare.as_str();
        let mut marked = depth > 0;
        if depth == 0
            && let Some(at) = bare.find(CALL)
        {
            rest = &bare[at + CALL.len() - 1..];
            marked = true;
        }
        if marked {
            for character in rest.chars() {
                match character {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    _ => {}
                }
                if depth <= 0 {
                    depth = 0;
                    break;
                }
            }
        }
        marks.push(marked);
    }
    marks
}

/// The hits of one line of Rust, as `facts` describe it, read for
/// citations of the crates to be deleted when `cites_doomed`.
pub(super) fn rust_line(
    raw: &str,
    facts: LineFacts,
    cites_doomed: bool,
    corpus: &Corpus,
) -> Vec<(Pattern, String)> {
    let in_test = facts.in_test;
    let mut hits = Vec::new();
    let code = waits::strip_comments(raw);
    let comment = raw[code.len()..].trim_start_matches(['/', '!']);
    let bare = waits::strip_strings(&code);
    if let Some(arm) = catch_all_error_arm(&bare) {
        hits.push((Pattern::CatchAllErrorArm, arm));
    }
    if !in_test && let Some(call) = DEFAULTS.iter().find(|call| bare.contains(**call)) {
        hits.push((
            Pattern::Default,
            format!(
                "`{}`: answer whether the value can be missing from another process, the system, a file or the user",
                call.trim_matches(['.', '('])
            ),
        ));
    }
    if cites_doomed {
        for name in doomed_cited(&format!("{bare} {comment}"), &corpus.doomed) {
            hits.push((Pattern::DoomedCrate, doomed_detail(name)));
        }
    }
    let import = bare.trim_start().starts_with("use ") || bare.trim_start().starts_with("pub use ");
    if !in_test && !import && (bare.contains(DEFECT_DECISION) || calls_defect(&bare)) {
        hits.push((
            Pattern::DefectLog,
            "answer whether a plain type could make this path impossible, so that no log is needed"
                .to_owned(),
        ));
    }
    if !in_test && bare_return(&bare) {
        hits.push((
            Pattern::BareReturn,
            "answer whether it drops an input or a failure silently, rather than passing it up or turning it into an input".to_owned(),
        ));
    }
    if let Some(marker) = unsafe_send_sync(&bare) {
        hits.push((
            Pattern::UnsafeSendSync,
            format!("`unsafe impl {marker}`: answer why no owned type that is already {marker} can carry the value"),
        ));
    }
    if facts.within == Within::LintAttribute {
        for lint in names_lints(&bare, &corpus.denied) {
            hits.push((
                Pattern::AllowedDeniedLint,
                format!("`{lint}` is denied workspace-wide: answer why this code may break it, or fix the code"),
            ));
        }
    }
    if facts.within == Within::SpeechCall {
        for fragment in string_fragments(&code) {
            if !corpus.captures.contains(fragment) {
                hits.push((Pattern::UncapturedSpeech, format!("{fragment:?}")));
            }
        }
    }
    if facts.prose && code.len() < raw.len() {
        let reads = Reads {
            paths: true,
            symbols: true,
            figures: !in_test,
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
