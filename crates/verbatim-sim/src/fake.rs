//! The fake peers. Each keeps the protocol and answers with what it was
//! asked for once the simulator says that its work is done.

use std::collections::{BTreeSet, VecDeque};
use std::num::NonZeroU64;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Batch, BatchStep, Done, Followed, Following, Missing, Op, Results, StepOutcome, Vitals,
};
use verbatim_model::peer::fixtures::{self, Side};
use verbatim_model::peer::{
    AbortedBy, Answer, Asked, CancelReason, EndReason, Fate, IdKind, Item, Minted, Outcome,
    Position, RequestNumber, Role, Time, ToPeer,
};
use verbatim_model::property::{PropertyAnswer, PropertyValues};
use verbatim_model::{Pid, UtteranceId};

use crate::Process;
use crate::check::{Broken, Rule, Wrong};

/// Work a peer does away from its root, which the simulator times.
#[derive(Debug)]
pub(crate) enum Job {
    /// Run a batch.
    Batch(RequestNumber, Batch),
    /// Start a process.
    Start(RequestNumber, Role),
    /// Make it ready.
    Ready(RequestNumber, Role),
    /// Speak an utterance, or drop it.
    Speak(UtteranceId),
}

/// What an application does, as the listener hears it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Happened {
    /// The focus moved.
    Focus,
    /// This window came to the front.
    Foreground(u64),
    /// This application exited.
    Exited(Pid),
}

/// What a fake peer takes.
#[derive(Debug)]
pub(crate) enum Heard {
    /// A message of Core's.
    Message(ToPeer),
    /// An utterance to speak.
    Say(UtteranceId),
    /// A job is done; whether its object was gone.
    Did(Job, bool),
    /// An application did something.
    Happened(Happened),
    /// A process it runs ended.
    Ended(RequestNumber),
}

/// What a fake peer does.
#[derive(Debug)]
pub(crate) enum Does {
    /// Sends Core a message.
    Send(Answer),
    /// Begins a job.
    Begin(Job),
    /// A process it runs takes messages.
    Ready(RequestNumber, Role),
    /// Ends a process.
    End(RequestNumber),
    /// Abandons the worker of a batch Core withdrew before.
    Stopped,
    /// Finds a rule broken.
    Broke(Broken),
}

/// A follow of the desktop.
#[derive(Clone, Copy, Debug)]
struct Desktop {
    number: RequestNumber,
    /// Whether its events are told.
    registered: bool,
}

fn follows_desktop(step: &BatchStep) -> bool {
    matches!(&step.op, Op::Follow(follow) if matches!(follow.of, Followed::Desktop(_)))
}

/// A fake peer, whatever its role: what it is asked says what it does.
#[derive(Debug, Default)]
pub(crate) struct Fake {
    side: Side,
    /// What waits for Core to have stepped more of its messages.
    waiting: VecDeque<Answer>,
    /// Its follow of the desktop.
    desktop: Option<Desktop>,
    /// Updates of it, answered once it is registered.
    updates: Vec<(RequestNumber, Batch)>,
    /// Core's `Listen`.
    listen: Option<RequestNumber>,
    /// The processes it runs.
    runs: BTreeSet<RequestNumber>,
    /// The batches whose workers run.
    running: BTreeSet<RequestNumber>,
    /// Those whose workers are abandoned to their calls.
    abandoned: BTreeSet<RequestNumber>,
    minted: u64,
    wrong: Option<Wrong>,
    does: Vec<Does>,
}

/// What a fake peer shows of itself.
#[derive(Debug)]
pub(crate) struct Shown {
    /// The requests it has yet to end.
    pub(crate) open: BTreeSet<RequestNumber>,
    /// How many objects it keeps, and how many of them Core last named.
    pub(crate) kept: (usize, usize),
}

impl Process for Fake {
    type Input = Heard;
    type Effect = Does;
    type Dump = Shown;

    fn step(&mut self, heard: Heard, _now: Time) -> Vec<Does> {
        match heard {
            Heard::Message(message) => self.read(message),
            Heard::Say(utterance) => self.does.push(Does::Begin(Job::Speak(utterance))),
            Heard::Did(job, gone) => self.did(job, gone),
            Heard::Happened(happened) => self.tell(happened),
            Heard::Ended(served) => {
                if self.runs.remove(&served) {
                    let exited = Outcome::Ended(EndReason::ProcessExited);
                    self.send(fixtures::ended(served, exited));
                }
            }
        }
        while !self.side.full() {
            let Some(answer) = self.waiting.pop_front() else {
                break;
            };
            self.post(answer);
        }
        std::mem::take(&mut self.does)
    }

    /// Its root waits for no time.
    fn next_due(&self) -> Option<Time> {
        None
    }

    fn dump(&self) -> Shown {
        Shown {
            open: self.side.open.clone(),
            kept: (self.side.kept.len(), self.side.held.ids.len()),
        }
    }
}

impl Fake {
    pub(crate) fn new(wrong: Option<Wrong>) -> Self {
        Self {
            wrong,
            ..Self::default()
        }
    }

    /// Whether a message waits for Core to step others.
    pub(crate) fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }

    fn is(&self, wrong: Wrong) -> bool {
        self.wrong == Some(wrong)
    }

    fn broke(&mut self, rule: Rule, how: String) {
        self.does.push(Does::Broke(Broken::new(rule, how)));
    }

    /// Sends `answer` once its window has room.
    fn send(&mut self, answer: Answer) {
        self.waiting.push_back(answer);
    }

    fn item(&mut self, of: RequestNumber, item: Item) {
        self.send(fixtures::item(of, 1, item));
    }

    /// Puts `answer` on the pipe, unless Core has ended its request.
    fn post(&mut self, answer: Answer) {
        if !self.side.open.contains(&answer.number) {
            return;
        }
        self.side.send(&answer);
        if self.is(Wrong::Miscounts) {
            self.side.counted.count(Fate::Sent);
        }
        self.does.push(Does::Send(answer));
    }

    fn read(&mut self, message: ToPeer) {
        let before = self.side.kept.clone();
        let open = self.side.open.clone();
        if let Err(how) = self.side.read(&message) {
            self.broke(Rule::Protocol, how);
        }
        match self.wrong {
            Some(Wrong::ReleasesAll) => self.side.kept.clear(),
            Some(Wrong::ReleasesNothing) => self.side.kept = before,
            Some(Wrong::KeepsCancelled) => self.side.open.extend(&open),
            _ => {}
        }
        let held = &self.side.held;
        let kept = self.side.kept.iter();
        let leaked = kept.filter(|(id, sent)| !held.keeps(**id, **sent)).count();
        if leaked > 0 {
            self.broke(Rule::Released, format!("{leaked} ids are not released"));
        }
        match message {
            ToPeer::Ask(ask) => match ask.ask {
                Asked::Batch(batch) => self.ask(ask.number, batch),
                Asked::Serve(role) => {
                    self.runs.insert(ask.number);
                    self.does.push(Does::Begin(Job::Start(ask.number, role)));
                }
                Asked::Listen => self.listen = Some(ask.number),
            },
            ToPeer::Cancel(cancel) => {
                for (number, reason) in cancel.cancelled {
                    if reason == CancelReason::ForegroundStop && self.running.remove(&number) {
                        self.abandoned.insert(number);
                        if !open.contains(&number) {
                            self.does.push(Does::Stopped);
                        }
                    }
                    if self.runs.remove(&number) {
                        self.does.push(Does::End(number));
                    }
                }
            }
            ToPeer::Ack(_) => {}
        }
    }

    fn ask(&mut self, number: RequestNumber, batch: Batch) {
        if matches!(
            batch.steps(),
            [BatchStep {
                op: Op::Barrier(_),
                ..
            }]
        ) {
            let vitals = Vitals {
                stalled: false,
                abandoned: u32::try_from(self.abandoned.len()).unwrap_or(u32::MAX),
            };
            self.answer(number, Vec::new(), StepOutcome::Done(Done::Barrier(vitals)));
        } else {
            if let [step] = batch.steps()
                && follows_desktop(step)
                && let Op::Follow(follow) = &step.op
                && self.followed().is_none()
            {
                let number = follow.number;
                let registered = false;
                self.desktop = Some(Desktop { number, registered });
            }
            self.running.insert(number);
            self.does.push(Does::Begin(Job::Batch(number, batch)));
        }
    }

    fn answer(&mut self, number: RequestNumber, ids: Vec<Minted>, step: StepOutcome) {
        self.send(fixtures::result(number, ids, step));
    }

    fn mint(&mut self, kind: IdKind, window: u64) -> Minted {
        self.minted += 1;
        fixtures::minted(kind, self.minted, window)
    }

    fn did(&mut self, job: Job, gone: bool) {
        match job {
            Job::Batch(number, batch) => {
                self.running.remove(&number);
                self.abandoned.remove(&number);
                self.ran(number, batch, gone);
            }
            Job::Start(number, role) => {
                if self.runs.contains(&number) {
                    self.item(number, Item::Started { pid: Pid(1) });
                    self.does.push(Does::Begin(Job::Ready(number, role)));
                }
            }
            Job::Ready(number, role) => {
                if self.runs.contains(&number) {
                    self.item(number, Item::Ready);
                    self.does.push(Does::Ready(number, role));
                }
            }
            Job::Speak(utterance) => {
                let Some(listen) = self.listen else { return };
                let ends = match self.wrong {
                    Some(Wrong::LosesUtterances) => 0,
                    Some(Wrong::EndsUtterancesTwice) => 2,
                    _ => 1,
                };
                self.item(listen, Item::Mark { utterance, mark: 0 });
                for _ in 0..ends {
                    self.item(listen, Item::Ended { utterance });
                }
            }
        }
    }

    /// Answers the one step of `batch`, if Core still awaits it: a worker's
    /// answer after its batch was cancelled mints no id and opens no follow.
    fn ran(&mut self, number: RequestNumber, batch: Batch, gone: bool) {
        let [step] = batch.steps() else { return };
        if !self.side.open.contains(&number) {
            if self.is(Wrong::KeepsUnsent) {
                let unsent = Position(NonZeroU64::MAX);
                let minted = self.mint(IdKind::Node, 1);
                self.side.kept.insert(minted.id, unsent);
            }
            return;
        }
        let desktop = follows_desktop(step);
        let mut ids = Vec::new();
        let outcome = match &step.op {
            _ if gone && !desktop => StepOutcome::NotThere(Missing::Object),
            Op::Read(read) => {
                let window = 40 + 10 * (self.minted % 2);
                ids.push(self.mint(IdKind::Node, window));
                let values = read.set.iter().map(|id| PropertyAnswer {
                    id: *id,
                    value: None,
                });
                let values = PropertyValues(values.collect());
                StepOutcome::Done(Done::Read(fixtures::node_read(number, window, values)))
            }
            Op::Follow(follow) if desktop => match self.followed() {
                Some(open) if open.number != follow.number && !open.registered => {
                    self.updates.push((number, batch));
                    return;
                }
                Some(open) if open.number != follow.number => {
                    StepOutcome::Done(Done::Follow(Following::Updated))
                }
                _ => {
                    let number = follow.number;
                    let registered = true;
                    self.desktop = Some(Desktop { number, registered });
                    StepOutcome::Done(Done::Follow(Following::Opened))
                }
            },
            Op::Follow(_) => StepOutcome::Done(Done::Follow(Following::Opened)),
            _ => StepOutcome::Done(Done::Activate(None)),
        };
        if self.is(Wrong::Malformed) {
            ids.clear();
        }
        if self.is(Wrong::SaysAborted) {
            let aborted = Outcome::Ended(EndReason::Aborted(AbortedBy::Command));
            self.send(fixtures::ended(number, aborted));
            return;
        }
        if self.is(Wrong::AnswersTwice) {
            // Past its own side, which knows better.
            let none = Results {
                ids: Vec::new(),
                steps: Vec::new(),
            };
            let again = fixtures::ended(number, Outcome::Result(none));
            self.does.push(Does::Send(again));
        }
        self.answer(number, ids, outcome);
        if desktop {
            for (update, batch) in std::mem::take(&mut self.updates) {
                self.ran(update, batch, false);
            }
        }
    }

    /// The desktop's follow, unless Core has ended it.
    fn followed(&self) -> Option<Desktop> {
        self.desktop
            .filter(|desktop| self.side.open.contains(&desktop.number))
    }

    fn tell(&mut self, happened: Happened) {
        let Some(Desktop {
            number: follow,
            registered: true,
        }) = self.desktop
        else {
            return;
        };
        let tell = match happened {
            Happened::Exited(pid) => {
                self.item(follow, Item::ProcessExited { pid });
                return;
            }
            Happened::Focus => fixtures::tell(follow, EventKind::UiaFocus, 0),
            Happened::Foreground(window) => fixtures::foreground(follow, window, &[]),
        };
        let ids = vec![self.mint(IdKind::Token, 1)];
        let tell = verbatim_model::peer::Tell { ids, ..tell };
        self.item(follow, Item::Event(Box::new(tell)));
    }
}
