//! A snapshot written from what Verbatim said, and what its author and its
//! reviewer read of it.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::speech::{Both, Expected, Line, Steps, listed};

/// What a run said, taken as a scenario's snapshot in place of an old one.
#[derive(Debug)]
pub struct Accepted<'a> {
    steps: Vec<Taken<'a>>,
    old: &'a Steps<Expected>,
}

/// A step of the new snapshot.
#[derive(Debug)]
struct Taken<'a> {
    heading: String,
    now: Expected,
    /// The old snapshot's step that it is, by what it does, whatever its number
    /// there; none for a new one.
    before: Option<&'a (String, Expected)>,
}

/// Takes what a run `said` in place of `old`, for the scenario whose steps are
/// `headings`, each step beside the old one that it is ([`paired`]): one whose speech
/// is the old one's on a world that the unchanged steps before it met too is the old
/// one, with its parity entry; any other holds what was said and cites none, since its
/// entry was given for other speech. Of the steps after the last one said, where the
/// run stopped, the old ones stay, and a new one waits for a run that says it.
///
/// # Errors
///
/// The run's steps are not the scenario's first.
pub fn accept<'a>(
    said: Steps<Expected>,
    old: &'a Steps<Expected>,
    headings: &[String],
) -> Result<Accepted<'a>, String> {
    let mut left = headings.iter();
    if let Some((heading, _)) = said.iter().find(|(said, _)| left.next() != Some(said)) {
        return Err(format!(
            "the run did {heading:?}, which the scenario does not have there now"
        ));
    }
    let lines = said.iter().map(|(_, now)| {
        let Both([lines, _]) = &now.speech;
        Some(&lines[..])
    });
    let new: Vec<_> = headings
        .iter()
        .map(|heading| words(heading))
        .zip(lines.chain(std::iter::repeat(None)))
        .collect();
    let pairs = paired(&new, old);
    let mut said = said.into_iter().map(|(_, now)| now);
    let mut worlds = vec![0, 1];
    let mut steps = Vec::new();
    for (place, heading) in headings.iter().enumerate() {
        let before = pairs.get(&place).and_then(|before| old.get(*before));
        let now = match (said.next(), before) {
            (Some(now), Some((_, old))) => {
                let Both([lines, _]) = &now.speech;
                let same = |world: &usize| old.speech.0.get(*world) == Some(lines);
                let met: Vec<usize> = worlds.iter().copied().filter(same).collect();
                if met.is_empty() {
                    now
                } else {
                    worlds = met;
                    old.clone()
                }
            }
            (Some(now), None) => now,
            (None, Some((_, old))) => old.clone(),
            (None, None) => continue,
        };
        steps.push(Taken {
            heading: heading.clone(),
            now,
            before,
        });
    }
    Ok(Accepted { steps, old })
}

/// What the step of a speech file's `heading` does, without its number.
fn words(heading: &str) -> &str {
    heading.split_once(": ").map_or(heading, |(_, words)| words)
}

/// Which step of `old`, by its place, each of `new` is, by its own: the most that do
/// the same in the same order, so that a step put in, taken out or renamed leaves
/// every other beside its own. `new` holds what each step does, and what it said if
/// the run came to it, which tells steps that do the same apart.
fn paired(new: &[(&str, Option<&[Line]>)], old: &Steps<Expected>) -> BTreeMap<usize, usize> {
    /// The best pairs of the steps from some place on in both, and their worth.
    type Best = (usize, Vec<(usize, usize)>);
    let worth = |(does, said): &(&str, Option<&[Line]>), (heading, old): &(String, Expected)| {
        if *does != words(heading) {
            return None;
        }
        let same = said.is_none_or(|said| old.speech.0.iter().any(|old| old == said));
        Some(if same { 2 } else { 1 })
    };
    // For the steps of `new` after the one at hand, by how many of `old` are left.
    let mut after: Vec<Best> = vec![Best::default(); old.len().saturating_add(1)];
    for (place, new) in new.iter().enumerate().rev() {
        let mut best = Best::default();
        let mut row = vec![best.clone()];
        let olds = old.iter().enumerate().rev();
        for ((before, old), after) in olds.zip(after.windows(2)) {
            let [without_both, without_new] = after else {
                continue;
            };
            if without_new.0 > best.0 {
                best = without_new.clone();
            }
            if let Some(worth) = worth(new, old)
                && without_both.0.saturating_add(worth) >= best.0
            {
                best = without_both.clone();
                best.0 = best.0.saturating_add(worth);
                best.1.push((place, before));
            }
            row.push(best.clone());
        }
        after = row;
    }
    let (_, pairs) = after.pop().unwrap_or_default();
    pairs.into_iter().collect()
}

impl Accepted<'_> {
    /// The new snapshot.
    #[must_use]
    pub fn snapshot(&self) -> Steps<Expected> {
        let steps = self.steps.iter();
        steps
            .map(|step| (step.heading.clone(), step.now.clone()))
            .collect()
    }

    /// Each step that is new or whose speech has changed, the old beside the new, and
    /// each that differs from what `nvda` said, with the entry it cites; then each old
    /// step that is gone.
    #[must_use]
    pub fn review(&self, nvda: &Steps<Both>) -> String {
        let mut out = String::new();
        for Taken {
            heading,
            now,
            before,
        } in &self.steps
        {
            let mut step = String::new();
            match before {
                None => {
                    step.push_str("is new\n");
                    write_worlds(&mut step, "now", &now.speech);
                }
                Some((_, old)) if old.speech != now.speech => {
                    step.push_str("has changed\n");
                    if let Some(entry) = &old.differs {
                        let _ = writeln!(step, "no longer cites {entry}");
                    }
                    write_worlds(&mut step, "before", &old.speech);
                    write_worlds(&mut step, "now", &now.speech);
                }
                Some(_) => {}
            }
            if let Some((_, nvda)) = nvda.iter().find(|(of, _)| of == heading) {
                write_differences(&mut step, now, nvda);
            }
            if !step.is_empty() {
                let _ = writeln!(out, "{heading}\n{step}");
            }
        }
        for gone in self.old {
            let kept = self.steps.iter().filter_map(|step| step.before);
            if !kept.into_iter().any(|before| before == gone) {
                let (heading, old) = gone;
                let _ = writeln!(out, "{heading}\nis gone");
                if let Some(entry) = &old.differs {
                    let _ = writeln!(out, "cited {entry}");
                }
                write_worlds(&mut out, "before", &old.speech);
                out.push('\n');
            }
        }
        out
    }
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
        let old = steps(old);
        let new = accept(steps(said), &old, &headings)?;
        let text = write_snapshot("x", &new.snapshot());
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

    /// A step put in, taken out or renamed leaves every other its speech and its entry,
    /// under its new number, though others do the same as it: of those, the run's
    /// speech tells which is the new one.
    #[test]
    fn a_change_of_the_steps_keeps_every_other_steps_entry() {
        let step = |number: usize, does: &str, says: &str| {
            format!("step {number}: press {does}\ndiffers x.md#{says}\nsay {says}\n\n")
        };
        let old = [
            step(1, "a", "a"),
            step(2, "down", "b"),
            step(3, "down", "c"),
        ]
        .concat();
        let change = |said: &str, headings: &[&str]| {
            let text = accepted(said, &old, headings).expect("the scenario's steps");
            format!("{text}\n")
        };
        // Put in before the two that do the same.
        let said = "step 1: press a\nsay a\nstep 2: press down\nsay new";
        let headings = [
            "step 1: press a",
            "step 2: press down",
            "step 3: press down",
        ];
        let four = [&headings[..], &["step 4: press down"]].concat();
        let put_in = "step 2: press down\nsay new\n\n";
        assert_eq!(
            change(said, &four),
            [
                &step(1, "a", "a"),
                put_in,
                &step(3, "down", "b"),
                &step(4, "down", "c")
            ]
            .concat()
        );
        // The same speech with the same steps is a change of the second.
        assert_eq!(
            change(said, &headings),
            [&step(1, "a", "a"), put_in, &step(3, "down", "c")].concat()
        );
        // The first taken out.
        assert_eq!(
            change(
                "step 1: press down\nsay b",
                &["step 1: press down", "step 2: press down"]
            ),
            [step(1, "down", "b"), step(2, "down", "c")].concat()
        );
        // The first renamed, and a step put in after where the run stopped.
        let renamed = [
            "step 1: press z",
            "step 2: press down",
            "step 3: press y",
            "step 4: press down",
        ];
        assert_eq!(
            change("step 1: press z\nsay a", &renamed),
            [
                "step 1: press z\nsay a\n\n",
                &step(2, "down", "b"),
                &step(4, "down", "c")
            ]
            .concat()
        );
    }

    /// A renamed step is shown as new, and the one that it was as gone, with its entry.
    #[test]
    fn the_review_shows_a_renamed_step_as_new_and_as_gone() {
        let old = steps("step 1: press a\ndiffers x.md#a\nsay a\nstep 2: press b\nsay b");
        let headings = ["step 1: press z", "step 2: press b"].map(str::to_owned);
        let said = steps("step 1: press z\nsay z");
        let new = accept(said, &old, &headings).expect("the scenario's steps");
        assert_eq!(
            new.review(&Vec::new()),
            "step 1: press z\nis new\nnow:\n  say z\n\n\
             step 1: press a\nis gone\ncited x.md#a\nbefore:\n  say a\n\n"
        );
    }

    #[test]
    fn the_review_shows_each_change_and_each_difference() {
        let old = steps(
            "step 1: press a\nsay a\nstep 2: press b\ndiffers x.md#b\nsay b\n\
             step 3: press c\nsay c\nstep 9: press z\nnothing",
        );
        let said = steps(
            "step 1: press a\nsay a\nstep 2: press b\nsay other\n\
             step 3: press c\nsay c\nstep 4: press d\nsay d",
        );
        let headings: Vec<String> = said.iter().map(|(heading, _)| heading.clone()).collect();
        let new = accept(said, &old, &headings).expect("the scenario's steps");
        let nvda = parse_nvda("step 1: press a\nrun 1\nsay a\nrun 2\nnothing").expect("parses");
        assert_eq!(
            new.review(&nvda),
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
