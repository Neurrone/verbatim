//! Where what Verbatim says in a replay is not what NVDA said.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use verbatim_scenario::files::{self, Found};
use verbatim_scenario::speech::{self, Line};
use verbatim_world::{Deed, Miss, Missed, Read, World};

use crate::Replay;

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
        let nvda = speech::parse_nvda(nvda)?;
        let recorded = World::load(world).map_err(|error| error.to_string())?;
        let steps = recorded.steps();
        let steps = steps.map(|step| format!("step {}: {} {}", step.n, step.action, step.target));
        if !steps.eq(nvda.iter().map(|(heading, _)| heading.as_str())) {
            let name = files::NVDA;
            return Err(format!(
                "{name}: its headings are not the recording's steps"
            ));
        }
        let nvda = nvda.into_iter();
        let nvda = nvda.map(|(heading, both)| (heading, both.0[number - 1].clone()));
        Ok(Self {
            scenario: scenario.to_owned(),
            number,
            token: token(world, scenario)?,
            nvda: nvda.collect(),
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
        let world = read(files::WORLDS[number - 1])?;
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
        run.judge(&replay, stopped.as_deref())
    }

    fn trace(&self) -> String {
        let name = &self.scenario;
        format!("target/scenario-replay/{name}/world-{}.log", self.number)
    }

    /// What there is to print of its replay, which is over, or was stopped by
    /// a panic with this message.
    ///
    /// # Errors
    ///
    /// The same, when a step fails.
    pub fn judge(&self, replay: &Replay, stopped: Option<&str>) -> Result<String, String> {
        let run = format!("{}, world {}", self.scenario, self.number);
        let misses = replay.misses();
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
    fn said(&self, replay: &Replay, step: u32) -> Vec<Line> {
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
        what => format!("{what:?}"),
    };
    let (seconds, ms) = (miss.now.0 / 1_000_000, miss.now.0 / 1_000 % 1_000);
    let why = &miss.why;
    format!("missing from the recording: at {seconds}.{ms:03} s, {what}: {why:?}")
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
