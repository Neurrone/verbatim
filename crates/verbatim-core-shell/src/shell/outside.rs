//! The live shell's outside: Windows, the children, the devices and the
//! control plane, as the shared bodies of Core's items and effects
//! (`verbatim_core_shell_logic`'s `items` and `effects`) reach them.

use std::convert::Infallible;

use verbatim_control::plane::{Broadcast, Responder};
use verbatim_core_rewrite::Exit;
use verbatim_core_rewrite::{ChildKind, DumpAnswer, Idleness, LaunchTicket, Reply, ToChild};
use verbatim_core_shell_logic::act::Acted;
use verbatim_core_shell_logic::inbox::{Read, Stop};
use verbatim_core_shell_logic::outside::{Defect, NotOpen, Outside, Told};
use verbatim_core_shell_logic::recording::Answered;
use verbatim_core_shell_logic::start::Ignored;
use verbatim_core_shell_logic::{ExitRead, RunOpened};
use verbatim_input::{HookTable, TableGeneration};
use verbatim_live::core_shell::door::launch::Kept;
use verbatim_log::{Category, SpanKind};
use verbatim_model::synth::Wanted;
use verbatim_model::{HookForeground, Pid, TraceId, UtteranceId};
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::recording::ToGuardian;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, RequestNumber};
use verbatim_speech::reducer::{Say, ToSpeech};
use verbatim_speech::{EventSound, Renderer};
use verbatim_windows_calls::api::{
    Hands, MenuAt, MenuPosted, ProcessObjects, Recorded, Sends, ShellApi as _, Signalled, TestFault,
};
use verbatim_windows_calls::json::Body;
use verbatim_windows_calls::utf16::Utf16;

use super::recording::{OwnCopying, Records};
use super::to_core::{Item, Live};
use super::{CoreShell, Devices, sending};
use crate::harness::Acts;
use crate::launch::Resources;
use crate::windows::Windows;
use crate::{Lost, Steps};

impl<W: Windows<Miss = Infallible>, D: Devices> Outside for CoreShell<W, D> {
    type Parts = Live;
    type Miss = Infallible;
    type Windows = W;
    type Process = <Recorded<verbatim_live::System> as ProcessObjects>::Process;
    type Acts = Acts;
    type Copying = Option<OwnCopying>;
    type Judged = ();
    type Exited = Exit;

    fn stepped(&mut self) {}

    fn published(&self) -> Option<HookForeground> {
        self.devices.published()
    }

    fn publish(&mut self, view: Option<HookForeground>, _: Acted) {
        self.devices.publish(view);
    }

    fn table_generation(&self) -> TableGeneration {
        self.devices.table_generation()
    }

    fn publish_table(&mut self, table: HookTable, _: Acted) {
        self.devices.publish_table(table);
    }

    /// Each effect of a trace's is made under it, so that every line its
    /// making writes shows it, and the turn's overrun names it.
    fn applying(
        &mut self,
        trace: Option<TraceId>,
        apply: impl FnOnce(&mut Self) -> Result<(), Exit>,
    ) -> Result<(), Exit> {
        self.watched.traced(trace);
        verbatim_log::under(SpanKind::Effect, trace, || apply(self))
    }

    fn windows(&mut self) -> (&mut W, &Ignored<Self::Process>) {
        (&mut self.windows, &self.ignored)
    }

    fn acts(&mut self) -> &mut Acts {
        &mut self.acts
    }

    fn ready_event(&self) -> Option<Utf16> {
        self.ready.name()
    }

    fn show_menu(&mut self, at: MenuAt) -> Result<MenuPosted, Infallible> {
        Ok(self.devices.show_menu(at))
    }

    fn ticket(&mut self, named: LaunchTicket) -> Result<LaunchTicket, Exit> {
        Ok(named)
    }

    fn stray(&self) -> impl Fn(PeerGeneration) + Send + Sync + 'static {
        let inbox = self.inbox.outside();
        move |generation| {
            verbatim_log::defect!(
                Category::Processes,
                ?generation,
                "a launched child's open pipe was dropped undischarged; the child is ended"
            );
            inbox.send(Item::Strayed(generation));
        }
    }

    fn adopt(
        &mut self,
        generation: PeerGeneration,
        launched: Resources,
        by: &impl Hands,
    ) -> (Pid, Option<Utf16>) {
        self.hold(generation, launched, by)
    }

    fn exiting(&self, generation: PeerGeneration) -> Option<Pid> {
        self.table.exiting(generation).map(|child| child.pid)
    }

    fn ended(&mut self, generation: PeerGeneration, pid: Pid, read: ExitRead) {
        self.let_go(generation, pid, read);
    }

    fn watch(&mut self, run: ProcessRun, _: Acted, by: &impl Hands) {
        self.watch_run(run, by);
    }

    fn unwatch(&mut self, run: ProcessRun, _: Acted) {
        self.end_watch(run);
    }

    fn close(
        &mut self,
        generation: PeerGeneration,
        _: Acted,
        by: &impl Hands,
    ) -> Result<(), NotOpen> {
        self.close_pipe(generation, by)
    }

    fn launch(&mut self, ticket: LaunchTicket, kind: ChildKind, _: Acted) {
        let recording = self.recording.folder().cloned();
        (self.launcher).launch(ticket, kind, recording, self.inbox.outside());
    }

    fn write(
        &mut self,
        generation: PeerGeneration,
        _: ToChild,
        body: &Body,
        by: &impl Sends,
    ) -> Result<(), NotOpen> {
        self.write_to(generation, body, by)
    }

    fn renderer(&mut self) -> &mut Renderer {
        &mut self.renderer
    }

    /// The frame first: speech's threads post its start and its end, which
    /// may come before this returns. A plane gone means the process is
    /// ending.
    fn say(&mut self, said: Say, by: &impl Hands) {
        let _ = self.frames.post(crate::control::speech_frame(&said));
        self.devices.speak(ToSpeech::Say(Box::new(said)), by);
    }

    fn save(&mut self, settings: verbatim_config::Settings, _: Acted) {
        self.saver.save(settings);
    }

    fn stop_speech(&mut self, by: &impl Hands) {
        self.devices.speak(ToSpeech::StopAllSpeech, by);
    }

    fn drop_speech(&mut self, ids: Vec<UtteranceId>, by: &impl Hands) {
        self.devices.speak(ToSpeech::DropStaleSpeech(ids), by);
    }

    fn apply_speech(&mut self, request: RequestNumber, synthesizers: Vec<Wanted>, by: &impl Hands) {
        let applied = ToSpeech::ApplySpeech {
            request,
            synthesizers,
        };
        self.devices.speak(applied, by);
    }

    fn play(&mut self, sound: EventSound) {
        self.devices.play(sound);
    }

    fn end_child(&mut self, generation: PeerGeneration, why: EndWhy, _: Acted) {
        self.end_process(generation, why);
    }

    fn stop_keys(&mut self, _: Acted) {
        self.devices.stop_keys();
    }

    fn lost(&mut self, named: Lost) -> Result<Lost, Exit> {
        Ok(named)
    }

    fn read(&mut self, read: Read<Responder>, reducer: &impl Steps) {
        crate::control::answer_read(read, reducer);
    }

    fn idle(&mut self, reply: Responder) -> Reply<Idleness> {
        crate::control::idle_reply(reply)
    }

    fn tree(&mut self, reply: Responder) -> Reply<DumpAnswer> {
        crate::control::dump_reply(reply)
    }

    fn menu_told(&mut self, reply: Responder, posted: MenuPosted) {
        crate::control::answer_open_menu(reply, posted);
    }

    fn dump(&mut self, reply: Responder) {
        let live = self.table.each(None, |child: &Kept| child.ring.clone());
        let devices = &mut self.devices;
        self.dumps.asked(reply, live, || devices.drain_keys());
    }

    fn recording(&mut self) -> &mut Records {
        &mut self.recording
    }

    fn open_readers(&self) -> Vec<PeerGeneration> {
        self.table.open()
    }

    fn ask_guardian(&mut self, request: ToGuardian) {
        self.ask(&request);
    }

    fn begin_copying(&mut self, folder: &Utf16, by: &impl Hands) -> (Option<OwnCopying>, ()) {
        (self.begin(folder, by), ())
    }

    fn record_sound(&mut self, folder: &Utf16) {
        self.devices.record_sound(self.sound_in(folder));
    }

    fn save_rests(&mut self, folder: &Utf16, copying: Option<OwnCopying>) {
        self.save(folder, copying);
    }

    fn recording_told(&mut self, reply: Option<Responder>, answer: Answered) {
        super::recording::answer(reply, answer);
    }

    fn fault(&mut self, fault: &TestFault) -> Result<(), Exit> {
        Ok(self.acts.fault(fault)?)
    }

    fn tell(&mut self, told: Told) {
        match told {
            Told::StopAsked(stop) => log_stop(stop),
            Told::ExitChosen => {
                verbatim_log::info!(Category::Processes, "Exit was chosen in Verbatim's menu");
            }
            Told::WakeRefused { os_error } => verbatim_log::defect!(
                Category::Processes,
                ?os_error,
                "Windows refused the post of a key of the hook's to Core; it came with a later key"
            ),
            Told::Decided(decision) => crate::log::decision(&decision),
            Told::Gesture(raised) => crate::log::gesture(&raised),
            // `Decision::Exited` has logged the exit. A plane gone means the
            // process is ending, here and at an entry's start.
            Told::OutpostEnded(program, end) => {
                let _ = self.frames.post(Broadcast::outpost_ended(program, end));
            }
            Told::Started(started) => {
                let _ = self.frames.post(crate::control::job_frame(started));
            }
            // Speech is asked for its synthesizers once, as Core starts:
            // nothing yet applies a profile's.
            Told::Profiles(stack) => {
                verbatim_log::debug!(Category::Processes, ?stack, "speech takes no profile stack");
            }
            Told::Opened(generation, run, opened) => log_opened(generation, run, opened),
            Told::Ready => verbatim_log::info!(Category::Processes, "Core is ready"),
            Told::ReadySet(name, set) => log_ready_set(&name.lossy(), &set),
            Told::MenuShown(MenuPosted::Taken) => {}
            Told::MenuShown(MenuPosted::Ended) => verbatim_log::handled!(
                Category::Processes,
                "Verbatim's menu was asked for after the GUI ended"
            ),
            Told::KeysSent(sent) => sending::log_sent(sent),
            Told::KeysReleased { named, released } => sending::log_released(named, released),
        }
    }

    fn defect(&mut self, defect: Defect) {
        match defect {
            Defect::NoClosingChild(generation) => verbatim_log::defect!(
                Category::Processes,
                ?generation,
                "an exit for no closing child"
            ),
            Defect::NoOpenPipe(generation) => verbatim_log::defect!(
                Category::Processes,
                ?generation,
                "a close of a child with no open pipe"
            ),
            Defect::Unwritten(generation) => verbatim_log::defect!(
                Category::Processes,
                ?generation,
                "a message for a child with no open pipe"
            ),
            Defect::Unencodable(generation, error) => verbatim_log::defect!(
                Category::Processes,
                ?generation,
                %error,
                "a message of Core's could not be encoded"
            ),
            Defect::UnbuiltWork(work) => verbatim_log::defect!(
                Category::Processes,
                work,
                "Core's shell does no such blocking work yet"
            ),
            Defect::UnaskedAnswer(answer) => verbatim_log::defect!(
                Category::Recording,
                ?answer,
                "the guardian answered what Core did not ask"
            ),
            Defect::UnaskedRests => {
                verbatim_log::defect!(Category::Recording, "rests were saved for no stop");
            }
            Defect::PressedChord => verbatim_log::defect!(
                Category::Processes,
                "Core pressed a chord, which no command does yet"
            ),
        }
    }
}

fn log_stop(stop: Stop) {
    verbatim_log::info!(
        Category::Processes,
        ?stop,
        "the guardian asked Core to stop"
    );
}

/// Logs what the opening of a program for the outpost of `generation` came
/// to, when it was not opened.
fn log_opened(generation: PeerGeneration, run: ProcessRun, opened: RunOpened) {
    match opened {
        RunOpened::Ignored => verbatim_log::debug!(
            Category::Processes,
            ?generation,
            ?run,
            "an ignored program is not opened"
        ),
        RunOpened::Refused => verbatim_log::handled!(
            Category::Processes,
            ?generation,
            ?run,
            "a program refused its opening"
        ),
        RunOpened::Failed(code) => verbatim_log::handled!(
            Category::Processes,
            ?generation,
            ?run,
            code,
            "a program could not be opened"
        ),
        RunOpened::Running(_) | RunOpened::Gone => {}
    }
}

/// Logs what became of the harness's ready event `event`.
fn log_ready_set(event: &str, set: &Signalled) {
    match set {
        Signalled::Set => {
            verbatim_log::info!(Category::General, event, "the ready event is set");
        }
        Signalled::Code(code) => verbatim_log::error!(
            Category::General,
            event,
            code,
            "the ready event could not be set"
        ),
        Signalled::Text(error) => verbatim_log::error!(
            Category::General,
            event, error = %error.lossy(), "the ready event could not be set"
        ),
    }
}
