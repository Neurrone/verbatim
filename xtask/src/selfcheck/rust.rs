//! The rules on a line of Rust.

use super::prose::{
    Reads, catch_all_error_arm, doomed_cited, doomed_detail, prose_hits, string_fragments,
};
use super::{Corpus, DEFAULTS, Pattern};
use crate::{docs, waits};

/// A poisoned lock taken as it is, the usual answer to a panic elsewhere.
const POISONED: &str = "PoisonError::into_inner)";

/// What a line of Rust is, for [`rust_line`].
#[derive(Clone, Copy)]
pub(super) struct LineFacts {
    /// It is test code.
    pub(super) in_test: bool,
    /// It is part of an end-to-end scenario's `speech().expect(` call.
    pub(super) speech_call: bool,
    /// Its comment is prose, outside a fenced code block of the comments.
    pub(super) prose: bool,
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
    if !in_test && let Some(call) = default_call(&bare) {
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
    if let Some(marker) = unsafe_send_sync(&bare) {
        hits.push((
            Pattern::UnsafeSendSync,
            format!("`unsafe impl {marker}`: answer why no owned type that is already {marker} can carry the value"),
        ));
    }
    if facts.speech_call {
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
