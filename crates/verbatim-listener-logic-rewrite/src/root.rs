//! The listener's root as its shell steps it, the live shell and the
//! replay alike (`verbatim_reader_rules_rewrite::shell`).

use std::collections::BTreeSet;
use std::fmt::Debug;

use verbatim_model::Pid;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{FromListener, Time, ToListener};
use verbatim_reader_rules_rewrite::event::Listened;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::role::ListenerAnswer;
use verbatim_reader_rules_rewrite::saved::{
    self, Element, NotQuiet, Quiet, Quiets, Saved, Unrestorable,
};
use verbatim_reader_rules_rewrite::shell::{
    Root, ShellInput, Stepped, Stop, decode, message_time, timed,
};
use verbatim_reader_rules_rewrite::win_event::DesktopHook;
use verbatim_windows_calls::api::{Turn, Turns};

use crate::{Input, Listener, StartFailed};

/// The listener's root, as the shell steps it. Its saved form, its part,
/// holds the listener and its desktop hooks; it has no `Serialize` of its
/// own, so it is saved only by its [`Saves`](saved::Saves), with its own
/// quiet token:
///
/// ```compile_fail,E0277
/// use verbatim_listener_logic_rewrite::root::ListenerRoot;
///
/// fn saved(root: &ListenerRoot<u64>) -> String {
///     serde_json::to_string(root).unwrap()
/// }
/// ```
///
/// No save takes a token, so a quiet token of another crew's saves
/// nothing:
///
/// ```compile_fail,E0599
/// use verbatim_listener_logic_rewrite::root::ListenerRoot;
/// use verbatim_protocol::peer::FromListener;
/// use verbatim_reader_rules_rewrite::crew::Crew;
///
/// fn forged(root: &ListenerRoot<u64>, crew: &Crew<u64, FromListener>) {
///     let _ = root.save(crew.quiet().unwrap());
/// }
/// ```
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(
    remote = "Self",
    bound(serialize = "E: serde::Serialize", deserialize = "E: Element")
)]
pub struct ListenerRoot<E: Debug> {
    #[serde(with = "Listener")]
    listener: Listener<E>,
    /// What the listener does at its start, until the shell takes it.
    #[serde(with = "saved::untaken")]
    start: Vec<Effect<E, FromListener>>,
    /// Its desktop's `WinEvent` hooks, set once at its start on the event
    /// thread and never changed.
    hooks: Vec<DesktopHook>,
}

impl<E: Clone + Debug> ListenerRoot<E> {
    /// The listener, which ignores the processes `ignored` names, from its
    /// `Start`, with the desktop's hooks, which the event thread set
    /// (`verbatim-live`'s `Hooks::start`).
    #[must_use]
    pub fn new(ignored: BTreeSet<Pid>, hooks: Vec<DesktopHook>) -> Self {
        let (listener, start) = Listener::new(ignored);
        Self {
            listener,
            start,
            hooks,
        }
    }

    /// Its desktop's hooks.
    #[must_use]
    pub fn hooks(&self) -> &[DesktopHook] {
        &self.hooks
    }

    /// The root its part `saved` holds, its elements on their way straying
    /// to `stray`, the replay's platform's.
    ///
    /// # Errors
    ///
    /// [`Unrestorable`] when `saved` is not a listener's part.
    pub fn restore(saved: &Saved, stray: fn(E)) -> Result<Self, Unrestorable>
    where
        E: Element,
    {
        saved::restore(saved, stray, |deserializer| Self::deserialize(deserializer))
    }

    /// The listener.
    #[must_use]
    pub const fn listener(&self) -> &Listener<E> {
        &self.listener
    }
}

/// Its part: the listener's state with its outbox's data, its probes and
/// its hooks, each element as its recording id.
impl<E: Clone + Debug + serde::Serialize> Quiets for ListenerRoot<E> {
    /// Given only once its start is taken and no post holds a job.
    fn quiet(&self) -> Result<Quiet<'_>, NotQuiet> {
        if !self.start.is_empty() {
            return Err(NotQuiet::Effects);
        }
        self.listener.quiet()
    }

    fn write<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<E: Clone + Debug> Root<E> for ListenerRoot<E> {
    type Sent = FromListener;

    fn start(&mut self) -> Vec<Effect<E, FromListener>> {
        std::mem::take(&mut self.start)
    }

    fn message<T: Turns>(
        &mut self,
        body: &[u8],
        turn: &mut Turn<'_, T>,
    ) -> Result<Vec<Effect<E, FromListener>>, Stop> {
        let now = message_time(turn)?;
        let message = decode::<ToListener>(body)?;
        let stepped = self.listener.step(Input::Core(message), now);
        stepped.map_err(|StartFailed| Stop::Ends(ReaderEnd::StartFailed))
    }

    fn step<T: Turns>(
        &mut self,
        input: ShellInput<E, FromListener>,
        turn: &mut Turn<'_, T>,
    ) -> Stepped<E, FromListener> {
        let (input, now) = timed(input, turn)?;
        let input = match input {
            // It asks for no due (`next_due`), as a foreground's events pass
            // at once, so a due is the shell's defect.
            ShellInput::Due => return Err(ReaderEnd::Defect.into()),
            ShellInput::Completed(worker, outcome, figures) => {
                Input::Completed(worker, *outcome, figures)
            }
            ShellInput::Panicked(worker) => Input::Panicked(worker),
            ShellInput::Answered(ListenerAnswer::Registered(made)) => Input::Registered(made),
            ShellInput::Delivered(Listened::Uia(heard)) => Input::Heard(heard),
            ShellInput::Delivered(Listened::WinEvent(tell)) => Input::WinEvent(tell),
        };
        // Only the desktop's registration, made at its start, fails it.
        self.listener
            .step(input, now)
            .map_err(|StartFailed| ReaderEnd::StartFailed.into())
    }

    fn next_due(&self) -> Option<Time> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use verbatim_model::objects::{Probe, ProviderAnswer};
    use verbatim_model::{Pid, ThreadId, WindowHandle};
    use verbatim_protocol::peer::fixtures::{RUN, TRACE, request, text};
    use verbatim_protocol::peer::{
        Ask, Handled, HeldView, ListenerAsk, ProcessKey, Time, ToListener,
    };
    use verbatim_reader_rules_rewrite::role::ListenerAnswer;
    use verbatim_reader_rules_rewrite::saved::{NotQuiet, Quiets, Saves};
    use verbatim_reader_rules_rewrite::shell::{Root, ShellInput};
    use verbatim_reader_rules_rewrite::win_event::DesktopHook;

    use verbatim_windows_calls::api::At;

    use super::ListenerRoot;
    use crate::{ListenedApp, Workers};

    type Listening = ListenerRoot<String>;

    /// Where a test's elements stray: nowhere, as none holds anything.
    fn forget(_: String) {}

    const NOW: Time = Time(1_000);

    fn ask(number: u64, ask: ListenerAsk) -> Vec<u8> {
        let message = ToListener::Ask(Ask {
            trace: TRACE,
            number: request(number),
            deadline: None,
            held: HeldView {
                handled: Handled::NoneYet,
                ids: BTreeSet::new(),
            },
            ask,
        });
        serde_json::to_vec(&message).expect("a frame")
    }

    /// A desktop hook of event 0x8005 with its recording id.
    fn hook() -> DesktopHook {
        DesktopHook {
            event: 0x8005,
            hook: Some(serde_json::from_str("\"o3.1\"").expect("an object id")),
        }
    }

    /// A quiet listener with what its part holds: `hooks`, its desktop
    /// registering with a barrier waiting for it, and an application heard
    /// from with its workers and a probe of the last half second.
    fn filled(hooks: Vec<DesktopHook>) -> Listening {
        let mut root = Listening::new(BTreeSet::from([Pid::of::<77>()]), hooks);
        root.start();
        root.message(&ask(9, ListenerAsk::Barrier), &mut At(NOW.0).turn())
            .expect("a barrier");
        let listener = &mut root.listener;
        let check = listener.reader.crew.open();
        let reading = listener.reader.crew.open();
        let window = WindowHandle::of::<0x40>();
        let probe = Probe {
            window,
            thread: ThreadId::new(7).expect("a thread"),
            answer: ProviderAnswer::NoProvider,
            began_us: 900,
        };
        let workers = Workers {
            check,
            reading,
            probes: BTreeMap::from([(window, probe)]),
        };
        let app = ListenedApp {
            key: ProcessKey::Run(RUN),
            workers: Some(workers),
        };
        listener.apps.insert(RUN.pid, app);
        listener.reader.finish();
        root
    }

    /// A quiet listener's part restores to a root that saves to the same
    /// bytes, holds the same hooks and records, and goes on alike: a ping,
    /// its desktop's registration, which answers the barrier, and its
    /// application's exit, which ends its workers.
    #[test]
    fn a_quiet_listeners_part_restores_and_goes_on_alike() {
        let mut root = filled(vec![hook()]);
        let saved = root.saved().expect("quiet").expect("saved");
        let mut restored = Listening::restore(&saved, forget).expect("restored");
        let again = restored.saved().expect("quiet");
        assert_eq!(again.expect("saved again"), saved);
        assert_eq!(restored.hooks(), root.hooks());
        assert_eq!(text(&restored.listener), text(&root.listener));
        let exited = serde_json::to_vec(&ToListener::Exited(RUN)).expect("a frame");
        for frame in [ask(3, ListenerAsk::Ping), exited] {
            let went = text(&root.message(&frame, &mut At(NOW.0).turn()));
            assert_eq!(text(&restored.message(&frame, &mut At(NOW.0).turn())), went);
        }
        let registered = || ShellInput::Answered(ListenerAnswer::Registered(Ok(())));
        let went = text(&root.step(registered(), &mut At(NOW.0).turn()));
        assert!(went.contains("Send(Answer"), "{went}");
        assert_eq!(
            text(&restored.step(registered(), &mut At(NOW.0).turn())),
            went
        );
    }

    /// A saved desktop hook with no recording id, which only a process
    /// that records nothing has, is an error at the restore.
    #[test]
    fn a_desktop_hook_with_no_id_is_refused_at_the_restore() {
        let root = filled(vec![DesktopHook {
            event: 0x8005,
            hook: None,
        }]);
        let saved = root.saved().expect("quiet").expect("saved");
        let refused = Listening::restore(&saved, forget)
            .err()
            .map(|error| error.to_string());
        assert!(
            refused
                .as_deref()
                .is_some_and(|why| why.contains("event 0x8005 has no recording id")),
            "{refused:?}"
        );
    }

    /// A root whose start is not taken is not quiet, and its own
    /// `serialize`, which `remote` makes an inherent function, refuses
    /// outside its save, inside a restore too.
    #[test]
    fn a_root_is_saved_only_quiet_and_by_its_save() {
        let mut root = Listening::new(BTreeSet::new(), Vec::new());
        assert_eq!(root.quiet().err(), Some(NotQuiet::Effects));
        root.start();
        assert!(root.quiet().is_ok());
        let mut text = Vec::new();
        let outside = Listening::serialize(&root, &mut serde_json::Serializer::new(&mut text));
        assert!(outside.is_err(), "saved outside its save");
        let saved = root.saved().expect("quiet").expect("saved");
        let inside =
            verbatim_reader_rules_rewrite::saved::restore(&saved, forget, |deserializer| {
                <serde::de::IgnoredAny as serde::Deserialize>::deserialize(deserializer)?;
                let mut text = Vec::new();
                Listening::serialize(&root, &mut serde_json::Serializer::new(&mut text))
            });
        assert!(inside.is_err(), "saved inside a restore");
    }
}
