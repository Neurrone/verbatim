//! A snapshot written from what Verbatim said, and what its author and its
//! reviewer read of it.

use std::fmt::Write as _;

use crate::speech::{Both, Expected, Line, Steps, listed};

/// The snapshot of a run that `said` so, of the scenario whose steps are
/// `headings`: a step whose speech is that of `old` on a world that the
/// unchanged steps before it met too is the old one, with its parity entry; any
/// other holds what was said and cites none, since its entry was given for
/// other speech. The steps after the last one said, where the run stopped, are
/// the old ones.
///
/// # Errors
///
/// The run's steps are not the scenario's first.
pub fn accept(
    said: Steps<Expected>,
    old: &Steps<Expected>,
    headings: &[String],
) -> Result<Steps<Expected>, String> {
    let mut left = headings.iter();
    if let Some((heading, _)) = said.iter().find(|(said, _)| left.next() != Some(said)) {
        return Err(format!(
            "the run did {heading:?}, which the scenario does not have there now"
        ));
    }
    let after: Steps<Expected> = left
        .filter_map(|heading| Some((heading.clone(), step_of(old, heading)?.clone())))
        .collect();
    let mut worlds = vec![0, 1];
    let said = said.into_iter().map(|(heading, now)| {
        let Both([lines, _]) = &now.speech;
        let unchanged = step_of(old, &heading).filter(|old| {
            let same = |world: &usize| old.speech.0.get(*world) == Some(lines);
            let met: Vec<usize> = worlds.iter().copied().filter(same).collect();
            let unchanged = !met.is_empty();
            if unchanged {
                worlds = met;
            }
            unchanged
        });
        let step = unchanged.cloned().unwrap_or(Expected {
            differs: None,
            ..now
        });
        (heading, step)
    });
    Ok(said.chain(after).collect())
}

/// What `steps` holds at `heading`.
fn step_of<'a, T>(steps: &'a Steps<T>, heading: &str) -> Option<&'a T> {
    let step = steps.iter().find(|(of, _)| of == heading);
    step.map(|(_, step)| step)
}

/// Each step of `snapshot` whose speech is not that of `old`, the old beside
/// the new, and each that differs from NVDA, with the entry it cites; then each
/// step of `old` that is gone.
#[must_use]
pub fn review(snapshot: &Steps<Expected>, old: &Steps<Expected>, nvda: &Steps<Both>) -> String {
    let mut out = String::new();
    for (heading, now) in snapshot {
        let mut step = String::new();
        match step_of(old, heading) {
            None => {
                step.push_str("is new\n");
                write_worlds(&mut step, "now", &now.speech);
            }
            Some(old) if old.speech != now.speech => {
                step.push_str("has changed\n");
                if let Some(entry) = &old.differs {
                    let _ = writeln!(step, "no longer cites {entry}");
                }
                write_worlds(&mut step, "before", &old.speech);
                write_worlds(&mut step, "now", &now.speech);
            }
            Some(_) => {}
        }
        if let Some(nvda) = step_of(nvda, heading) {
            write_differences(&mut step, now, nvda);
        }
        if !step.is_empty() {
            let _ = writeln!(out, "{heading}\n{step}");
        }
    }
    for (heading, old) in old {
        if step_of(snapshot, heading).is_none() {
            let _ = writeln!(out, "{heading}\nis gone");
            write_worlds(&mut out, "before", &old.speech);
            out.push('\n');
        }
    }
    out
}

/// Adds to `out` a step's speech under `label`, once where the worlds agree.
fn write_worlds(out: &mut String, label: &str, Both([first, second]): &Both) {
    let mut write = |label: &str, lines: &[Line]| {
        let _ = write!(out, "{label}:\n{}", listed(lines));
    };
    if first == second {
        write(label, first);
        return;
    }
    for (n, lines) in [(1, first), (2, second)] {
        write(&format!("{label}, world {n}"), lines);
    }
}

/// Adds to `out` where a step's speech `now` differs from `nvda`, if it does.
fn write_differences(out: &mut String, now: &Expected, nvda: &Both) {
    let Expected { speech, differs } = now;
    if speech == nvda {
        return;
    }
    let cited = differs.as_deref().unwrap_or("no parity entry");
    let _ = writeln!(out, "differs from NVDA, citing {cited}");
    for (n, (nvda, verbatim)) in (1..).zip(nvda.0.iter().zip(&speech.0)) {
        if nvda != verbatim {
            let _ = write!(out, "NVDA, run {n}:\n{}", listed(nvda));
            let _ = write!(out, "Verbatim, world {n}:\n{}", listed(verbatim));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::speech::{parse_nvda, parse_snapshot, write_snapshot};

    use super::*;

    fn steps(text: &str) -> Steps<Expected> {
        parse_snapshot(text).expect("parses")
    }

    /// The new snapshot's steps, of a scenario whose steps are `headings`.
    fn accepted(said: &str, old: &str, headings: &[&str]) -> Result<String, String> {
        let headings: Vec<String> = headings.iter().map(|&heading| heading.to_owned()).collect();
        let new = accept(steps(said), &steps(old), &headings)?;
        let text = write_snapshot("x", &new);
        let steps = text.strip_prefix("# Verbatim's expected speech for x.\n\n");
        Ok(steps.expect("the title").to_owned())
    }

    const HEADINGS: [&str; 3] = ["step 1: press a", "step 2: press b", "step 3: press c"];

    /// An entry explains the speech it was given for, so a step that says
    /// something else loses it, one that says the same keeps it, and so does one
    /// that the run stopped before.
    #[test]
    fn only_a_step_that_says_the_same_keeps_its_citation() {
        let old = "step 1: press a\ndiffers x.md#a\nsay a\n\n\
                   step 2: press b\ndiffers x.md#b\nsay b\n\n\
                   step 3: press c\ndiffers x.md#c\nsay c\n";
        let said = "step 1: press a\nsay a\nstep 2: press b\ncut b";
        assert_eq!(
            accepted(said, old, &HEADINGS).as_deref(),
            Ok("step 1: press a\ndiffers x.md#a\nsay a\n\n\
                step 2: press b\ncut b\n\n\
                step 3: press c\ndiffers x.md#c\nsay c\n")
        );
        let other = accepted(said, old, &["step 1: press a", "step 2: press d"]);
        assert!(other.expect_err("other steps").contains("step 2: press b"));
    }

    /// A run that met one of two worlds leaves both in the snapshot, and one
    /// that met another world at each step has changed.
    #[test]
    fn a_step_said_on_one_world_keeps_both() {
        let world = |one, two| format!("world 1\nsay {one}\nworld 2\nsay {two}\n");
        let old = format!(
            "step 1: press a\n{}\nstep 2: press b\n{}",
            world("a", "b"),
            world("c", "d")
        );
        let said = |second| format!("step 1: press a\nsay b\nstep 2: press b\nsay {second}");
        assert_eq!(accepted(&said("d"), &old, &HEADINGS), Ok(old.clone()));
        let mixed = old.replace(&world("c", "d"), "say c\n");
        assert_eq!(accepted(&said("c"), &old, &HEADINGS), Ok(mixed));
    }

    #[test]
    fn the_review_shows_each_change_and_each_difference() {
        let old = steps(
            "step 1: press a\nsay a\nstep 2: press b\ndiffers x.md#b\nsay b\n\
             step 3: press c\nsay c\nstep 9: press z\nnothing",
        );
        let snapshot = steps(
            "step 1: press a\nsay a\nstep 2: press b\nsay other\n\
             step 3: press c\nsay c\nstep 4: press d\nsay d",
        );
        let nvda = parse_nvda("step 1: press a\nrun 1\nsay a\nrun 2\nnothing").expect("parses");
        assert_eq!(
            review(&snapshot, &old, &nvda),
            "step 1: press a
differs from NVDA, citing no parity entry
NVDA, run 2:
  nothing
Verbatim, world 2:
  say a

step 2: press b
has changed
no longer cites x.md#b
before:
  say b
now:
  say other

step 4: press d
is new
now:
  say d

step 9: press z
is gone
before:
  nothing

"
        );
    }
}
