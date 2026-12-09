//! Where what Verbatim says in a replay is not what NVDA said.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use verbatim_scenario::files::{self, Found};
use verbatim_scenario::speech::{self, Line};
use verbatim_world::{Deed, Miss, Missed, Read, Why, World};

use crate::{Replay, Said, SpeechMiss};

/// What a replay gave that its run is judged by.
#[derive(Debug)]
pub struct Replayed<'a> {
    /// What Verbatim said.
    pub said: &'a [Said],
    /// Every read and deed the recording did not answer.
    pub misses: Vec<Miss>,
    /// What Verbatim said that the recording cannot time, each with the step
    /// it was said in.
    pub speech_misses: &'a [(Option<u32>, SpeechMiss)],
    /// The step the replay ended or stopped in, none before the first.
    pub step: Option<u32>,
}

impl Replay {
    /// What it gave so far, to be judged.
    #[must_use]
    pub fn replayed(&self) -> Replayed<'_> {
        Replayed {
            said: &self.said,
            misses: self.misses(),
            speech_misses: &self.speech_misses,
            step: self.step,
        }
    }
}

/// One of NVDA's two runs of a scenario.
#[derive(Debug)]
pub struct Run {
    scenario: String,
    /// Which run and which world, 1 or 2.
    number: usize,
    /// What sets the run's windows apart from another run's.
    token: String,
    /// Each step's heading, and what NVDA said in it.
    nvda: Vec<(String, Vec<Line>)>,
}

impl Run {
    /// The run `number`, 1 or 2, of its recording and the text of `nvda.txt`.
    ///
    /// # Errors
    ///
    /// When either is not as it is written, or their steps differ.
    pub fn new(scenario: &str, number: usize, world: &str, nvda: &str) -> Result<Self, String> {
        let run = Self::of(scenario, number, &token(world, scenario)?, nvda)?;
        let recorded = World::load(world).map_err(|error| error.to_string())?;
        let steps = recorded.steps();
        let steps = steps.map(|step| format!("step {}: {} {}", step.n, step.action, step.target));
        if !steps.eq(run.nvda.iter().map(|(heading, _)| heading.as_str())) {
            let name = files::NVDA;
            return Err(format!(
                "{name}: its headings are not the recording's steps"
            ));
        }
        Ok(run)
    }

    /// The run `number` of `nvda.txt`'s text, whose windows' titles end in
    /// `token`.
    fn of(scenario: &str, number: usize, token: &str, nvda: &str) -> Result<Self, String> {
        let nvda = speech::parse_nvda(nvda)?.into_iter();
        let nvda = nvda.map(|(heading, both)| {
            let run = number.checked_sub(1).and_then(|place| both.0.get(place));
            let run = run.ok_or_else(|| format!("{heading}: no run {number}"))?;
            Ok((heading, run.clone()))
        });
        Ok(Self {
            scenario: scenario.to_owned(),
            number,
            token: token.to_owned(),
            nvda: nvda.collect::<Result<_, String>>()?,
        })
    }

    /// Replays the recording of a scenario's run, and leaves its trace under
    /// `root`. Gives what there is to print.
    ///
    /// # Errors
    ///
    /// The same, when it fails.
    pub fn replay(root: &Path, found: &Found, number: usize) -> Result<String, String> {
        let scenario = &found.scenario.name;
        let failed = |error| format!("FAILED {scenario}, world {number}: {error}\n");
        let read = |name: &str| {
            let text = fs::read_to_string(found.folder().join(name));
            text.map_err(|error| failed(format!("{name}: {error}")))
        };
        let name = number
            .checked_sub(1)
            .and_then(|place| files::WORLDS.get(place));
        let world = read(name.ok_or_else(|| failed(format!("no world {number}")))?)?;
        let run = Self::new(scenario, number, &world, &read(files::NVDA)?).map_err(failed)?;
        let mut replay = Replay::new(&world).map_err(|error| failed(error.to_string()))?;
        let ran = catch_unwind(AssertUnwindSafe(|| while replay.release().is_some() {}));
        let stopped = ran.err().map(|panic| {
            let text = panic.downcast_ref::<String>().map(String::as_str);
            let text = text.or_else(|| panic.downcast_ref::<&str>().copied());
            text.unwrap_or("a panic").to_owned()
        });

        let trace = run.trace();
        let path = root.join(&trace);
        fs::create_dir_all(path.parent().unwrap_or(root))
            .and_then(|()| fs::write(&path, replay.trace.join("\n")))
            .map_err(|error| failed(format!("{trace}: {error}")))?;
        run.judge(&replay.replayed(), stopped.as_deref())
    }

    fn trace(&self) -> String {
        let name = &self.scenario;
        format!("target/scenario-replay/{name}/world-{}.log", self.number)
    }

    /// What there is to print of what its replay gave, which is over, or was
    /// stopped by a panic with this message.
    ///
    /// # Errors
    ///
    /// The same, when a step fails.
    pub fn judge(&self, replay: &Replayed, stopped: Option<&str>) -> Result<String, String> {
        let run = format!("{}, world {}", self.scenario, self.number);
        let misses = &replay.misses;
        let mut out = String::new();
        for miss in misses.iter().filter(|miss| miss.step.is_none()) {
            let _ = writeln!(out, "{run}, before step 1: {}", missing(miss));
        }
        let mut passed = true;
        let speech = replay.speech_misses.iter();
        for (_, miss) in speech.clone().filter(|(step, _)| step.is_none()) {
            passed = false;
            let _ = writeln!(out, "FAILED {run}, before step 1: speech: {miss}");
        }
        // A run stopped before step 1 fails that.
        let last = replay.step.unwrap_or(1);
        for (n, (heading, nvda)) in (1..).zip(&self.nvda) {
            let stopped = match stopped {
                Some(_) if n > last => {
                    let _ = writeln!(out, "not judged: {run}, {heading}");
                    continue;
                }
                stopped => stopped.filter(|_| n == last),
            };
            let said = self.said(replay, n);
            let (expected, wrong) = match files::expected(&self.scenario, n, nvda) {
                Ok(expected) => (expected, None),
                Err(wrong) => (nvda.clone(), Some(wrong)),
            };
            for line in nvda.iter().filter(|line| !expected.contains(line)) {
                let _ = writeln!(out, "not judged: {run}, {heading}: {line}");
            }
            let nvda = expected;
            let untimed = speech.clone().filter(|(step, _)| *step == Some(n));
            let untimed = untimed.map(|(_, miss)| format!("speech: {miss}"));
            let fails = misses.iter().filter(|miss| fails(miss, n)).map(missing);
            let mut fails = fails.chain(untimed).peekable();
            let same = heard(&said) == heard(&nvda);
            if same && wrong.is_none() && stopped.is_none() && fails.peek().is_none() {
                continue;
            }
            passed = false;
            let _ = writeln!(out, "FAILED {run}, {heading}");
            let [nvda, said] = [&nvda, &said].map(|lines| speech::listed(lines));
            let _ = write!(out, "NVDA, run {}:\n{nvda}Verbatim:\n{said}", self.number);
            let stopped = stopped.map(|stopped| format!("the run stopped: {stopped}"));
            for line in fails.chain(wrong).chain(stopped) {
                let _ = writeln!(out, "{line}");
            }
            let _ = writeln!(out, "trace: {}", self.trace());
        }
        if passed {
            let _ = writeln!(out, "passed {run}");
            Ok(out)
        } else {
            Err(out)
        }
    }

    /// What Verbatim said in a step.
    fn said(&self, replay: &Replayed, step: u32) -> Vec<Line> {
        let said = replay.said.iter();
        let said = said.filter(|said| said.step == Some(step) && !said.words.is_empty());
        let lines = said.map(|said| {
            let words = speech::without_token(&said.words, &self.token);
            if said.cut {
                Line::Cut(words)
            } else {
                Line::Say(words)
            }
        });
        lines.collect()
    }
}

/// The lines with any run of spaces as one. NVDA's recorder joins the pieces of
/// its speech with a space, and a piece such as the `Alt, ` of a shortcut key
/// ends in one (`nvda/source/speech/shortcutKeys.py`, `_getKeySpeech`).
fn heard(lines: &[Line]) -> Vec<Line> {
    let spaced = |words: &str| {
        let mut words = Vec::from_iter(words.chars());
        words.dedup_by(|one, other| (*one, *other) == (' ', ' '));
        String::from_iter(words)
    };
    let lines = lines.iter().map(|line| match line {
        Line::Say(words) => Line::Say(spaced(words)),
        Line::Cut(words) => Line::Cut(spaced(words)),
        Line::Sound(_) | Line::Tone { .. } => line.clone(),
    });
    lines.collect()
}

/// Whether a miss fails a step: a key's fails every later one too.
fn fails(miss: &Miss, step: u32) -> bool {
    let is_key = matches!(miss.what, Missed::Deed(Deed::Pass { .. }));
    miss.step
        .is_some_and(|of| of == step || is_key && of < step)
}

fn missing(miss: &Miss) -> String {
    let what = match &miss.what {
        Missed::Read(Read::property { element, name, .. }) => {
            format!("{name} of element {}", element.0)
        }
        what @ (Missed::Read(_) | Missed::Deed(_)) => format!("{what:?}"),
    };
    let (seconds, ms) = (miss.now.0 / 1_000_000, miss.now.0 / 1_000 % 1_000);
    match &miss.why {
        // The recording holds the deed; the reader never did it.
        Why::NotDone => format!("recorded but not done: at {seconds}.{ms:03} s, {what}"),
        why @ (Why::NeverRecorded
        | Why::NotYetRecorded
        | Why::PropertyNotRecorded
        | Why::PatternNotRecorded
        | Why::AttributeNotRecorded
        | Why::UnitNotRecorded
        | Why::LinkNotRecorded
        | Why::ListIncomplete
        | Why::NotCached
        | Why::Ambiguous
        | Why::Stale
        | Why::NotInParent
        | Why::TextChanged
        | Why::OtherText
        | Why::ProviderDecides
        | Why::SplitsCharacter
        | Why::NotExpected(_)
        | Why::TooLate) => {
            format!("missing from the recording: at {seconds}.{ms:03} s, {what}: {why:?}")
        }
    }
}

/// The token of the run that made a recording, which its windows' titles end
/// in.
///
/// # Errors
///
/// When the recording has not exactly one.
pub fn token(world: &str, scenario: &str) -> Result<String, String> {
    let start = format!("verbatim-e2e-{scenario}-");
    let names = world.split(&start).skip(1);
    let tokens = names.filter_map(|name| {
        let of_name = |c: char| c.is_ascii_alphanumeric() || c == '-';
        let name = name.split(|c| !of_name(c)).next()?;
        name.rsplit('-').next()
    });
    let tokens: BTreeSet<&str> = tokens.collect();
    match Vec::from_iter(tokens)[..] {
        [token] => Ok(token.to_owned()),
        ref tokens => Err(format!(
            "the recording has not one run's token, but {tokens:?}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use verbatim_core_rewrite::Speech;
    use verbatim_model::UtteranceId;
    use verbatim_world::format::ElementId;
    use verbatim_world::{Deed, Miss, Missed, Read, SimTime, Why};

    use super::{Replayed, Run};
    use crate::{Said, SpeechMiss};

    /// The token of `notepad_caret`'s first run.
    const TOKEN: &str = "mxcd76uf";

    const STEPS: [&str; 4] = [
        "step 1: press rightarrow",
        "step 2: press control+rightarrow",
        "step 3: press downarrow",
        "step 4: press home",
    ];

    /// The first run of `notepad_caret`, as if NVDA had said `nvda`.
    fn run(nvda: &str) -> Run {
        Run::of("notepad_caret", 1, TOKEN, nvda).expect("a run")
    }

    /// The same steps as NVDA's, in which it said nothing.
    fn silent() -> Run {
        let nvda = nvda();
        let headings = nvda.lines().filter(|line| line.starts_with("step "));
        let steps = headings.map(|heading| format!("{heading}\nnothing\n"));
        run(&steps.collect::<String>())
    }

    /// NVDA's run in which it said `said` in the steps in turn.
    fn saying(said: [&str; 4]) -> String {
        let steps = STEPS.into_iter().zip(said);
        let steps = steps.map(|(heading, said)| format!("{heading}\nsay {said}\n"));
        steps.collect()
    }

    /// NVDA's run of `notepad_caret`, in which it said a word or a character
    /// in each step.
    fn nvda() -> String {
        saying(["l", "beta", "delta epsilon", "d"])
    }

    /// Words Verbatim said in a step, heard in full or cut.
    fn said(step: Option<u32>, words: &str, cut: bool) -> Said {
        Said {
            step,
            speech: Speech::from(words),
            words: words.to_owned(),
            cut,
            utterance: UtteranceId(1),
        }
    }

    /// A replay that said `said`, ended in the last step, and missed nothing.
    fn replayed(said: &[Said]) -> Replayed<'_> {
        Replayed {
            said,
            misses: Vec::new(),
            speech_misses: &[],
            step: Some(4),
        }
    }

    /// The steps that fail in a report.
    fn failed(report: &Result<String, String>) -> Vec<&str> {
        let report = report.as_ref().err();
        let lines = report.into_iter().flat_map(|report| report.lines());
        let failed = lines.filter_map(|line| line.strip_prefix("FAILED notepad_caret, world 1, "));
        failed.collect()
    }

    /// Where a report points for a world's trace.
    const TRACE: &str = "trace: target/scenario-replay/notepad_caret/world-1.log\n";

    /// A failed step in which NVDA said `nvda` and Verbatim nothing.
    fn unsaid(step: &str, nvda: &str) -> String {
        format!(
            "FAILED notepad_caret, world 1, {step}\nNVDA, run 1:\n  say {nvda}\n\
             Verbatim:\n  nothing\n{TRACE}"
        )
    }

    /// The failures of NVDA's last three steps where Verbatim says nothing.
    fn unsaid_after_the_first() -> String {
        let said = ["beta", "delta epsilon", "d"];
        let steps = STEPS[1..].iter().zip(said);
        steps.map(|(step, said)| unsaid(step, said)).collect()
    }

    /// What is said before the first step is in none, and the second step's key
    /// cut the first's last words.
    #[test]
    fn a_step_that_says_something_else_fails_with_both_speeches() {
        let title = format!("verbatim-e2e-notepad_caret-{TOKEN}.txt - Notepad");
        let said = [
            said(None, "setup", false),
            said(Some(1), &title, false),
            said(Some(1), "l", false),
            said(Some(1), "long", true),
        ];
        let report = run(&nvda()).judge(&replayed(&said), None);
        assert_eq!(failed(&report), STEPS);
        let expected = "FAILED notepad_caret, world 1, step 1: press rightarrow
NVDA, run 1:
  say l
Verbatim:
  say verbatim-e2e-notepad_caret-{run}.txt - Notepad
  say l
  cut long
trace: target/scenario-replay/notepad_caret/world-1.log
";
        let report = report.expect_err("it fails");
        assert_eq!(report, expected.to_owned() + &unsaid_after_the_first());
        assert_eq!(failed(&silent().judge(&replayed(&said), None)), STEPS[..1]);
    }

    const CARETS: [&str; 4] = ["0 0 1", "1 1 6", "6 6 23", "23 23 17"];

    /// Verbatim's run that said `CARETS` in the steps in turn.
    fn carets() -> Vec<Said> {
        let steps = (1..).zip(CARETS);
        steps
            .map(|(step, words)| said(Some(step), words, false))
            .collect()
    }

    #[test]
    fn speech_equal_to_nvdas_passes() {
        let carets = carets();
        let nvda = saying(CARETS);
        let report = run(&nvda).judge(&replayed(&carets), None);
        let passed = "passed notepad_caret, world 1\n".to_owned();
        assert_eq!(report, Ok(passed));
        for other in ["cut 6 6 23", "say 6 6 24"] {
            let nvda = nvda.replace("say 6 6 23", other);
            let report = run(&nvda).judge(&replayed(&carets), None);
            assert_eq!(failed(&report), [STEPS[2]]);
        }
    }

    /// Words NVDA never said have no length to be said for, and fail their
    /// step however the step's speech compares; before the first step they
    /// fail the run.
    #[test]
    fn speech_the_recording_cannot_time_fails_its_step() {
        let said = [said(None, "early", false), said(Some(1), "unheard", true)];
        let speech_misses = [
            (None, SpeechMiss::Unrecorded("early".to_owned())),
            (Some(1), SpeechMiss::Unrecorded("unheard".to_owned())),
        ];
        let replayed = Replayed {
            speech_misses: &speech_misses,
            ..replayed(&said)
        };
        let nvda = nvda().replace("say l", "say unheard");
        let report = run(&nvda).judge(&replayed, None).expect_err("it fails");
        let expected = "FAILED notepad_caret, world 1, before step 1: speech: \
                        the recording has no request \"early\" left
FAILED notepad_caret, world 1, step 1: press rightarrow
NVDA, run 1:
  say unheard
Verbatim:
  cut unheard
speech: the recording has no request \"unheard\" left
";
        assert_eq!(
            report,
            expected.to_owned() + TRACE + &unsaid_after_the_first()
        );
    }

    #[test]
    fn spaces_in_a_row_are_judged_as_one_and_printed_as_they_are() {
        let mut said = carets();
        said[2].words = "6   6 23".to_owned();
        let nvda = saying(["0 0  1", "1 1 6", "6 6 23", "23 23 17"]);
        let report = run(&nvda).judge(&replayed(&said), None);
        let passed = "passed notepad_caret, world 1\n".to_owned();
        assert_eq!(report, Ok(passed));

        let nvda = nvda.replace("0 0  1", "0 0  2").replace("6 6 23", "66 23");
        let report = run(&nvda).judge(&replayed(&said), None);
        assert_eq!(failed(&report), [STEPS[0], STEPS[2]]);
        let report = report.expect_err("it fails");
        let expected = [
            (STEPS[0], "  say 0 0  2\nVerbatim:\n  say 0 0 1\n"),
            (STEPS[2], "  say 66 23\nVerbatim:\n  say 6   6 23\n"),
        ];
        let expected = expected.map(|(step, speech)| {
            format!("FAILED notepad_caret, world 1, {step}\nNVDA, run 1:\n{speech}{TRACE}")
        });
        assert_eq!(report, expected.concat());
    }

    /// A read the recording does not answer, at `now` in `step`.
    fn unread(now: u64, step: Option<u32>) -> Miss {
        Miss {
            now: SimTime(now),
            step,
            what: Missed::Read(Read::runtime_id {
                element: ElementId("1.2.3".to_owned()),
            }),
            why: Why::NeverRecorded,
        }
    }

    #[test]
    fn a_miss_fails_its_step_and_a_keys_every_later_one() {
        let misses = vec![unread(20_000_000, None), unread(53_700_000, Some(3))];
        let replay = Replayed {
            misses,
            ..replayed(&[])
        };
        let report = silent().judge(&replay, None);
        assert_eq!(failed(&report), [STEPS[2]]);
        let report = report.expect_err("it fails");
        let unread = "Read(runtime_id { element: ElementId(\"1.2.3\") }): NeverRecorded";
        let expected = format!(
            "notepad_caret, world 1, before step 1: missing from the recording: at 20.000 s, \
             {unread}\nFAILED notepad_caret, world 1, {}\nNVDA, run 1:\n  nothing\n\
             Verbatim:\n  nothing\nmissing from the recording: at 53.700 s, {unread}\n{TRACE}",
            STEPS[2]
        );
        assert_eq!(report, expected);

        // The third step's key is never released.
        let release = Deed::Pass {
            vk: 40,
            extended: true,
            released: true,
        };
        let key = Miss {
            now: SimTime(53_097_375),
            step: Some(3),
            what: Missed::Deed(release),
            why: Why::NotDone,
        };
        // A recorded deed the reader never did is not missing from the
        // recording.
        assert_eq!(
            super::missing(&key),
            "recorded but not done: at 53.097 s, \
             Deed(Pass { vk: 40, extended: true, released: true })"
        );
        let replay = Replayed {
            misses: vec![key],
            ..replayed(&[])
        };
        assert_eq!(failed(&silent().judge(&replay, None)), STEPS[2..]);
    }

    #[test]
    fn a_stopped_run_fails_the_step_it_stopped_in() {
        let before = Replayed {
            step: None,
            ..replayed(&[])
        };
        let report = silent().judge(&before, Some("why"));
        assert_eq!(failed(&report), STEPS[..1]);
        let second = Replayed {
            step: Some(2),
            ..replayed(&[])
        };
        let report = silent().judge(&second, Some("why"));
        assert_eq!(failed(&report), [STEPS[1]]);
        // No later step ran, so none is compared.
        assert_eq!(
            failed(&run(&nvda()).judge(&second, Some("why"))),
            STEPS[..2]
        );
        let report = report.expect_err("it fails");
        let later = STEPS[2..].iter();
        let later = later.map(|step| format!("not judged: notepad_caret, world 1, {step}\n"));
        let expected = format!(
            "FAILED notepad_caret, world 1, {}\nNVDA, run 1:\n  nothing\nVerbatim:\n  nothing\n\
             the run stopped: why\n{TRACE}{}",
            STEPS[1],
            later.collect::<String>()
        );
        assert_eq!(report, expected);
    }
}
