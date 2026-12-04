//! A snapshot written from what Verbatim said, and what its author and its
//! reviewer read of it (`docs/design/rewrite/scenarios.md`, "How the runner
//! finds scenarios").

use std::fmt::Write as _;

use crate::live::Span;
use crate::speech::{Both, Expected, Line, Units};

/// The snapshot of `said`, each step with the parity entry it cited in
/// `old`.
#[must_use]
pub fn accept(said: Units<Expected>, old: &Units<Expected>) -> Units<Expected> {
    said.into_iter()
        .map(|(headings, said)| {
            let cited =
                old.iter()
                    .find(|(old, _)| *old == headings)
                    .and_then(|(_, old)| match old {
                        Expected::Nvda { differs, .. } => differs.clone(),
                        Expected::Verbatim(_) => None,
                    });
            let expected = match said {
                Expected::Nvda { speech, .. } => Expected::Nvda {
                    speech,
                    differs: cited,
                },
                alone @ Expected::Verbatim(_) => alone,
            };
            (headings, expected)
        })
        .collect()
}

/// Each step's difference from NVDA, with the entry it cites, and each of
/// its live run's spans, with the utterances it leaves unread.
#[must_use]
pub fn review(snapshot: &Units<Expected>, nvda: &Units<Both>, spans: &Units<Vec<Span>>) -> String {
    let mut out = String::new();
    for (headings, expected) in snapshot {
        let mut unit = String::new();
        let said = nvda.iter().find(|unit| unit.0 == *headings);
        if let (Expected::Nvda { speech, differs }, Some((_, nvda))) = (expected, said)
            && speech != nvda
        {
            let cited = differs.as_deref().unwrap_or("no parity entry");
            let _ = writeln!(unit, "differs from NVDA, citing {cited}");
            for world in 0..2 {
                if speech.0[world] != nvda.0[world] {
                    lines(
                        &format!("NVDA, run {}", world + 1),
                        &nvda.0[world],
                        &mut unit,
                    );
                    let label = format!("Verbatim, world {}", world + 1);
                    lines(&label, &speech.0[world], &mut unit);
                }
            }
        }
        for span in spans
            .iter()
            .filter(|unit| unit.0 == *headings)
            .flat_map(|unit| &unit.1)
        {
            for expected in expected.worlds() {
                if let Some((first, last)) = span.within(expected) {
                    let label = format!("unread in a live run, by {}", span.allowed_by);
                    lines(&label, &expected[first..=last], &mut unit);
                }
            }
        }
        if !unit.is_empty() {
            let _ = writeln!(out, "{}\n{unit}", headings.join("\n"));
        }
    }
    out
}

fn lines(label: &str, lines: &[Line], out: &mut String) {
    let _ = writeln!(out, "{label}:");
    if lines.is_empty() {
        out.push_str("  nothing\n");
    }
    for line in lines {
        let _ = writeln!(out, "  {line}");
    }
}

#[cfg(test)]
mod tests {
    use crate::live;
    use crate::speech::{parse_nvda, parse_snapshot, write_snapshot};

    use super::*;

    #[test]
    fn a_new_snapshot_keeps_each_unchanged_steps_citation() {
        let old = parse_snapshot(
            "step 1: press a\ndiffers x.md#a\nsay b\nstep 2: press b\ndiffers x.md#b\nsay b",
        )
        .expect("parses");
        let said =
            parse_snapshot("step 1: press a\nsay c\nstep 2: press c\nsay d").expect("parses");
        let new = write_snapshot("x", &accept(said, &old));
        assert!(
            new.ends_with("step 1: press a\ndiffers x.md#a\nsay c\n\nstep 2: press c\nsay d\n")
        );
    }

    #[test]
    fn the_review_shows_each_difference_and_each_span() {
        let snapshot = parse_snapshot("step 1: press a\nsay a\nstep 2: press b\nsay b\nsay c")
            .expect("parses");
        let nvda = parse_nvda(
            "step 1: press a\nrun 1\nsay a\nrun 2\nnothing\nstep 2: press b\nsay b\nsay c",
        )
        .expect("parses");
        let spans = live::parse("step 2: press b\nany b c\nallowed-by t.md#x").expect("parses");
        assert_eq!(
            review(&snapshot, &nvda, &spans),
            "step 1: press a
differs from NVDA, citing no parity entry
NVDA, run 2:
  nothing
Verbatim, world 2:
  say a

step 2: press b
unread in a live run, by t.md#x:
  say b
  say c
unread in a live run, by t.md#x:
  say b
  say c

"
        );
    }
}
