//! What Core's thread reads of Windows' windows for the reducer: the
//! composition of the neutral half (`verbatim_core_shell_logic`) over
//! Windows' own recorded answers.

use verbatim_core_shell_logic::start::Ignored;
pub use verbatim_core_shell_logic::{Composing, Windows};
use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::api::{ProcessObjects, Recorded};

/// Windows' own answers, recorded.
pub type System = Composing<Recorded<verbatim_live::System>>;

/// A process held by its recorded open.
pub type HeldProcess = <Recorded<verbatim_live::System> as ProcessObjects>::Process;

/// The processes Verbatim ignores.
pub type IgnoredProcesses = Ignored<HeldProcess>;

/// The processes `pids` names, held through Windows' own recorded process
/// calls, as the replay holds them from the recording.
#[must_use]
pub fn hold_ignored(pids: &[verbatim_model::Pid], recorder: &'static Recorder) -> IgnoredProcesses {
    match Ignored::hold(&mut Recorded::new(verbatim_live::System, recorder), pids) {
        Ok(held) => held,
        Err(never) => match never {},
    }
}

/// Windows' own answers, recorded through `recorder`.
#[must_use]
pub fn system(recorder: &'static Recorder) -> System {
    Composing::new(Recorded::new(verbatim_live::System, recorder))
}

#[cfg(test)]
mod tests {
    use verbatim_core::WindowRead;
    use verbatim_model::WindowHandle;
    use verbatim_model::class::Class;
    use verbatim_protocol::peer::window::Topmost;
    use verbatim_protocol::peer::{AppName, ProcessKey, Program, ProgramOf};
    use verbatim_test_console::Console;

    use super::{Windows, system};
    use verbatim_core_shell_logic::live;

    /// The facts acceptance judges a window by are read from Windows alone: a
    /// console's window is read with its class, the console host that serves
    /// it, itself as its root and root owner, and no topmost style. It is of its
    /// client, by which the rules on it are chosen. A window that does not exist
    /// is gone.
    #[test]
    fn a_windows_acceptance_facts_are_read_and_a_missing_one_is_gone() {
        let none = |_| false;
        let (window, host, client, read) = Console::with(|console| {
            let window = WindowHandle::new(console.window).expect("a window");
            (
                window,
                console.host,
                console.client,
                live(
                    system(verbatim_recording::recorder::unrecorded()).event_window(window, &none),
                ),
            )
        });
        let WindowRead::Found { facts, owner, .. } = read else {
            panic!("the console's window is gone: {read:?}");
        };
        assert!(
            matches!(
                &owner,
                ProgramOf::Owner(Program { key: ProcessKey::Run(run), name })
                    if run.pid.get() == client && *name == AppName::of("verbatim-console-client")
            ),
            "{owner:?}"
        );
        assert_eq!(facts.window.handle, window);
        assert_eq!(facts.window.raw.class, Class::of("ConsoleWindowClass"));
        assert!(
            matches!(facts.window.process, verbatim_model::window::ServingProcess::Process(pid) if pid.get() == host)
        );
        // A top-level window's parent, as `GA_PARENT` gives it, is the desktop.
        let parent = facts.parent.as_ref().map(|parent| &parent.class);
        assert_eq!(parent, Some(&Class::of("#32769")));
        assert_eq!(facts.root.handle, window);
        assert_eq!(facts.root_owner.handle, window);
        assert_eq!(facts.topmost, Topmost::Neither);
        assert!(!facts.desktop);
        assert!(matches!(
            live(
                system(verbatim_recording::recorder::unrecorded())
                    .event_window(WindowHandle::of::<0x7FFF_FFF1>(), &none)
            ),
            WindowRead::Gone
        ));

        let desktop = verbatim_win32::window::desktop_window()
            .and_then(WindowHandle::new)
            .expect("the desktop");
        let WindowRead::Found { facts, .. } =
            live(system(verbatim_recording::recorder::unrecorded()).event_window(desktop, &none))
        else {
            panic!("the desktop is gone");
        };
        assert!(facts.desktop);
        assert_eq!(facts.root.handle, desktop);
    }
}
