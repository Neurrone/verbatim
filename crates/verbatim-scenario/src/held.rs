//! What a run of Verbatim said, held to its scenario's snapshot: the one
//! comparison, over one type ([`Held`]), of the live run
//! (`verbatim-e2e`), and of a recording of one
//! (`verbatim-scenario-replay`).
//!
//! - One world holds for the whole run: a step's speech must be, whole, the
//!   snapshot's on a world that every step before it met too.
//! - What is the run's and not the scenario's is taken out by one rule: its
//!   token ([`Run::token`]), and the recording's announcement as a Core
//!   starts ([`Level::announcement`]).

use std::fmt::Write as _;

use verbatim_model::UtteranceEnding;

use crate::scenario::{Action, Evidence, Fault, Scenario, Step};
use crate::speech::{Both, Expected, Line, Steps, listed, without_stage, without_token};

/// What a run was recorded at, whose announcement each of its Cores said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// `--record detailed`.
    Detailed,
    /// `--record video`.
    Video,
}

impl Level {
    /// Its name on Verbatim's command line.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Detailed => "detailed",
            Self::Video => "video",
        }
    }

    /// What Verbatim says as a Core starts that records at it.
    #[must_use]
    pub const fn announcement(self) -> &'static str {
        match self {
            Self::Detailed => "Recording enabled",
            Self::Video => "Recording with screen and audio capture enabled",
        }
    }
}

/// What a run's speech has of the run and not of the scenario.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The token its fixtures' names hold.
    pub token: String,
    /// What it was recorded at, or none.
    pub level: Option<Level>,
}

/// How an utterance ended, as a step is held to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Its audio began to play, and all of it was heard.
    Heard,
    /// It completed and none of its audio ever began to play.
    Silent,
    /// It was cut off or dropped, whether or not its audio had begun.
    Cut,
    /// It failed, for this reason.
    Failed(String),
}

impl Ending {
    /// That of an utterance that ended with `ending`, whose audio had `started`
    /// to play by then or not.
    #[must_use]
    pub fn of(ending: UtteranceEnding, started: bool) -> Self {
        match ending {
            UtteranceEnding::Completed if started => Self::Heard,
            UtteranceEnding::Completed => Self::Silent,
            UtteranceEnding::Cancelled => Self::Cut,
            UtteranceEnding::Failed(why) => Self::Failed(why),
        }
    }
}

/// One thing a run said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// An utterance.
    Utterance {
        /// Its words, as speech queued them.
        text: String,
        /// How it ended; none while it has not.
        ending: Option<Ending>,
    },
    /// A sound played on its own, by its indication.
    Sound(String),
}

/// `said`, a reader's words, as the speech files hold them: with `{run}` in
/// place of the run's `token`, `{stage}` in place of the machine's folder in the
/// address of a file of the harness's, and with no white space around it, which is not
/// heard (NVDA removes it, `speech/speech.py`, `processText`).
#[must_use]
pub fn spoken(said: &str, token: &str) -> String {
    without_token(&without_stage(said.trim()), token)
}

/// A run's speech held to its scenario's snapshot, step by step in order.
#[derive(Debug)]
pub struct Held<'a> {
    scenario: &'a Scenario,
    /// None while the scenario has none.
    snapshot: Option<Steps<Expected>>,
    run: Run,
    /// NVDA's worlds whose snapshot the run has said so far, from 0.
    worlds: Vec<usize>,
    said: Steps<Expected>,
}

impl<'a> Held<'a> {
    /// The run `run` of `scenario`, none of whose steps are done.
    #[must_use]
    pub fn new(scenario: &'a Scenario, snapshot: Option<Steps<Expected>>, run: Run) -> Self {
        Self {
            scenario,
            snapshot,
            run,
            worlds: vec![0, 1],
            said: Vec::new(),
        }
    }

    /// Whether the run is held to a snapshot.
    #[must_use]
    pub const fn has_snapshot(&self) -> bool {
        self.snapshot.is_some()
    }

    /// What it said at each step so far, in the snapshot's layout.
    #[must_use]
    pub const fn said(&self) -> &Steps<Expected> {
        &self.said
    }

    /// Whether what it said at `step`, the last one held, is among [`Self::said`]:
    /// it is once it can be compared, so a step refused all the same is refused
    /// for its speech alone, which a new snapshot can hold.
    #[must_use]
    pub fn kept(&self, step: &Step) -> bool {
        (self.said.last()).is_some_and(|(said, _)| *said == step.heading())
    }

    /// Whether more of `step`'s speech is to come after `said`: some world
    /// still met has its snapshot's start in it and more left, and none is
    /// whole, since once one is whole what follows comes with the idle report.
    /// Nothing tells it of a step that the snapshot does not have, which
    /// [`Self::step`] refuses.
    ///
    /// # Errors
    ///
    /// An utterance failed or had words and no sound.
    pub fn more_to_come(&self, step: &Step, said: &[Said]) -> Result<bool, String> {
        let Ok(Some(expected)) = self.expected(step) else {
            return Ok(false);
        };
        // An utterance still playing has no ending to judge.
        let lines: Result<Vec<Line>, String> = said.iter().map(|said| self.line(said)).collect();
        Ok(more_to_come(&self.worlds, expected, &lines?))
    }

    /// Holds all that was `said` at `step`, the next of the scenario's, to the
    /// snapshot of some world that the steps before it met too, and keeps it
    /// among what the run said.
    ///
    /// # Errors
    ///
    /// The step is not the scenario's next, an utterance did not end, failed or
    /// had words and no sound, the recording's announcement was not said as a Core started, the
    /// snapshot does not have the step, or the speech is no such world's.
    pub fn step(&mut self, step: &Step, said: &[Said]) -> Result<(), String> {
        let next = self.scenario.steps.get(self.said.len());
        if next != Some(step) {
            return Err(format!(
                "the scenario's next step is {}",
                next.map_or_else(|| "none".to_owned(), Step::heading)
            ));
        }
        let mut lines = Vec::new();
        for said in said {
            if let Said::Utterance { text, ending: None } = said {
                return Err(format!("{text:?} did not end"));
            }
            lines.push(self.line(said)?);
        }
        if starts_a_core(step)
            && let Some(level) = self.run.level
        {
            take_announcement(&mut lines, level.announcement())?;
        }
        let expected = Expected {
            speech: Both([lines.clone(), lines.clone()]),
            differs: None,
        };
        self.said.push((step.heading(), expected));
        let Some(expected) = self.expected(step)?.cloned() else {
            return Ok(());
        };
        kept_worlds(&mut self.worlds, &expected, &lines).map_or(Ok(()), Err)
    }

    /// The snapshot's speech for `step`, in both worlds; none while the
    /// scenario has no snapshot.
    fn expected(&self, step: &Step) -> Result<Option<&[Vec<Line>; 2]>, String> {
        let Some(steps) = &self.snapshot else {
            return Ok(None);
        };
        let heading = step.heading();
        steps
            .iter()
            .find(|(of, _)| *of == heading)
            .map(|(_, expected)| Some(&expected.speech.0))
            .ok_or_else(|| "the snapshot does not have it".to_owned())
    }

    /// What was `said` as a line of the snapshot, cut off when it ended so,
    /// and taken as heard in full while it has no ending.
    ///
    /// # Errors
    ///
    /// It failed, or it has a letter or a digit and ended with none of its audio
    /// heard, as from a synthesizer that gives no sound. Neither is ever in a
    /// snapshot. An utterance at volume 0 is refused so too, which no scenario says.
    fn line(&self, said: &Said) -> Result<Line, String> {
        match said {
            Said::Sound(name) => Ok(Line::Sound(name.clone())),
            Said::Utterance { text, ending } => {
                let spoken = spoken(text, &self.run.token);
                match ending {
                    Some(Ending::Silent) if spoken.contains(char::is_alphanumeric) => {
                        Err(format!("{text:?} ended with no sound"))
                    }
                    None | Some(Ending::Heard | Ending::Silent) => Ok(Line::Say(spoken)),
                    Some(Ending::Cut) => Ok(Line::Cut(spoken)),
                    Some(Ending::Failed(why)) => Err(format!("{text:?} failed: {why}")),
                }
            }
        }
    }
}

/// Whether the last of `steps` ends with the reader's exit, so that nothing
/// comes after what it said.
#[must_use]
pub fn ends_with_the_reader(steps: &[Step]) -> bool {
    steps
        .last()
        .is_some_and(|step| matches!(step.until, Evidence::Exit))
}

/// Whether a Core starts at `step`, with the start sound and the recording's
/// announcement: at the reader's own start, and after a fault in Core.
fn starts_a_core(step: &Step) -> bool {
    matches!(
        step.action,
        Action::StartReader | Action::Fault(Fault::Core(_))
    )
}

/// Whether more is to come after `lines` on the `worlds` still met
/// ([`Held::more_to_come`]).
fn more_to_come(worlds: &[usize], expected: &[Vec<Line>; 2], lines: &[Line]) -> bool {
    let left: Vec<usize> = worlds
        .iter()
        .filter_map(|world| left(expected.get(*world)?, lines))
        .collect();
    !left.is_empty() && !left.contains(&0)
}

/// Holds a step's whole `lines` to the snapshot of the `worlds` the steps
/// before it met, keeping the worlds whose snapshot they are; the
/// difference, when none is left.
fn kept_worlds(
    worlds: &mut Vec<usize>,
    expected: &[Vec<Line>; 2],
    lines: &[Line],
) -> Option<String> {
    let mut differs = format!("Verbatim said\n{}", listed(lines));
    for (number, (world, snapshot)) in (1..).zip(expected.iter().enumerate()) {
        if worlds.contains(&world) {
            let snapshot = listed(snapshot);
            let _ = write!(differs, "and its snapshot on world {number} is\n{snapshot}");
        }
    }
    worlds.retain(|world| {
        expected
            .get(*world)
            .is_some_and(|expected| expected == lines)
    });
    worlds.is_empty().then_some(differs)
}

/// How many of `expected`'s lines are left to say after `lines`, however
/// those ended; `None` when they are not its start.
fn left(expected: &[Line], lines: &[Line]) -> Option<usize> {
    let mut both = expected.iter().zip(lines);
    let left = expected.len().checked_sub(lines.len());
    left.filter(|_| both.all(|(expected, line)| expected.says_as(line)))
}

/// Takes the recording's announcement, `announcement`, out of a starting
/// Core's `lines`, since it is the run's level and not the scenario's
/// speech, after holding it to its rule: heard in full, right after the
/// start sound and before the focus.
fn take_announcement(lines: &mut Vec<Line>, announcement: &str) -> Result<(), String> {
    let said = |line: &Line| match line {
        Line::Say(text) | Line::Cut(text) => text == announcement,
        Line::Sound(_) | Line::Tone { .. } => false,
    };
    match lines.iter().position(said) {
        Some(1) if lines.first() == Some(&Line::Sound("start".to_owned())) => {
            match lines.remove(1) {
                Line::Say(_) => Ok(()),
                cut @ (Line::Cut(_) | Line::Sound(_) | Line::Tone { .. }) => Err(format!(
                    "the recording's announcement was not heard in full: {cut:?}"
                )),
            }
        }
        Some(at) => Err(format!(
            "the recording's announcement was said at {at}, not right after the start sound: {lines:?}"
        )),
        None => Err(format!(
            "the recording's announcement was not said: {lines:?}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::parse_snapshot;

    fn say(text: &str) -> Line {
        Line::Say(text.to_owned())
    }

    fn uttered(text: &str, ending: Option<Ending>) -> Said {
        Said::Utterance {
            text: text.to_owned(),
            ending,
        }
    }

    /// A Core's announcement is taken out when heard in full right
    /// after the start sound, and refused when cut or out of place.
    #[test]
    fn the_announcement_is_taken_only_when_heard_in_its_place() {
        let start = || Line::Sound("start".to_owned());
        let mut lines = vec![start(), say("rec"), say("focus")];
        assert_eq!(take_announcement(&mut lines, "rec"), Ok(()));
        assert_eq!(lines, [start(), say("focus")]);
        let mut cut = vec![start(), Line::Cut("rec".to_owned()), say("focus")];
        assert!(take_announcement(&mut cut, "rec").is_err());
        let mut late = vec![start(), say("focus"), say("rec")];
        assert!(take_announcement(&mut late, "rec").is_err());
        assert!(take_announcement(&mut vec![start()], "rec").is_err());
    }

    #[test]
    fn a_live_run_waits_for_the_rest_of_a_worlds_speech() {
        let expected = [say("a"), Line::Cut("b".to_owned())];
        assert_eq!(left(&expected, &[]), Some(2));
        assert_eq!(left(&expected, &[say("a")]), Some(1));
        assert_eq!(left(&expected, &[say("b")]), None);
        // An utterance still playing has no ending to judge.
        assert_eq!(left(&expected, &[say("a"), say("b")]), Some(0));
        assert_eq!(left(&expected, &[say("a"), say("b"), say("c")]), None);
    }

    #[test]
    fn a_step_waits_while_a_world_still_met_has_more_and_none_is_whole() {
        let expected = [vec![say("a"), say("b")], vec![say("a")]];
        // World 2 is whole at "a": the rest comes with the idle report.
        assert!(!more_to_come(&[0, 1], &expected, &[say("a")]));
        // World 2 no longer met, world 1 has "b" to come.
        assert!(more_to_come(&[0], &expected, &[say("a")]));
        assert!(!more_to_come(&[0], &expected, &[say("a"), say("b")]));
        // Speech that is no world's start waits for nothing more.
        assert!(!more_to_come(&[0, 1], &expected, &[say("c")]));
    }

    #[test]
    fn a_step_keeps_the_worlds_whose_snapshot_it_said_whole() {
        let expected = [vec![say("a"), say("b")], vec![say("a")]];
        let mut worlds = vec![0, 1];
        assert_eq!(kept_worlds(&mut worlds, &expected, &[say("a")]), None);
        assert_eq!(worlds, [1]);
        // A step's speech that is no world's fails, naming every world
        // still met.
        let problem = kept_worlds(&mut worlds, &expected, &[say("c")]);
        assert_eq!(
            problem.as_deref(),
            Some("Verbatim said\n  say c\nand its snapshot on world 2 is\n  say a\n")
        );
        assert_eq!(worlds, [0usize; 0]);
    }

    /// A scenario of two steps, whose snapshot is `a` then `b` on world 1 and
    /// `c` then `d` on world 2.
    fn two_steps() -> (Scenario, Steps<Expected>) {
        let scenario = Scenario::parse(
            "two",
            "reference none a test\nfixture text-box text=\"a\"\n\nbody\npress a\n  until handled\npress b\n  until handled\n",
        )
        .expect("a scenario");
        let snapshot = parse_snapshot(
            "step 1: press a\nworld 1\nsay a\nworld 2\nsay c\nstep 2: press b\nworld 1\nsay b {run}\nworld 2\nsay d\n",
        )
        .expect("a snapshot");
        (scenario, snapshot)
    }

    /// What a run that said `said` at the two steps comes to.
    fn held(said: [&[Said]; 2]) -> Result<(), String> {
        let (scenario, snapshot) = two_steps();
        let run = Run {
            token: "mwp1l".to_owned(),
            level: Some(Level::Detailed),
        };
        let mut held = Held::new(&scenario, Some(snapshot), run);
        for (step, said) in scenario.steps.iter().zip(said) {
            held.step(step, said)?;
        }
        Ok(())
    }

    /// One world holds for the whole run: the first step of one and the second
    /// of the other is no run of either. White space around its words is not heard.
    #[test]
    fn one_world_holds_for_every_step() {
        let whole = |text| [uttered(text, Some(Ending::Heard))];
        assert_eq!(held([&whole("a"), &whole(" b mwp 1 l\r\n")]), Ok(()));
        assert_eq!(held([&whole("c"), &whole("d")]), Ok(()));
        let mixed = held([&whole("a"), &whole("d")]).expect_err("of two worlds");
        assert!(mixed.contains("snapshot on world 1"), "{mixed}");
        assert!(!mixed.contains("snapshot on world 2"), "{mixed}");
    }

    /// An utterance is what the snapshot says only as it ended: one cut off is
    /// not one heard in full, one that did not end or that failed is refused by
    /// name, and a sound is no utterance.
    #[test]
    fn how_an_utterance_ended_is_part_of_what_was_said() {
        let after = |said: Said| held([&[said], &[]]).expect_err("not what the snapshot has");
        let cut = after(uttered("a", Some(Ending::Cut)));
        assert!(cut.contains("cut a"), "{cut}");
        let failed = Ending::Failed("no voice".to_owned());
        let failed = after(uttered("a", Some(failed)));
        assert_eq!(failed, "\"a\" failed: no voice");
        let silent = after(uttered("a", Some(Ending::Silent)));
        assert_eq!(silent, "\"a\" ended with no sound");
        let unended = after(uttered("a", None));
        assert_eq!(unended, "\"a\" did not end");
        let sound = after(Said::Sound("a".to_owned()));
        assert!(sound.contains("sound a"), "{sound}");
    }

    /// Speech that differs is kept, for a new snapshot to hold; speech that
    /// cannot be compared is not.
    #[test]
    fn only_speech_that_can_be_accepted_is_kept() {
        let (scenario, snapshot) = two_steps();
        let first = &scenario.steps[0];
        let kept = |ending| {
            let run = Run {
                token: "mwp1l".to_owned(),
                level: None,
            };
            let mut held = Held::new(&scenario, Some(snapshot.clone()), run);
            assert!(!held.kept(first));
            let refused = held.step(first, &[uttered("other", ending)]);
            refused.expect_err("not what the snapshot has");
            held.kept(first)
        };
        assert!(kept(Some(Ending::Heard)));
        assert!(!kept(Some(Ending::Failed("why".to_owned()))));
        assert!(!kept(None));
    }

    /// A step that the snapshot does not have, as one put in or renamed since, has its
    /// speech taken up to the idle report and kept, and is then refused.
    #[test]
    fn a_step_that_the_snapshot_does_not_have_is_kept_and_refused() {
        let (scenario, mut snapshot) = two_steps();
        snapshot.remove(0);
        let first = &scenario.steps[0];
        let run = Run {
            token: "mwp1l".to_owned(),
            level: None,
        };
        let mut held = Held::new(&scenario, Some(snapshot), run);
        assert_eq!(held.more_to_come(first, &[uttered("a", None)]), Ok(false));
        let refused = held.step(first, &[uttered("a", Some(Ending::Heard))]);
        assert_eq!(refused, Err("the snapshot does not have it".to_owned()));
        assert!(held.kept(first));
        assert_eq!(held.said().len(), 1);
    }

    /// Only what has a letter or a digit must sound, in any script, and only
    /// where it was not cut: an empty utterance, or one of marks alone, may rightly
    /// have none.
    #[test]
    fn only_an_utterance_with_words_must_sound() {
        let (scenario, _) = two_steps();
        let run = Run {
            token: "mwp1l".to_owned(),
            level: None,
        };
        let held = Held::new(&scenario, None, run);
        let silent = |text| {
            held.line(&uttered(
                text,
                Some(Ending::of(UtteranceEnding::Completed, false)),
            ))
            .is_ok()
        };
        assert_eq!(
            ["", " \r\n", "...", "a", "7", "é", "字"].map(silent),
            [true, true, true, false, false, false, false]
        );
        let cut = Ending::of(UtteranceEnding::Cancelled, false);
        let cut = held.line(&uttered("a", Some(cut)));
        assert_eq!(cut, Ok(Line::Cut("a".to_owned())));
    }

    /// Steps come in the scenario's order, each once.
    #[test]
    fn a_step_out_of_the_scenarios_order_is_refused() {
        let (scenario, snapshot) = two_steps();
        let run = Run {
            token: "mwp1l".to_owned(),
            level: None,
        };
        let mut held = Held::new(&scenario, Some(snapshot), run);
        let refused = held.step(&scenario.steps[1], &[]).expect_err("the second");
        assert_eq!(refused, "the scenario's next step is step 1: press a");
    }
}
