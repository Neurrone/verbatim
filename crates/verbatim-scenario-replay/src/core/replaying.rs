//! Core's shell's replayed half: what it reaches outside its thread, over the
//! recording ([`Outside`]).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_config::dialog::{ToDialog, WaitingKeep};
use verbatim_core::Exit;
use verbatim_core::{
    ChildKind, Decision, DumpAnswer, Idleness, LaunchTicket, ModulesTicket, ReloadAnswer, Reply,
    ToChild,
};
use verbatim_core_shell_logic::act::{Acted, ToAudio};
use verbatim_core_shell_logic::checkpoint::ShellFacts;
use verbatim_core_shell_logic::child::child_log;
use verbatim_core_shell_logic::effects;
use verbatim_core_shell_logic::inbox::{LaunchedChild, Read};
use verbatim_core_shell_logic::outside::{Defect, Judged, NotOpen, Outside, Told, Why};
use verbatim_core_shell_logic::recording::{Recording, RecordingAct};
use verbatim_core_shell_logic::serve::{Lost, Steps};
use verbatim_core_shell_logic::start::Ignored;
use verbatim_core_shell_logic::table::{Closed, Settles, Table};
use verbatim_core_shell_logic::{Composing, ExitRead};
use verbatim_input::{TableGeneration, ToHook};
use verbatim_model::{HookForeground, Pid, TraceId};
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};
use verbatim_protocol::speech::SpeechAsk;
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, Places, ThreadNo};
use verbatim_recording::line::{Kind, Sent};
use verbatim_speech::reducer::{FromCore, Say, ToSpeech};
use verbatim_speech::{EventSound, Renderer};
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{
    Hands, MenuApi as _, MenuAt, MenuPosted, Missed, Replayed, Sends, ShellApi as _, TestFault,
};
use verbatim_windows_calls::json::Body;
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::utf16::Utf16;

use super::breaking::Breaking;
use super::finished::Finished;
use super::read_back::Line;
use super::{Spoken, Stopped, number};
use crate::keys::Hook;
use crate::tables;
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
    /// The ticket of the read of the modules that Core asked for and that no
    /// item has answered yet.
    pub(super) modules_ticket: Option<ModulesTicket>,
    pub(super) children: Children,
    pub(super) hook: Hook,
    /// The view the replayed Core last gave the keyboard hook.
    pub(super) view: Option<HookForeground>,
    /// The generation of the table it last gave it.
    pub(super) table: TableGeneration,
    /// The number of the line the turn under way began at.
    pub(super) at: u64,
    /// The facts a root part keeps whole: whether Core records, the processes it
    /// ignores and what its words and sounds are rendered with, as its main thread held and read them,
    /// or as the part a replay starts at has them.
    pub(super) facts: ShellFacts<ObjectId, (), ()>,
    /// The harness's ready event, which Core sets at readiness, and its
    /// shell's acts, its keys sent among them, each checked against Core's
    /// log where the shell makes it.
    pub(super) ready: (Option<Utf16>, Replayed<Turns>),
    /// The messages Core wrote to its children, each at its place, for
    /// the scheduler to deliver.
    pub(super) outbox: Vec<(PipePlace, ToChild)>,
    /// What Core gave speech, each by the number of its `send`'s line, for the
    /// scheduler to give speech's thread at its `take`.
    pub(super) to_speech: Vec<(NonZeroU64, ToSpeech)>,
    /// What Core said, played and asked of speech, in order, each with the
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
    /// Asks the menu's end, reports Core's exit as `asked` and waits for the
    /// end, as the live shell does after Core's last step.
    pub(super) fn end_menu(&mut self, asked: Exit, by: &impl Hands) {
        // A call the recording lacks is judged where it is made.
        let ending = self.menu.end(&verbatim_core_shell_logic::items::EXIT_LIMIT);
        effects::farewell(self, asked, by);
        if let Ok(ending) = ending {
            let _ = self.menu.ended(&ending);
        }
    }

    /// The kind of its thread's line at `place`, which opens a span or is a key's
    /// record.
    pub(super) fn line(&self, place: usize) -> Option<Kind> {
        let world = self.world.borrow();
        world.opener(place).map(|(_, kind)| kind.clone())
    }

    /// Enters `thread`'s turn that its line at `place` begins, and holds
    /// that line's number for what the turn says and answers; whether it did.
    pub(super) fn begin(&mut self, thread: ThreadNo, place: usize) -> bool {
        let entered = self.world.borrow_mut().enter(thread, place);
        let number = self.world.borrow().opener(place).map(|(number, _)| number);
        match number {
            Some(number) => self.at = number,
            None => self.wrong(format_args!(
                "Core's turn at place {place}, which its log does not number"
            )),
        }
        entered
    }

    /// The content of the hand-off whose `send` is line `number`.
    pub(super) fn hand(&self, number: NonZeroU64) -> Option<String> {
        let world = self.world.borrow();
        let (_, kind) = world.numbered(number)?;
        crate::recording::hand_of(kind).map(str::to_owned)
    }

    /// The place of the line numbered `number`, whose hand-off or message Core
    /// takes now, and which is nothing that the replayed speech told it. One that
    /// speech's replayed thread was to tell is listed.
    pub(super) fn sent(&self, number: NonZeroU64) -> Option<usize> {
        let mut world = self.world.borrow_mut();
        let (place, kind) = world.numbered(number)?;
        let told =
            matches!(kind, Kind::Send(Sent::Hand { route, .. }) if *route == Route::SpeechToCore);
        if told {
            world.not_given(place);
        }
        Some(place)
    }

    /// Holds the child of `generation`, just launched, whose log is `log`.
    pub(super) fn launched(&mut self, generation: PeerGeneration, log: LogId) {
        let pipe = ToChildPipe::from_next(log, NonZeroU32::MIN);
        self.children.insert(generation, pipe, log);
    }

    pub(super) fn wrong(&self, what: impl std::fmt::Display) {
        self.world.borrow().wrong(what);
    }

    /// What Core asks of speech, made now, held against its thread's next line.
    /// Its content is written by the type the live shell posts.
    fn asks(&mut self, ask: SpeechAsk) {
        self.spoken.push((self.at, Spoken::Asked(ask.clone())));
        let command = ToSpeech::Core(FromCore::Asked(ask));
        match serde_json::to_value(&command) {
            Ok(content) => {
                let mut world = self.world.borrow_mut();
                let sent = world.match_send(Route::ToSpeech, &content.to_string());
                self.to_speech.extend(sent.map(|sent| (sent, command)));
            }
            Err(error) => self.wrong(format_args!("a speech command: {error}")),
        }
    }

    /// The utterance `said`, handed to speech, held against its line: its words,
    /// its voice, its sounds, and what its latency is measured from.
    fn says(&mut self, said: Box<Say>) {
        let id = said.handed.id().0;
        let said = ToSpeech::Core(FromCore::Say(said));
        match serde_json::to_value(&said) {
            Ok(content) => {
                let sent = self.world.borrow_mut().says(id, &content);
                if let Some(sent) = sent {
                    self.to_speech.push((sent, said));
                    self.spoken.push((self.at, Spoken::Say(id, content)));
                }
            }
            Err(error) => self.wrong(format_args!("an utterance: {error}")),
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
    type Copying = ();
    type Judged = Judged;
    type Exited = Stopped;

    fn stepped(&mut self) -> Judged {
        self.breaking.step();
        self.settle();
        Judged::Here
    }

    fn published(&self) -> Option<HookForeground> {
        self.view
    }

    fn table_generation(&self) -> TableGeneration {
        self.table
    }

    /// A view is kept for the next step alone: the replayed hook decides each key
    /// by the view the key's line holds, as the live hook read it. A table is kept
    /// for the keys whose lines name it. The hook's keys come as recorded.
    fn hook(&mut self, told: ToHook, line: Acted) -> Judged {
        match told {
            ToHook::HookView(view) => self.view = view,
            ToHook::HookTable(table) => {
                self.table = table.generation;
                if let Hook::Decided(keys) = &mut self.hook {
                    let world = self.world.borrow();
                    let recorded = tables::recorded(world.process(), table.generation);
                    keys.publish(table, recorded.unwrap_or_default());
                }
            }
            ToHook::StopKeys => {}
        }
        Judged::ByItsLine(line)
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
        (&mut self.windows, &self.facts.ignored)
    }

    fn show_menu(&mut self, at: MenuAt) -> Result<MenuPosted, Missed> {
        self.menu.show(&at)
    }

    fn tell_dialog(&mut self, told: Box<ToDialog>) -> Result<MenuPosted, Missed> {
        self.menu.tell(&told)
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
    ) -> (Pid, Option<Utf16>) {
        let LaunchedChild {
            pid,
            kind,
            recording,
        } = launched;
        match self.log.generation() {
            Some(core) => {
                let log = child_log(core, kind, pid, generation);
                self.launched(generation, log);
            }
            None => self.wrong("Core's log names no generation"),
        }
        (pid, recording)
    }

    fn exiting(&self, generation: PeerGeneration) -> Option<Pid> {
        self.children.exiting(generation)?.pid().map(Pid::from)
    }

    /// What a child leaves is its process's, for the live shell's dumps.
    fn ended(&mut self, generation: PeerGeneration, _: Pid, _: ExitRead) -> Judged {
        let _ = self.children.exited(generation, |_| ());
        Judged::Not(Why::LetsGo)
    }

    /// Each watched run's exit comes as recorded, one whose watch could not
    /// be started told by Core's own thread.
    fn watch(&mut self, _: ProcessRun, line: Acted, _: &impl Hands) -> Judged {
        Judged::ByItsLine(line)
    }

    fn unwatch(&mut self, _: ProcessRun, line: Acted) -> Judged {
        Judged::ByItsLine(line)
    }

    /// The child's exit comes as recorded, one that could not be waited for
    /// told by Core's own thread: a miss where the pipe was not closed first.
    fn close(
        &mut self,
        generation: PeerGeneration,
        line: Acted,
        _: &impl Hands,
    ) -> Result<Judged, NotOpen> {
        match self.children.close(generation, |_| Some(())) {
            Closed::Waiting | Closed::Ended => Ok(Judged::ByItsLine(line)),
            Closed::NotOpen => Err(NotOpen),
        }
    }

    /// The launch's answer comes as recorded; that it was asked is held
    /// against its own line, as an end of a child and a view are.
    fn launch(&mut self, ticket: LaunchTicket, _: ChildKind, line: Acted) -> Judged {
        self.tickets.insert(ticket.generation(), ticket);
        Judged::ByItsLine(line)
    }

    /// The thread that reads them is not replayed: what it read comes as
    /// recorded.
    fn read_modules(&mut self, ticket: ModulesTicket, line: Acted) -> Judged {
        self.modules_ticket = Some(ticket);
        Judged::ByItsLine(line)
    }

    fn modules_ticket(&mut self, (): ()) -> Result<ModulesTicket, Stopped> {
        self.modules_ticket.take().ok_or_else(|| {
            self.wrong("the modules read again, which Core never asked");
            Stopped::Unread
        })
    }

    /// Kept for the scheduler, which holds its place against the recorded
    /// `send` line's.
    fn write(
        &mut self,
        generation: PeerGeneration,
        message: ToChild,
        _: &Body,
        _: &impl Sends,
    ) -> Result<Judged, NotOpen> {
        let Some(ToChildPipe(places)) = self.children.writer(generation) else {
            return Err(NotOpen);
        };
        let at = places.next_place();
        self.world.borrow_mut().sends(at);
        self.outbox.push((at, message));
        Ok(Judged::Here)
    }

    fn renderer(&mut self) -> &mut Renderer {
        &mut self.facts.renderer
    }

    /// Each is held whole against its line.
    fn speech(&mut self, told: FromCore, _: &impl Hands) -> Judged {
        match told {
            FromCore::Say(said) => self.says(said),
            FromCore::Asked(ask) => self.asks(ask),
        }
        Judged::Here
    }

    /// Its settings and the change it is for are held against its line; the saver, which touches the disk, is not
    /// replayed.
    fn save(
        &mut self,
        _: verbatim_config::Settings,
        _: Option<WaitingKeep>,
        line: Acted,
    ) -> Judged {
        Judged::ByItsLine(line)
    }

    /// Its event's own line is held where it is made, just before this, and the sound
    /// with those recorded, at the end, as an utterance is: only where that line was
    /// the recording's, since what the replay does past a live panic, or past the log's
    /// end, is a note.
    fn play(&mut self, sound: EventSound) -> Judged {
        if !self.world.borrow_mut().goes_on() {
            return Judged::Here;
        }
        match serde_json::to_value(&sound) {
            Ok(sound) => self.spoken.push((self.at, Spoken::Sound(sound))),
            Err(error) => self.wrong(format_args!("a sound: {error}")),
        }
        Judged::Here
    }

    /// The audio thread is not replayed: what it answers comes as recorded.
    fn audio(&mut self, _: ToAudio, line: Acted) -> Judged {
        Judged::ByItsLine(line)
    }

    /// The child's exit comes as recorded.
    fn end_child(&mut self, _: PeerGeneration, _: EndWhy, line: Acted) -> Judged {
        Judged::ByItsLine(line)
    }

    fn lost(&mut self, named: Lost) -> Result<Lost, Stopped> {
        Ok(named)
    }

    fn read(&mut self, _: Read<()>, _: &impl Steps) -> Judged {
        Judged::Not(Why::AnswersAClient)
    }

    fn idle(&mut self, (): ()) -> Reply<Idleness> {
        Reply::new(self.finished.answer())
    }

    fn tree(&mut self, (): ()) -> Reply<DumpAnswer> {
        Reply::new(self.finished.answer())
    }

    fn reload(&mut self, (): ()) -> Reply<ReloadAnswer> {
        Reply::new(self.finished.answer())
    }

    fn menu_told(&mut self, (): (), _: MenuPosted) -> Judged {
        Judged::Not(Why::AnswersAClient)
    }

    /// The live shell's dump thread's work.
    fn dump(&mut self, (): ()) -> Judged {
        Judged::Not(Why::AnswersAClient)
    }

    fn recording(&mut self) -> &mut Recording<(), ()> {
        &mut self.facts.recording
    }

    fn open_readers(&self) -> Vec<PeerGeneration> {
        self.children.open()
    }

    /// A replayed Core copies nothing, and the item its start posted comes as
    /// recorded.
    fn begin_copying(&mut self, _: &Utf16, _: &impl Hands) -> ((), Judged) {
        ((), Judged::Not(Why::MakesTheRecording))
    }

    /// The guardian's answer and the rests' end come as recorded.
    fn record(&mut self, act: RecordingAct<(), ()>) -> Judged {
        Judged::Not(match act {
            RecordingAct::AskGuardian { .. }
            | RecordingAct::RecordSound { .. }
            | RecordingAct::SaveRests { .. } => Why::MakesTheRecording,
            RecordingAct::Told { .. } => Why::AnswersAClient,
        })
    }

    /// A fault that ended Core is a call it never left, which stops its turn
    /// there as any other does.
    fn fault(&mut self, fault: &TestFault) -> Result<(), Stopped> {
        Ok(self.ready.1.fault(fault)?)
    }

    /// The decisions are kept, for a reader of the replayed Core. A defect the
    /// reducer found in itself is a miss, whether or not the recorded one found it
    /// too, as one of a reader's root is; nothing else told is compared.
    fn tell(&mut self, told: Told) -> Judged {
        match told {
            Told::Decided(decision) => {
                let found = if let Decision::Defect(defect) = &decision {
                    defect.found_by_core().then_some(*defect)
                } else {
                    None
                };
                self.decisions.push(decision);
                if let Some(defect) = found {
                    let world = self.world.borrow();
                    world.wrong_here(format_args!("a defect of Core's: {defect:?}"));
                    return Judged::Here;
                }
            }
            Told::StopAsked(_)
            | Told::ExitChosen
            | Told::WakeRefused { .. }
            | Told::Gesture(_)
            | Told::OutpostEnded(..)
            | Told::Started(_)
            | Told::Opened(..)
            | Told::Ready
            | Told::ReadySet(..)
            | Told::MenuShown(_)
            | Told::DialogTold(_)
            | Told::KeysSent(_)
            | Told::KeysReleased { .. } => {}
        }
        Judged::Not(Why::Logs)
    }

    fn defect(&mut self, defect: Defect) -> Judged {
        self.wrong(format_args!("a defect of Core's shell's: {defect:?}"));
        Judged::Here
    }
}
