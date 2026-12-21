//! Core's shell's replayed half: what it reaches outside its thread, over the
//! recording ([`Outside`]), and its effects.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::rc::Rc;

use verbatim_core_rewrite::{
    Decision, DumpAnswer, Effect, Idleness, Input, LaunchTicket, Reply, ToChild,
};
use verbatim_core_shell_logic::child::child_log;
use verbatim_core_shell_logic::inbox::{LaunchedChild, Read, UnreadThread};
use verbatim_core_shell_logic::outside::{Defect, Outside, Told};
use verbatim_core_shell_logic::serve::{Lost, Shell, Steps, Taken};
use verbatim_core_shell_logic::start::Ignored;
use verbatim_core_shell_logic::{Composing, ExitRead, Windows as _, items};
use verbatim_model::{HookForeground, Pid};
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, Time};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, Places, ThreadNo};
use verbatim_recording::line::Kind;
use verbatim_windows_calls::api::{
    Call, Hands, MenuApi as _, MenuAt, MenuPosted, Missed, Replayed, Sends, ShellApi as _,
    ShellCall, TestFault,
};
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::utf16::Utf16;

use super::breaking::Breaking;
use super::finished::Finished;
use super::read_back::{Line, Waking};
use super::{Spoken, Stopped, number};
use crate::keys::Hook;
use crate::world::{Turns, World};

/// Core's shell in the replay: what it applies, read back from the
/// recording.
#[derive(Debug)]
pub(super) struct Replaying {
    pub(super) log: LogId,
    pub(super) world: Rc<RefCell<World>>,
    pub(super) windows: Composing<Replayed<Turns>>,
    /// The GUI's menu, each post checked against Core's log where the
    /// shell makes it and answered from it.
    pub(super) menu: Replayed<Turns>,
    pub(super) tickets: BTreeMap<PeerGeneration, LaunchTicket>,
    pub(super) children: BTreeMap<PeerGeneration, Child>,
    pub(super) hook: Hook,
    /// The readers' logs the replay runs, each with the place of its first
    /// message to Core the replayed reader writes again: those after its
    /// root part, or all from its start.
    pub(super) senders: BTreeMap<LogId, NonZeroU32>,
    /// The number of the line the turn under way began at.
    pub(super) at: u64,
    /// The processes Core ignores, which it never opens, held from the
    /// recording as its main thread held them.
    pub(super) ignored: Ignored<ObjectId>,
    /// The harness's ready event, which Core sets at readiness, and its
    /// shell's acts, its keys sent among them, each checked against Core's
    /// log where the shell makes it.
    pub(super) ready: (Option<Utf16>, Replayed<Turns>),
    /// The messages Core wrote to its children, each at its place, for
    /// the scheduler to deliver.
    pub(super) outbox: Vec<(PipePlace, ToChild)>,
    /// What Core said, stopped and dropped, in order, each with the
    /// number of the line its turn began at.
    pub(super) spoken: Vec<(u64, Spoken)>,
    /// What Core's decisions log said, in order.
    pub(super) decisions: Vec<Decision>,
    /// The answers Core gave the control plane, and the open pipes it
    /// dropped, each its own once the work that did it finished.
    pub(super) finished: Finished,
    /// Core broken on purpose ([`crate::Options::drop_pipes_at`]).
    pub(super) breaking: Breaking,
}

/// A child Core launched, as the replay's shell holds it: it stays once its
/// exit is taken, since its log is still replayed.
#[derive(Debug)]
pub(super) struct Child {
    /// The places of Core's messages to it, on its log's pipe.
    places: Places,
    /// Whether Core closed its pipe, after which Core reads none of its
    /// messages.
    pub(super) closed: bool,
}

impl Child {
    /// The child whose log is `log`, just launched.
    pub(super) const fn new(log: LogId) -> Self {
        Self::restored(log, NonZeroU32::MIN, false)
    }

    /// The child whose log is `log`, the next message to it at the place
    /// `next`.
    pub(super) const fn restored(log: LogId, next: NonZeroU32, closed: bool) -> Self {
        let pipe = PipeId {
            child: log,
            dir: Dir::ToChild,
        };
        Self {
            places: Places::from_next(pipe, next),
            closed,
        }
    }

    /// Its log.
    pub(super) const fn log(&self) -> LogId {
        self.places.pipe().child
    }
}

impl Replaying {
    /// The kind of its thread's line at `place`.
    pub(super) fn line(&self, place: usize) -> Option<Kind> {
        self.world
            .borrow()
            .process()
            .lines
            .get(place)
            .map(|line| line.kind.clone())
    }

    /// Enters `thread`'s turn that its line at `place` begins, and holds
    /// that line's number for what the turn says and answers.
    pub(super) fn begin(&mut self, thread: ThreadNo, place: usize) {
        self.world.borrow_mut().enter(thread, place);
        let number = self.world.borrow().process().numbers.get(place).copied();
        match number {
            Some(number) => self.at = number,
            None => self.miss(format_args!(
                "Core's turn at place {place}, which its log does not number"
            )),
        }
    }

    /// The content of the hand-off whose `send` is line `number`.
    pub(super) fn hand(&self, number: u64) -> Option<String> {
        let world = self.world.borrow();
        let process = world.process();
        let place = process.place(number)?;
        let Kind::Send(verbatim_recording::line::Sent::Hand(json)) =
            &process.lines.get(place)?.kind
        else {
            return None;
        };
        Some(json.text().to_owned())
    }

    /// Writes `message` to the child of `generation`, at its next place.
    pub(super) fn write(&mut self, generation: PeerGeneration, message: ToChild) {
        let Some(child) = self.children.get_mut(&generation) else {
            self.miss(format_args!(
                "a message to {generation:?}, which never launched"
            ));
            return;
        };
        self.outbox.push((child.places.next_place(), message));
    }

    pub(super) fn miss(&self, what: impl std::fmt::Display) {
        self.world.borrow().miss(what);
    }

    pub(super) fn departure(&self, what: impl std::fmt::Display) {
        self.world.borrow().departure(what);
    }

    /// The work under way finished: lists each open pipe it dropped.
    pub(super) fn settle(&mut self) {
        for strayed in self.finished.settle() {
            self.miss(format_args!(
                "Core dropped a launched child's open pipe undischarged, of generation {}",
                number(strayed)
            ));
        }
    }

    /// Applies `effect`, whose step was made at `now`.
    fn effect(
        &mut self,
        effect: Effect,
        now: Time,
        inline: &mut Vec<Input>,
    ) -> Result<(), Stopped> {
        match effect {
            Effect::Send(sending) => {
                let (generation, message, window) = sending.into_parts();
                if let (Some(number), Some(window)) = (message.asks(), window)
                    && self.windows.hung(window).map_err(Stopped::Missed)?
                {
                    inline.push(Input::RefusedHung(number));
                    return Ok(());
                }
                self.write(generation, message);
            }
            // The child's exit comes as recorded.
            Effect::ClosePipe(open) => {
                let generation = open.close();
                if let Some(child) = self.children.get_mut(&generation) {
                    child.closed = true;
                }
            }
            Effect::Launch(ticket, _) => {
                self.tickets.insert(ticket.generation(), ticket);
            }
            Effect::Open(generation, run) => {
                let opened = self.ignored.open_run(&mut self.windows, run);
                inline.push(opened.map_err(Stopped::Missed)?.input(generation, run));
            }
            Effect::Check(windows) => {
                let checked = verbatim_core_shell_logic::check(&mut self.windows, windows);
                inline.push(checked.map_err(Stopped::Missed)?);
            }
            Effect::Work(work) => {
                let ignored = |pid| self.ignored.contains(pid);
                let worked =
                    verbatim_core_shell_logic::work(&mut self.windows, &ignored, work, |_| {});
                inline.push(Input::Worked(worked.map_err(Stopped::Missed)?));
            }
            Effect::Say(utterance, key, speech, unsaid) => {
                let _ = unsaid.said(now);
                let content = serde_json::json!([utterance.id().0, speech.segments(), key.get()]);
                let said = Spoken::Say(utterance.id().0, content);
                self.spoken.push((self.at, said));
            }
            Effect::StopAllSpeech => self.spoken.push((self.at, Spoken::StopAll)),
            Effect::DropStaleSpeech(utterances) => {
                let dropped = utterances.iter().map(|each| each.0).collect();
                self.spoken.push((self.at, Spoken::DropStale(dropped)));
            }
            Effect::Answer(answer) => answer.give(),
            Effect::AnswerAfterSpeech(answer) => answer.give(),
            Effect::Exit(..) => return Err(Stopped::Exit),
            Effect::Log(_, decision) => self.decisions.push(decision),
            // As the shell sends them; a miss is the world's to list.
            Effect::SendKeys(keys) => {
                let _ = self.ready.1.send_keys(&keys);
            }
            Effect::ReleaseAtExit(strokes) => {
                let _ = self.ready.1.release_at_exit(&strokes);
            }
            Effect::Press(_) => self.miss("Core pressed a chord, which no command does yet"),
            // A sound, a gesture's line and an entry's start are no output the
            // replay compares, and a watched program's exit comes as recorded, as a child's
            // does.
            Effect::Play(..)
            | Effect::Gesture(..)
            | Effect::Started(_)
            | Effect::Watch(_)
            | Effect::EndChild(..)
            | Effect::Profiles(_)
            | Effect::AbandonWork(_)
            | Effect::OutpostEnded(..) => {}
            // As the shell sets it; a miss is the world's to list.
            Effect::Ready => {
                let (name, acts) = &mut self.ready;
                if let Some(name) = name {
                    let _ = acts.ready(name);
                }
            }
            // As the shell pops it; a miss is the world's to list, and the
            // answer only the shell's log.
            Effect::ShowMenu => {
                let _ = self.menu.show(&MenuAt::CentreOfDesktop);
            }
        }
        Ok(())
    }
}

/// Core's shell's outside in the replay, for the shared body of its items
/// (`verbatim_core_shell_logic::items`).
impl Outside for Replaying {
    type Parts = Line;
    type Miss = Missed;
    type Windows = Composing<Replayed<Turns>>;
    type Process = ObjectId;
    type Exited = Stopped;

    fn windows(&mut self) -> (&mut Self::Windows, &Ignored<ObjectId>) {
        (&mut self.windows, &self.ignored)
    }

    fn show_menu(&mut self, at: MenuAt) -> Result<MenuPosted, Missed> {
        self.menu.show(&at)
    }

    fn ticket(&mut self, named: PeerGeneration) -> Result<LaunchTicket, Stopped> {
        self.tickets.remove(&named).ok_or_else(|| {
            self.miss(format_args!(
                "a launch of generation {}, which Core never asked",
                number(named)
            ));
            Stopped::Unread
        })
    }

    fn stray(&self) -> impl Fn(PeerGeneration) + Send + Sync + 'static {
        self.finished.stray()
    }

    fn adopt(
        &mut self,
        generation: PeerGeneration,
        launched: LaunchedChild,
        _: &impl Hands,
    ) -> Pid {
        let LaunchedChild { pid, kind } = launched;
        match self.log.generation() {
            Some(core) => {
                let log = child_log(core, kind, pid, generation);
                self.children.insert(generation, Child::new(log));
            }
            None => self.miss("Core's log names no generation"),
        }
        pid
    }

    fn exiting(&self, generation: PeerGeneration) -> Option<Pid> {
        self.children.get(&generation)?.log().pid().map(Pid::from)
    }

    /// What a child leaves is its process's, for the live shell's dumps.
    fn ended(&mut self, _: PeerGeneration, _: Pid, _: ExitRead) {}

    /// Each watched run's exit comes as recorded.
    fn unwatch(&mut self, _: ProcessRun) {}

    /// The child's exit comes as recorded.
    fn close(&mut self, generation: PeerGeneration, _: &impl Hands) {
        if let Some(child) = self.children.get_mut(&generation) {
            child.closed = true;
        }
    }

    /// The child's exit comes as recorded.
    fn end_child(&mut self, _: PeerGeneration, _: EndWhy) {}

    /// The hook's keys come as recorded.
    fn stop_keys(&mut self) {}

    /// Core's end at another thread's loss, which the replay does not
    /// follow yet (`docs/design/replay-by-types.md`, "How each last turn
    /// ended").
    fn lost(&mut self, _: UnreadThread) -> Result<Lost, Stopped> {
        self.miss("Core's end as another of its threads was lost, which is not replayed");
        Err(Stopped::Unread)
    }

    /// The control plane's answer, which nothing compares.
    fn read(&mut self, _: Read<()>, _: &impl Steps) {}

    fn idle(&mut self, (): ()) -> Reply<Idleness> {
        Reply::new(self.finished.answer())
    }

    fn tree(&mut self, (): ()) -> Reply<DumpAnswer> {
        Reply::new(self.finished.answer())
    }

    /// The control plane's answer, which nothing compares.
    fn menu_told(&mut self, (): (), _: MenuPosted) {}

    /// The live shell's dump thread's work.
    fn dump(&mut self, (): ()) {}

    /// A fault whose recorded call has no answer ended Core.
    fn fault(&mut self, fault: &TestFault) -> Result<(), Stopped> {
        let call = Call::Shell(ShellCall::Fault { fault: *fault });
        if self.world.borrow_mut().never_returned(&call) {
            return Err(Stopped::Faulted);
        }
        Ok(self.ready.1.fault(fault)?)
    }

    /// Nothing the replay compares.
    fn tell(&mut self, told: Told) {
        match told {
            Told::StopAsked(_) | Told::ExitChosen | Told::WakeRefused { .. } => {}
        }
    }

    fn defect(&mut self, defect: Defect) {
        self.miss(format_args!("a defect of Core's shell's: {defect:?}"));
    }
}

/// Core's shell's replayed half: its clock and its effects over the
/// recording, and what each `take` of its thread gives the reducer.
impl Shell for Replaying {
    type Woken = Waking;
    /// The replay's end of Core's run.
    type Exited = Stopped;

    /// The hook's key records carry the view each key was decided by, so
    /// the replay publishes none; it follows each step, which finished.
    fn publish(&mut self, _: Option<HookForeground>) {
        self.breaking.step();
        self.settle();
    }

    fn apply(
        &mut self,
        effect: Effect,
        now: Time,
        _: &impl Sends,
        inline: &mut Vec<Input>,
    ) -> Result<(), Stopped> {
        self.effect(effect, now, inline)?;
        self.settle();
        Ok(())
    }

    fn take<D: Steps>(
        &mut self,
        woken: Waking,
        reducer: &D,
        by: &impl Hands,
    ) -> Result<Taken, Stopped> {
        items::take(self, woken, reducer, by)
    }
}
