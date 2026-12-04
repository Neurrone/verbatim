//! What a live run may say against its snapshot: exactly its lines, but for
//! the spans `live.txt` leaves to Verbatim's own timing
//! (`docs/design/rewrite/scenarios.md`, "The speech files").

use crate::speech::{self, Line, Units};
use crate::text;

/// Utterances a live run says without their being read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// Whether each of them is cut off.
    pub cut: bool,
    /// The first utterance.
    pub first: String,
    /// The last.
    pub last: String,
    /// The testing standard's entry that allows it, a path from the
    /// repository's root with its anchor.
    pub allowed_by: String,
}

/// The spans of `live.txt`, by unit.
///
/// # Errors
///
/// Returns an error naming the step whose lines are not spans.
pub fn parse(text: &str) -> Result<Units<Vec<Span>>, String> {
    speech::parse_units(text, |lines| {
        lines
            .chunks(2)
            .map(|pair| match pair {
                [span, allowed] => parse_span(span, allowed),
                _ => Err(format!("{:?} has no allowed-by", pair[0])),
            })
            .collect()
    })
}

fn parse_span(span: &str, allowed: &str) -> Result<Span, String> {
    let words = text::words(span)?;
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let (cut, first, last) = match words[..] {
        ["any", "cut", first, last] => (true, first, last),
        ["any", first, last] => (false, first, last),
        _ => {
            return Err(format!(
                "{span:?} is not any, or any cut, with its first and last utterance"
            ));
        }
    };
    Ok(Span {
        cut,
        first: text::read(first)?,
        last: text::read(last)?,
        allowed_by: allowed
            .strip_prefix("allowed-by ")
            .ok_or_else(|| format!("{span:?} has no allowed-by"))?
            .to_owned(),
    })
}

impl Span {
    /// Where it stands in `expected`: its first and its last line.
    #[must_use]
    pub fn within(&self, expected: &[Line]) -> Option<(usize, usize)> {
        let first = expected.iter().position(|line| says(line, &self.first))?;
        let last = expected.iter().rposition(|line| says(line, &self.last))?;
        (first < last).then_some((first, last))
    }
}

fn said(line: &Line) -> Option<&str> {
    match line {
        Line::Say(said) | Line::Cut(said) => Some(said),
        Line::Sound(_) | Line::Tone { .. } => None,
    }
}

fn says(line: &Line, text: &str) -> bool {
    said(line) == Some(text)
}

/// How a unit's speech so far stands against what is expected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judged {
    /// All of it was said.
    Whole,
    /// It is the start of it.
    More,
    /// It is something else.
    Differs,
}

/// Judges `heard` against `expected` outside `spans`; `ended` once every
/// utterance has ended, when how each ended counts too.
#[must_use]
pub fn judge(expected: &[Line], spans: &[Span], heard: &[Line], ended: bool) -> Judged {
    let same = |want: &Line, got: &Line| {
        want == got || (!ended && said(want).is_some() && said(want) == said(got))
    };
    let mut heard = heard.iter();
    let mut at = 0;
    while at < expected.len() {
        let span = spans.iter().find_map(|span| {
            let (first, last) = span.within(expected)?;
            (first == at).then_some((span, last))
        });
        let Some(got) = heard.next() else {
            return Judged::More;
        };
        if !same(&expected[at], got) {
            return Judged::Differs;
        }
        if let Some((span, last)) = span {
            loop {
                let Some(got) = heard.next() else {
                    return Judged::More;
                };
                if ended && span.cut && !matches!(got, Line::Cut(_)) {
                    return Judged::Differs;
                }
                if says(got, &span.last) {
                    break;
                }
            }
            at = last;
        }
        at += 1;
    }
    if heard.next().is_some() {
        Judged::Differs
    } else {
        Judged::Whole
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(said: &str) -> Line {
        Line::Say(said.to_owned())
    }

    fn cut(said: &str) -> Line {
        Line::Cut(said.to_owned())
    }

    #[test]
    fn speech_is_whole_only_when_every_line_matches() {
        let expected = [say("a"), cut("b")];
        let judge = |heard: &[Line], ended| judge(&expected, &[], heard, ended);
        assert_eq!(judge(&[], false), Judged::More);
        assert_eq!(judge(&[say("a")], false), Judged::More);
        assert_eq!(judge(&[say("b")], false), Judged::Differs);
        // An utterance still playing has no ending to judge.
        assert_eq!(judge(&[say("a"), say("b")], false), Judged::Whole);
        assert_eq!(judge(&[say("a"), say("b")], true), Judged::Differs);
        assert_eq!(judge(&[say("a"), cut("b")], true), Judged::Whole);
        assert_eq!(
            judge(&[say("a"), cut("b"), say("c")], true),
            Judged::Differs
        );
        assert_eq!(
            judge(&[Line::Sound("a".to_owned())], false),
            Judged::Differs
        );
    }

    #[test]
    fn a_span_is_taken_unread_and_the_rest_exactly() {
        let text = "step 1: press a\nany cut \"line 1\" \"line 9\"\nallowed-by x.md#y\n";
        let units = parse(text).expect("parses");
        let spans = &units[0].1;
        assert_eq!(spans[0].allowed_by, "x.md#y");
        let expected = [cut("line 1"), cut("line 5"), cut("line 9"), say("end")];
        let judge = |heard: &[Line], ended| judge(&expected, spans, heard, ended);
        let start = [cut("line 1"), cut("line 2")];
        assert_eq!(judge(&start, true), Judged::More);
        let whole = [cut("line 1"), cut("line 2"), cut("line 9"), say("end")];
        assert_eq!(judge(&whole, true), Judged::Whole);
        let heard = [cut("line 1"), say("line 2"), cut("line 9"), say("end")];
        assert_eq!(judge(&heard, true), Judged::Differs);
        assert_eq!(judge(&whole[1..], true), Judged::Differs);
    }

    #[test]
    fn a_span_without_its_entry_is_refused() {
        assert_eq!(
            parse("step 1: press a\nany a b"),
            Err("step 1: press a: \"any a b\" has no allowed-by".to_owned())
        );
        assert!(parse("step 1: press a\nany a\nallowed-by x").is_err());
    }
}
