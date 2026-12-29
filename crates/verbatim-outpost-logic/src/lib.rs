//! The rewrite's outpost: the reader of one application, as one reducer
//! (ADR 0007, "The rewrite", "Where state lives"). It answers Core's
//! batches in the order they arrive, and follows the objects Core names.
//!
//! Tier: logic. The rewrite's outpost, one application's reader as one reducer, whose parts are `verbatim-reader-rules`'s. It runs as `Outpost::step` in the outpost process's reducer thread, beside one reading worker; the process's registration thread registers a follow (`OutpostAsks::Register`), so a registration never holds up a read. Start reading at `Outpost::step` and `root::OutpostRoot`, the outpost as the shell's neutral half steps it, live and in the replay alike.
//!
//! - Core's messages are taken by state (`Stage`): before its program only `Ping`, `Handled` and `Assign`, after it only requests, cancels and held views; either refuses a message of the other state, and the executable decodes each frame by the state.
//! - A batch that waits its turn or runs is the crew's, a pass of a caret key's wait included: the outpost keeps no wait of its own.
//! - A follow has its record from when it arrives until it is withdrawn, its node is not found, or its registration fails. Only a follow being registered or registered owes an `Unregister` at its end. A worker's result, or a registration's answer, for a follow with no record is released or dropped.
//! - The outpost hears nothing of a window's end: the listener alone watches it, and Core withdraws the follow. The elements of the events it tells are released on the reading worker, which also keeps the caret's element.
//! - An event is told under its program's key, read as it is heard; one whose program had ended by then is dropped and logged.
//! - Its root's part, written only by its `Saves::saved`, which pairs the root's own quiet token with its save, holds the outpost with its program's run as its recording id and the rules for that program; the restore supplies its API. Neither the root nor the outpost has a `Serialize` of its own.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

pub mod root;

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::sync::Arc;

use verbatim_protocol::peer::window::TellWindow;
use verbatim_protocol::peer::{
    Answer, AppName, Ask, Assignment, CancelReason, EventKind, FromOutpost, HeldView, Id,
    Outcome as Ending, OutpostAsk, OutpostResult, ProcessKey, ReaderOutpostTell,
    ReaderTerminalTell, ReaderTold, ReaderUiaTell, RequestNumber, Spent, ToAssignedOutpost,
    ToUnassignedOutpost, UiaNode, Worked,
};
use verbatim_reader_rules::arena::Lent;
use verbatim_reader_rules::crew::{Retired, Slot, WorkerId};
use verbatim_reader_rules::event::{About, Heard, Object, Said};
use verbatim_reader_rules::execute::Unanswered;
use verbatim_reader_rules::platform::CallError;
use verbatim_reader_rules::reader::{Dump, Effect, Reader};
use verbatim_reader_rules::registration::Following;
use verbatim_reader_rules::role::{FollowRegistered, OutpostAsks};
use verbatim_reader_rules::run::AnswerPrograms;
use verbatim_reader_rules::run::{Opened, Run};
use verbatim_reader_rules::saved::{NotQuiet, Quiet, Scoped};
use verbatim_reader_rules::worker::{Completed, Job, OpenedFollow, Opening, Outcome, OutpostJob};
use verbatim_rule_types::WindowRules;

/// What an outpost takes besides Core's messages, which it takes by its
/// state ([`Outpost::unassigned`], [`Outpost::assigned`]).
#[derive(Debug)]
pub enum Input<E: Debug> {
    /// What a worker's job gave, and the job's figures, which its thread
    /// took around it (ADR 0011, "Logging and latency").
    Completed(WorkerId, Outcome<E, FromOutpost>, Worked),
    /// A worker's job panicked: the worker is retired
    /// (`Reader::retire`).
    Panicked(WorkerId),
    /// Whether a follow's registration was made.
    Registered(FollowRegistered),
    /// An event of a follow, with the facts of its window.
    Heard(RequestNumber, TellWindow, Heard<E>),
}

/// A request Core awaits that is more than a job.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Request {
    /// A `Barrier`, answered once no work is left.
    Barrier,
    /// A follow of this node, from when it arrives.
    Following(Id, Follow),
}

/// Where a follow stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Follow {
    /// The job that finds what it registers on runs: nothing is
    /// registered.
    Opening,
    /// The registration thread makes its registration, which a `Barrier`
    /// waits for. Its end owes an `Unregister`, which the thread takes after
    /// the registration.
    Registering,
    /// Its registration is made, so its end owes an `Unregister`: even one
    /// that failed may have registered some of its elements.
    Registered,
}

/// Whether an outpost has its program, which decides the messages it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// It has none: it is asked how it is, and given one.
    Unassigned,
    /// It has its program, whose requests it answers.
    Assigned,
}

/// A message of Core's that the outpost's state cannot take, after which
/// it ends `Malformed`.
#[derive(Debug, PartialEq, Eq)]
pub struct Untaken(pub Stage);

/// Why an outpost with no program did not take a message of Core's.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused<X> {
    /// Its state cannot take it.
    Untaken(Untaken),
    /// It is an `Assign` whose program could not be held, for this reason.
    Unheld(X),
}

/// Its program, held as `R`, from its `Assign`: what its process holds of
/// the program's run, so that the run's id names no other process, and what it
/// judges by.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Program<R> {
    /// It has none.
    Unassigned,
    /// It has its program.
    Assigned {
        /// Held for the outpost's life, for its drop; read only by its
        /// saved form, as its recording id.
        run: R,
        /// The program, which each answer knows from its start, so that no
        /// window of it has it read again.
        program: verbatim_protocol::peer::Program,
        /// The rules it judges windows by. Each run takes them as its message is
        /// stepped, so one begun before they change ends under those it began
        /// with.
        rules: Arc<WindowRules>,
    },
}

/// Holds nothing of an assigned program's run, whose name is not read: for a root with no process
/// of its own, such as a replay's.
///
/// # Errors
///
/// Never.
#[must_use = "it is a hold"]
pub const fn hold_nothing(_: &Assignment) -> Result<((), AppName), std::convert::Infallible> {
    Ok(((), AppName::NotRead))
}

/// An outpost's root, which holds its program's run as `R`, saved as its
/// recording id. It has no `Serialize` of its own: its root saves it,
/// given the root's own quiet token ([`root::OutpostRoot`]'s `Saves`).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(
    remote = "Self",
    bound(
        serialize = "E: serde::Serialize, R: serde::Serialize",
        deserialize = "E: verbatim_reader_rules::saved::Element, \
                       R: serde::de::DeserializeOwned"
    )
)]
pub struct Outpost<E: Debug, R = ()> {
    /// First, so a save or a restore outside its scope is refused before
    /// any other record is written or read.
    #[serde(with = "verbatim_reader_rules::saved::scope")]
    scoped: Scoped,
    reader: Reader<E, FromOutpost>,
    reading: Slot,
    program: Program<R>,
    /// The requests Core awaits that are more than a job, none while it is
    /// unassigned, which is asked none.
    #[serde(with = "verbatim_reader_rules::saved::pairs")]
    requests: BTreeMap<RequestNumber, Request>,
}

impl<E: Clone + Debug, R> Default for Outpost<E, R> {
    fn default() -> Self {
        let mut reader = Reader::default();
        Self {
            scoped: Scoped::default(),
            reading: reader.crew.open(),
            reader,
            program: Program::Unassigned,
            requests: BTreeMap::new(),
        }
    }
}

impl<E: Clone + Debug, R> Outpost<E, R> {
    /// What it does at its start, before any input: starts its worker.
    pub fn start(&mut self) -> Vec<Effect<E, FromOutpost>> {
        self.finish()
    }

    /// Takes an input, and says what to do.
    pub fn step(&mut self, input: Input<E>) -> Vec<Effect<E, FromOutpost>> {
        match input {
            Input::Completed(worker, outcome, figures) => {
                if let Some((_, outcome)) = self.reader.crew.completed(worker, outcome) {
                    self.completed(outcome, figures);
                }
            }
            // A follow whose opening panicked ends with its answer, `Ended`,
            // and owes no `Unregister`, as nothing was registered.
            Input::Panicked(worker) => {
                if let Some(number) = self.reader.retire(worker, Retired::Panicked) {
                    self.unfollow(number);
                }
            }
            Input::Registered(registered) => self.registered(registered),
            Input::Heard(follow, window, heard) => self.heard(follow, window, heard),
        }
        self.finish()
    }

    /// The token it is saved with, given only when no post holds a job
    /// ([`Crew::quiet`](verbatim_reader_rules::crew::Crew::quiet)).
    ///
    /// # Errors
    ///
    /// [`NotQuiet`]: a job is under way, or effects wait.
    pub fn quiet(&self) -> Result<Quiet<'_>, NotQuiet> {
        self.reader.crew.quiet()
    }

    /// Which messages it takes now.
    #[must_use]
    pub const fn stage(&self) -> Stage {
        match self.program {
            Program::Unassigned => Stage::Unassigned,
            Program::Assigned { .. } => Stage::Assigned,
        }
    }

    /// Takes a message of Core's to an outpost with no program; an
    /// `Assign` holds its program's run by `hold` first, which reads its name.
    ///
    /// # Errors
    ///
    /// It has its program, so it takes none; or `hold` could not hold the
    /// run an `Assign` names.
    pub fn unassigned<X>(
        &mut self,
        message: &ToUnassignedOutpost,
        hold: impl FnOnce(&Assignment) -> Result<(R, AppName), X>,
    ) -> Result<Vec<Effect<E, FromOutpost>>, Refused<X>> {
        if let Program::Assigned { .. } = self.program {
            return Err(Refused::Untaken(Untaken(Stage::Assigned)));
        }
        let unheld = |handled| HeldView {
            handled,
            ids: std::collections::BTreeSet::new(),
        };
        match message {
            ToUnassignedOutpost::Assign(assignment) => {
                let (run, name) = hold(assignment).map_err(Refused::Unheld)?;
                let rules = Arc::new(assignment.rules.clone());
                let program = verbatim_protocol::peer::Program {
                    key: ProcessKey::Run(assignment.program),
                    name,
                };
                self.program = Program::Assigned {
                    run,
                    program,
                    rules,
                };
            }
            &ToUnassignedOutpost::Ping {
                number, handled, ..
            } => {
                self.reader.held(&unheld(handled));
                self.pong(number);
            }
            &ToUnassignedOutpost::Handled(handled) => self.reader.held(&unheld(handled)),
            ToUnassignedOutpost::Recording(message) => {
                self.reader.effect(Effect::Recording(message.clone()));
            }
        }
        Ok(self.finish())
    }

    /// Takes a message of Core's to an outpost with its program.
    ///
    /// # Errors
    ///
    /// It has no program, so it takes none.
    pub fn assigned(
        &mut self,
        message: ToAssignedOutpost,
    ) -> Result<Vec<Effect<E, FromOutpost>>, Untaken> {
        let Program::Assigned { program, rules, .. } = &self.program else {
            return Err(Untaken(Stage::Unassigned));
        };
        let known = AnswerPrograms::seeded(program.key.pid(), Some(program.clone()));
        self.message(message, Arc::clone(rules), known);
        Ok(self.finish())
    }

    fn finish(&mut self) -> Vec<Effect<E, FromOutpost>> {
        self.go_on();
        self.reader.finish()
    }

    /// Answers how it is, at once.
    fn pong(&mut self, number: RequestNumber) {
        let outcome = Ending::Result(OutpostResult::Pong(self.reader.vitals()));
        let spent = Spent::NoWorker;
        self.reader.send(FromOutpost::Answer(Answer {
            number,
            outcome,
            spent,
        }));
    }

    /// Its state.
    #[must_use]
    pub fn dump(&self) -> Dump {
        self.reader.dump()
    }

    /// The number of the next worker it starts.
    #[must_use]
    pub const fn next_worker(&self) -> u64 {
        self.reader.crew.next_worker()
    }

    /// The workers it abandoned, whose calls had not returned: each is
    /// still to be sent its end.
    pub fn abandoned_workers(&self) -> impl Iterator<Item = WorkerId> {
        self.reader.crew.abandoned_workers()
    }

    /// Takes `message`, an answer it begins judging by `rules` and knowing the
    /// programs `known` holds.
    fn message(
        &mut self,
        message: ToAssignedOutpost,
        rules: Arc<WindowRules>,
        known: AnswerPrograms,
    ) {
        match message {
            ToAssignedOutpost::Ask(Ask {
                number,
                deadline,
                held,
                ask,
                trace,
            }) => {
                self.reader.held(&held);
                match ask {
                    OutpostAsk::Steps(batch) => {
                        let run = Run::new(number, deadline, batch.question(), trace, rules, known);
                        self.advance(run, Spent::NoWorker);
                    }
                    OutpostAsk::Follow(follow) => {
                        let follow = follow.question();
                        // Core holds the node as long as the follow lasts.
                        let following = Request::Following(follow.node.id(), Follow::Opening);
                        self.requests.insert(number, following);
                        let opening = Opening::new(number, follow, trace, known);
                        self.reader
                            .crew
                            .give(self.reading, Job::Own(OutpostJob::Open(opening)));
                    }
                    OutpostAsk::Ping => self.pong(number),
                    OutpostAsk::Barrier => {
                        self.requests.insert(number, Request::Barrier);
                    }
                }
            }
            ToAssignedOutpost::Cancel(cancel) => {
                for (number, reason) in cancel.cancelled {
                    self.cancel(number, reason);
                }
                self.reader.held(&cancel.held);
            }
            ToAssignedOutpost::HeldView(held) => self.reader.held(&held),
            // A run begun under the ones before keeps those to its end.
            ToAssignedOutpost::Rules(given) => {
                if let Program::Assigned { rules, .. } = &mut self.program {
                    *rules = Arc::new(given);
                }
            }
            ToAssignedOutpost::Recording(message) => {
                self.reader.effect(Effect::Recording(message));
            }
        }
    }

    /// Takes a batch on: gives its next steps to the worker, or answers it
    /// when no step is left. `spent` is what was spent on it so far: the
    /// worker job that ran its last part, or none.
    fn advance(&mut self, run: Run, spent: Spent) {
        if run.next().is_some() {
            self.reader.crew.give(self.reading, Job::Steps(run));
        } else {
            self.reader.answer(self.reading, run, spent);
        }
    }

    /// Registers a follow on what the worker found, or ends it with why it
    /// found nothing.
    fn opened(&mut self, opened: OpenedFollow<E>, worked: Worked) {
        let OpenedFollow {
            number,
            trace,
            opened,
        } = opened;
        let Some(Request::Following(_, follow)) = self.requests.get_mut(&number) else {
            if let Ok(Opened { elements, .. }) = opened {
                let elements = elements.into_iter().map(|followed| followed.element);
                self.reader.crew.release(self.reading, elements.collect());
            }
            return;
        };
        match opened {
            Ok(Opened { elements, group }) => {
                *follow = Follow::Registering;
                let following = Following {
                    number,
                    elements,
                    group,
                    trace,
                };
                self.reader
                    .effect(Effect::Own(OutpostAsks::Register(following)));
            }
            Err(outcome) => {
                self.requests.remove(&number);
                let why = match outcome {
                    Unanswered::Refused(_) => Ending::Refused,
                    Unanswered::NotThere(_) => Ending::NotThere,
                    // The worker logged the failure as it took it.
                    Unanswered::Failed(_) | Unanswered::Skipped => Ending::Ended,
                    // A live worker's gate is never dead, and an abandoned
                    // worker's opening is dropped by the crew.
                    Unanswered::Abandoned => {
                        let refused = "a live worker's opening of a follow was refused";
                        self.reader.effect(Effect::Defect(Some(trace), refused));
                        Ending::Ended
                    }
                };
                self.reader.end(number, why, Spent::Worker(worked));
            }
        }
    }

    /// Answers each `Barrier`, while no work is left: no registration being
    /// made, and no worker's job but a release.
    fn go_on(&mut self) {
        let mut requests = self.requests.values();
        let watched =
            requests.any(|request| matches!(request, Request::Following(_, Follow::Registering)));
        if watched || self.reader.crew.unfinished() {
            return;
        }
        let held = |_: &RequestNumber, request: &mut Request| matches!(request, Request::Barrier);
        let barriers: Vec<_> = self.requests.extract_if(.., held).collect();
        for (number, _) in barriers {
            let outcome = Ending::Result(OutpostResult::Idle);
            let spent = Spent::NoWorker;
            self.reader.send(FromOutpost::Answer(Answer {
                number,
                outcome,
                spent,
            }));
        }
    }

    fn completed(&mut self, outcome: Completed<E, FromOutpost>, worked: Worked) {
        match outcome {
            Completed::Own(opened) => self.opened(opened, worked),
            Completed::Ran(run, rules) => {
                let spent = Spent::Worker(worked);
                if let Some(run) = self.reader.goes_on(self.reading, *run, rules, spent) {
                    self.advance(run, spent);
                }
            }
            Completed::Done => {}
        }
    }

    /// A follow's registration is made, or failed, which ends the follow;
    /// one that has ended since owes its `Unregister` already.
    fn registered(&mut self, FollowRegistered { number, made }: FollowRegistered) {
        let Some(Request::Following(_, follow)) = self.requests.get_mut(&number) else {
            return;
        };
        match (*follow, made) {
            (Follow::Registering, Ok(())) => *follow = Follow::Registered,
            (
                Follow::Registering,
                Err(
                    CallError::Gone(_)
                    | CallError::Failed(_)
                    | CallError::Refused
                    | CallError::Defect
                    | CallError::Missed(_),
                ),
            ) => self.end_follow(number),
            // One answer per registration, given while it is made.
            (Follow::Opening | Follow::Registered, _) => {
                let twice = "a registration's answer for no registration";
                self.reader.effect(Effect::Defect(None, twice));
            }
        }
    }

    /// Ends a follow whose object has gone, or cannot be followed.
    fn end_follow(&mut self, number: RequestNumber) {
        self.unfollow(number);
        self.reader.end(number, Ending::Ended, Spent::NoWorker);
    }

    fn unfollow(&mut self, number: RequestNumber) {
        if let Some(Request::Following(_, follow)) = self.requests.get(&number) {
            let owed = matches!(follow, Follow::Registering | Follow::Registered);
            self.requests.remove(&number);
            if owed {
                self.reader
                    .effect(Effect::Own(OutpostAsks::Unregister(number)));
            }
        }
    }

    fn cancel(&mut self, number: RequestNumber, reason: CancelReason) {
        self.unfollow(number);
        self.reader.cancel(number, reason);
    }

    /// Tells Core an event of a follow, and that its window is hung.
    fn heard(&mut self, follow: RequestNumber, window: TellWindow, heard: Heard<E>) {
        let Heard {
            about,
            object: Object {
                element,
                runtime_id,
            },
        } = heard;
        let node = match self.requests.get(&follow) {
            Some(Request::Following(node, _)) => self.reader.ids.reference::<UiaNode>(*node),
            _ => None,
        };
        // Its program is named by the run read as it arrived.
        let program = about.program.as_ref().map(|program| program.key);
        let (Some(node), Some(program)) = (node, program) else {
            self.reader.crew.release(self.reading, vec![element]);
            let dropped = if program.is_some() {
                "an event of a follow that has ended"
            } else {
                "an event of a program that had ended"
            };
            self.reader.effect(Effect::Log(Some(about.trace), dropped));
            return;
        };
        if let Some(hang) = about.hang(program) {
            let tell = Box::new(ReaderOutpostTell::Hung(hang));
            self.reader.send(FromOutpost::Event { follow, tell });
        }
        let About {
            said,
            at,
            cached,
            trace,
            ..
        } = about;
        let event = match said {
            Said::Uia(event) => event,
            // A terminal's change is told as the node its follow follows,
            // whose screen Core reads.
            Said::Terminal => {
                self.reader.crew.release(self.reading, vec![element]);
                let tell = ReaderTerminalTell {
                    node,
                    cached,
                    window,
                    process: program,
                    at,
                    trace,
                };
                let tell = Box::new(ReaderOutpostTell::Terminal(tell));
                return self.reader.send(FromOutpost::Event { follow, tell });
            }
            Said::Focus => {
                self.reader.crew.release(self.reading, vec![element]);
                let focus = "a follow heard a focus, which only the listener hears";
                return self.reader.effect(Effect::Defect(Some(trace), focus));
            }
        };
        let caret = event.kind() == EventKind::UiaTextSelectionChanged;
        let tell = move |element| FromOutpost::Event {
            follow,
            tell: Box::new(ReaderOutpostTell::Uia(ReaderUiaTell {
                event,
                element,
                cached,
                window,
                process: program,
                at,
                trace,
            })),
        };
        let kept = self.reader.ids.kept_node(node.id());
        if let Some(kept) = kept.filter(|_| caret) {
            // Core may read the caret in the element that told it, which
            // the reading worker releases. An outpost makes no repeat test.
            let lent = Lent::of_kept(element, &kept);
            let slot = self.reading;
            let kept = self.reader.ids.keep(slot, lent, None);
            let told = |token| tell(ReaderTold::Element { token, runtime_id });
            return self.reader.send_kept(kept, told);
        }
        self.reader.crew.release(self.reading, vec![element]);
        self.reader.send(tell(ReaderTold::Followed { runtime_id }));
    }
}
