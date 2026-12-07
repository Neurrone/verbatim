//! A snapshot written from what Verbatim said, and what its author and its
//! reviewer read of it (`docs/design/rewrite/scenarios.md`, "How the runner
//! finds scenarios").

use std::fmt::Write as _;

use crate::speech::{Both, Expected, Steps, listed};

/// The snapshot of `said`, each step with the parity entry it cited in
/// `old`.
#[must_use]
pub fn accept(said: Steps<Expected>, old: &Steps<Expected>) -> Steps<Expected> {
    said.into_iter()
        .map(|(heading, mut expected)| {
            let cited = old.iter().find(|(old, _)| *old == heading);
            expected.differs = cited.and_then(|(_, old)| old.differs.clone());
            (heading, expected)
        })
        .collect()
}

/// Each step's difference from NVDA, with the entry it cites.
#[must_use]
pub fn review(snapshot: &Steps<Expected>, nvda: &Steps<Both>) -> String {
    let mut out = String::new();
    for (heading, Expected { speech, differs }) in snapshot {
        let Some((_, nvda)) = nvda.iter().find(|step| step.0 == *heading) else {
            continue;
        };
        if speech == nvda {
            continue;
        }
        let cited = differs.as_deref().unwrap_or("no parity entry");
        let _ = writeln!(out, "{heading}\ndiffers from NVDA, citing {cited}");
        for (n, (nvda, verbatim)) in (1..).zip(nvda.0.iter().zip(&speech.0)) {
            if nvda != verbatim {
                let _ = write!(out, "NVDA, run {n}:\n{}", listed(nvda));
                let _ = write!(out, "Verbatim, world {n}:\n{}", listed(verbatim));
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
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
        assert_eq!(
            new,
            "# Verbatim's expected speech for x.\n\n\
             step 1: press a\ndiffers x.md#a\nsay c\n\nstep 2: press c\nsay d\n"
        );
    }

    #[test]
    fn the_review_shows_each_difference() {
        let snapshot =
            parse_snapshot("step 1: press a\nsay a\nstep 2: press b\nsay b").expect("parses");
        let nvda =
            parse_nvda("step 1: press a\nrun 1\nsay a\nrun 2\nnothing\nstep 2: press b\nsay b")
                .expect("parses");
        assert_eq!(
            review(&snapshot, &nvda),
            "step 1: press a
differs from NVDA, citing no parity entry
NVDA, run 2:
  nothing
Verbatim, world 2:
  say a

"
        );
    }
}
