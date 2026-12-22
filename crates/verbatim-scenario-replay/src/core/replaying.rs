//! Core's shell's replayed half: what it reaches outside its thread, over the
//! recording ([`Outside`]).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::rc::Rc;

use verbatim_core_rewrite::{
    ChildKind, Decision, DumpAnswer, IdleAnswer, Idleness, LaunchTicket, Leaving, Path, Reply,
    Speech, ToChild,
};
use verbatim_core_shell_logic::child::child_log;
use verbatim_core_shell_logic::inbox::{LaunchedChild, Read};
use verbatim_core_shell_logic::outside::{Defect, NotOpen, Outside, Told, Unwritten};
use verbatim_core_shell_logic::serve::{Lost, Steps};
use verbatim_core_shell_logic::start::Ignored;
use verbatim_core_shell_logic::table::{Closed, Settles, Table};
use verbatim_core_shell_logic::{Composing, ExitRead};
use verbatim_model::{
    CallerUtteranceId, Earcon, HookForeground, KeySeq, Pid, TraceId, UtteranceId,
};
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, Places, ThreadNo};
use verbatim_recording::line::Kind;
use verbatim_speech::CoreCommand;
use verbatim_windows_calls::api::{
    Hands, MenuApi as _, MenuAt, MenuPosted, Missed, Replayed, Sends, ShellApi as _, TestFault,
};
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::utf16::Utf16;

use super::breaking::Breaking;
use super::finished::Finished;
use super::read_back::Line;
use super::{Spoken, Stopped, number};
use crate::judge::Lack;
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
    pub(super) children: Children,
    pub(super) hook: Hook,
    /// The view the replayed Core last gave the keyboard hook.
    pub(super) view: Option<HookForeground>,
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

/// The children Core launched, as the replay's shell holds them: the live
/// shell's table, each child by its log's name.
pub(super) type Children = Table<ToChildPipe, LogId, ()>;

/// The places of Core's messages to a child, on its log's pipe.
#[derive(Debug)]
pub(super) struct ToChildPipe(Places);

/// It never settles, so that a child stays held once its exit is taken,
/// since its log is still replayed.
impl Settles for ToChildPipe {
    fn close(&mut self) {}

    fn settled(&self) -> bool {
        false
    }
}

impl ToChildPipe {
    /// The pipe to the child whose log is `log`, the next message to it at
    /// the place `next`.
    pub(super) const fn from_next(log: LogId, next: NonZeroU32) -> Self {
        let pipe = PipeId {
            child: log,
            dir: Dir::ToChild,
        };
        Self(Places::from_next(pipe, next))
    }

    /// The child's log.
    pub(super) const fn log(&self) -> LogId {
        self.0.pipe().child
    }
}

impl Replaying {
    /// What the live shell handed Core as it started its keyboard hook, before
    /// Core's first turn: the hook is Windows', so its word is the
    /// recording's.
    pub(super) fn hook_started(&mut self, thread: ThreadNo) {
        let mut world = self.world.borrow_mut();
        world.from_start(thread);
        let _ = world.claim_send(|sent| sent == "Hooked");
    }

    /// Asks the menu's end and waits for it, as the live shell does at Core's
    /// exit, after its last step.
    pub(super) fn end_menu(&mut self) {
        // A call the recording lacks is judged where it is made.
        if let Ok(ending) = self.menu.end(&verbatim_core_shell_logic::items::EXIT_LIMIT) {
            let _ = self.menu.ended(&ending);
        }
    }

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
            None => self.wrong(format_args!(
                "Core's turn at place {place}, which its log does not number"
            )),
        }
    }

    /// The content of the hand-off whose `send` is line `number`.
    pub(super) fn hand(&self, number: u64) -> Option<String> {
        let world = self.world.borrow();
        let process = world.process();
        let place = process.place(number)?;
        let Kind::Send(verbatim_recording::line::Sent::Hand { item: json, .. }) =
            &process.lines.get(place)?.kind
        else {
            return None;
        };
        Some(json.text().to_owned())
    }

    /// Holds the child of `generation`, just launched, whose log is `log`.
    pub(super) fn launched(&mut self, generation: PeerGeneration, log: LogId) {
        let pipe = ToChildPipe::from_next(log, NonZeroU32::MIN);
        self.children.insert(generation, pipe, log);
    }

    pub(super) fn wrong(&self, what: impl std::fmt::Display) {
        self.world.borrow().wrong(what);
    }

    pub(super) fn differs(&self, what: impl std::fmt::Display) {
        self.world.borrow().differs(what);
    }

    /// Core's command to speech, made now, held against the turn's first
    /// `send` of its kind: content that differs is a departure, and one the
    /// turn holds no `send` of is lacking. Its content is written by the
    /// type the live shell posts.
    fn handed(&self, command: &CoreCommand) {
        let mut world = self.world.borrow_mut();
        let content = match command.content() {
            Ok(content) => content,
            Err(error) => return world.wrong(format_args!("a speech command: {error}")),
        };
        // A command is its variant's name, alone where it holds nothing.
        let kind = match &content {
            serde_json::Value::String(kind) => Some(kind.clone()),
            serde_json::Value::Object(map) => map.keys().next().cloned(),
            serde_json::Value::Null
            | serde_json::Value::Bool(_)
            | serde_json::Value::Number(_)
            | serde_json::Value::Array(_) => None,
        };
        let Some(kind) = kind else {
            return world.wrong(format_args!("a speech command of no kind: {content}"));
        };
        match world.claim_send(|sent| *sent == *kind || sent.get(&kind).is_some()) {
            Some(recorded) if recorded != content => world.differs(format_args!(
                "Core's hand-off to speech differs: replayed {content}, recorded {recorded}"
            )),
            Some(_) => {}
            None => world.lacks(Lack::ToSpeech(content)),
        }
    }

    /// The work under way finished: lists each open pipe it dropped.
    pub(super) fn settle(&mut self) {
        for strayed in self.finished.settle() {
            self.wrong(format_args!(
                "Core dropped a launched child's open pipe undischarged, of generation {}",
                number(strayed)
            ));
        }
    }
}

/// Core's shell's outside in the replay, for the shared bodies of its items
/// and effects (`verbatim_core_shell_logic`'s `items` and `effects`).
impl Outside for Replaying {
    type Parts = Line;
    type Miss = Missed;
    type Windows = Composing<Replayed<Turns>>;
    type Process = ObjectId;
    type Acts = Replayed<Turns>;
    type Exited = Stopped;

    fn stepped(&mut self) {
        self.breaking.step();
        self.settle();
    }

    fn published(&self) -> Option<HookForeground> {
        self.view
    }

    /// Kept for the next step alone: the replayed hook decides each key by the
    /// view the key's line holds, as the live hook read it.
    fn publish(&mut self, view: Option<HookForeground>) {
        self.view = view;
    }

    fn applying(
        &mut self,
        _: Option<TraceId>,
        apply: impl FnOnce(&mut Self) -> Result<(), Stopped>,
    ) -> Result<(), Stopped> {
        apply(self)?;
        self.settle();
        Ok(())
    }

    fn acts(&mut self) -> &mut Replayed<Turns> {
        &mut self.ready.1
    }

    fn ready_event(&self) -> Option<Utf16> {
        self.ready.0.clone()
    }

    fn windows(&mut self) -> (&mut Self::Windows, &Ignored<ObjectId>) {
        (&mut self.windows, &self.ignored)
    }

    fn show_menu(&mut self, at: MenuAt) -> Result<MenuPosted, Missed> {
        self.menu.show(&at)
    }

    fn ticket(&mut self, named: PeerGeneration) -> Result<LaunchTicket, Stopped> {
        self.tickets.remove(&named).ok_or_else(|| {
            self.wrong(format_args!(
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
                self.launched(generation, log);
            }
            None => self.wrong("Core's log names no generation"),
        }
        pid
    }

    fn exiting(&self, generation: PeerGeneration) -> Option<Pid> {
        self.children.exiting(generation)?.pid().map(Pid::from)
    }

    /// What a child leaves is its process's, for the live shell's dumps.
    fn ended(&mut self, generation: PeerGeneration, _: Pid, _: ExitRead) {
        let _ = self.children.exited(generation, |_| ());
    }

    /// Each watched run's exit comes as recorded, one whose watch could not
    /// be started told by Core's own thread.
    fn watch(&mut self, _: ProcessRun, _: &impl Hands) {
        let mut world = self.world.borrow_mut();
        let _ = world.claim_send(|sent| !sent["ProgramExited"].is_null());
    }

    fn unwatch(&mut self, _: ProcessRun) {}

    /// The child's exit comes as recorded, one that could not be waited for
    /// told by Core's own thread.
    fn close(&mut self, generation: PeerGeneration, _: &impl Hands) -> Result<(), NotOpen> {
        match self.children.close(generation, |_| Some(())) {
            Closed::Waiting | Closed::Ended => {
                let mut world = self.world.borrow_mut();
                let _ = world.claim_send(|sent| !sent["Unwaited"].is_null());
                Ok(())
            }
            Closed::NotOpen => Err(NotOpen),
        }
    }

    /// The launch's answer comes as recorded; that it was asked is held
    /// against its own line, as an end of a child and a view are.
    fn launch(&mut self, ticket: LaunchTicket, _: ChildKind) {
        self.tickets.insert(ticket.generation(), ticket);
    }

    /// Kept for the scheduler, which holds its place against the recorded
    /// `send` line's.
    fn write(
        &mut self,
        generation: PeerGeneration,
        message: ToChild,
        _: &impl Sends,
    ) -> Result<(), Unwritten> {
        let Some(ToChildPipe(places)) = self.children.writer(generation) else {
            return Err(Unwritten::NotOpen(NotOpen));
        };
        let at = places.next_place();
        self.world.borrow_mut().match_pipe_send(at);
        self.outbox.push((at, message));
        Ok(())
    }

    fn say(&mut self, id: CallerUtteranceId, key: KeySeq, speech: Speech, _: Path, _: &impl Hands) {
        let id = id.id().0;
        let content = serde_json::json!([id, speech.segments(), key.get()]);
        let said =
            |sent: &serde_json::Value| sent.pointer("/Speak/0").and_then(serde_json::Value::as_u64);
        let mut world = self.world.borrow_mut();
        // Its words are compared with the recording's at the end.
        if world.claim_send(|sent| said(sent) == Some(id)).is_none() && world.may_stop() {
            world.lacks(Lack::Said(content));
            return;
        }
        drop(world);
        self.spoken.push((self.at, Spoken::Say(id, content)));
    }

    fn stop_speech(&mut self, _: &impl Hands) {
        self.handed(&CoreCommand::cancel());
        self.spoken.push((self.at, Spoken::StopAll));
    }

    fn drop_speech(&mut self, ids: Vec<UtteranceId>, _: &impl Hands) {
        let dropped: Vec<u64> = ids.iter().map(|each| each.0).collect();
        self.handed(&CoreCommand::drop_utterances(ids));
        self.spoken.push((self.at, Spoken::DropStale(dropped)));
    }

    /// Given at once: speech is no thread of the replay's, and no step reads
    /// when an answer was given.
    fn after_speech(&mut self, answer: IdleAnswer, _: &impl Hands) {
        self.handed(&CoreCommand::after_queued(|| {}));
        answer.give();
    }

    /// A sound is no output the replay compares; one whose theme gives it
    /// words is an utterance of the speech pipeline's own.
    fn play(&mut self, _: Earcon, _: TraceId, _: &impl Hands) {
        let words = |id: u64| id >= UtteranceId::PIPELINE_FIRST.0;
        let mut world = self.world.borrow_mut();
        let _ = world.claim_send(|sent| {
            sent.pointer("/Speak/0")
                .and_then(serde_json::Value::as_u64)
                .is_some_and(words)
        });
    }

    fn exit(&mut self, _: Leaving, _: TraceId, _: &impl Hands) -> Stopped {
        Stopped::Exit
    }

    /// The child's exit comes as recorded.
    fn end_child(&mut self, _: PeerGeneration, _: EndWhy) {}

    /// The hook's keys come as recorded.
    fn stop_keys(&mut self) {}

    fn lost(&mut self, named: Lost) -> Result<Lost, Stopped> {
        Ok(named)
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

    /// A fault that ended Core is a call it never left, which stops its turn
    /// there as any other does.
    fn fault(&mut self, fault: &TestFault) -> Result<(), Stopped> {
        Ok(self.ready.1.fault(fault)?)
    }

    /// The decisions are kept; the rest is nothing the replay compares.
    fn tell(&mut self, told: Told) {
        match told {
            Told::Decided(decision) => self.decisions.push(decision),
            Told::StopAsked(_)
            | Told::ExitChosen
            | Told::WakeRefused { .. }
            | Told::Gesture(_)
            | Told::OutpostEnded(..)
            | Told::Started(_)
            | Told::Profiles(_)
            | Told::Opened(..)
            | Told::Ready
            | Told::ReadySet(..)
            | Told::MenuShown(_)
            | Told::KeysSent(_)
            | Told::KeysReleased { .. } => {}
        }
    }

    fn defect(&mut self, defect: Defect) {
        self.wrong(format_args!("a defect of Core's shell's: {defect:?}"));
    }
}
