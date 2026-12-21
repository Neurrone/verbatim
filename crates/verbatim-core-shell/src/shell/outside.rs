//! The live shell's outside: Windows, the children, the devices and the
//! control plane, as the shared body of Core's items
//! (`verbatim_core_shell_logic::items`) reaches them.

use std::convert::Infallible;

use verbatim_control::plane::Responder;
use verbatim_core_rewrite::{DumpAnswer, Idleness, LaunchTicket, Reply};
use verbatim_core_shell_logic::ExitRead;
use verbatim_core_shell_logic::inbox::{Read, Stop};
use verbatim_core_shell_logic::outside::{Defect, Outside, Told};
use verbatim_core_shell_logic::start::Ignored;
use verbatim_live::core_shell::door::launch::Kept;
use verbatim_log::Category;
use verbatim_model::Pid;
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};
use verbatim_windows_calls::api::{
    Hands, MenuAt, MenuPosted, Objects, Recorded, ShellApi as _, TestFault,
};

use super::to_core::{Item, Live};
use super::{CoreShell, Devices};
use crate::launch::Resources;
use crate::windows::Windows;
use crate::{Lost, Steps};

impl<W: Windows<Miss = Infallible>, D: Devices> Outside for CoreShell<W, D> {
    type Parts = Live;
    type Miss = Infallible;
    type Windows = W;
    type Process = <Recorded<verbatim_live::System> as Objects>::Process;
    /// Core's exit ends its process, so its loop has no end here.
    type Exited = Infallible;

    fn windows(&mut self) -> (&mut W, &Ignored<Self::Process>) {
        (&mut self.windows, &self.ignored)
    }

    fn show_menu(&mut self, at: MenuAt) -> Result<MenuPosted, Infallible> {
        Ok(self.devices.show_menu(at))
    }

    fn ticket(&mut self, named: LaunchTicket) -> Result<LaunchTicket, Infallible> {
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
            // Core's thread has gone only as the process ends.
            let _ = inbox.send(Item::Strayed(generation));
        }
    }

    fn adopt(&mut self, generation: PeerGeneration, launched: Resources, by: &impl Hands) -> Pid {
        self.hold(generation, launched, by)
    }

    fn exiting(&self, generation: PeerGeneration) -> Option<Pid> {
        self.table.exiting(generation).map(|child| child.pid)
    }

    fn ended(&mut self, generation: PeerGeneration, pid: Pid, read: ExitRead) {
        self.let_go(generation, pid, read);
    }

    fn unwatch(&mut self, run: ProcessRun) {
        self.end_watch(run);
    }

    fn close(&mut self, generation: PeerGeneration, by: &impl Hands) {
        self.close_pipe(generation, by);
    }

    fn end_child(&mut self, generation: PeerGeneration, why: EndWhy) {
        self.end_process(generation, why);
    }

    fn stop_keys(&mut self) {
        self.devices.stop_keys();
    }

    fn lost(&mut self, named: Lost) -> Result<Lost, Infallible> {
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

    fn fault(&mut self, fault: &TestFault) -> Result<(), Infallible> {
        self.acts.fault(fault)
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
                "Windows refused the wake of a key the hook put in Core's ring; it came with a later wake"
            ),
        }
    }

    fn defect(&mut self, defect: Defect) {
        match defect {
            Defect::NoClosingChild(generation) => verbatim_log::defect!(
                Category::Processes,
                ?generation,
                "an exit for no closing child"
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
