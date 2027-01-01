//! The listener's root as its shell steps it, the live shell and the
//! replay alike (`verbatim_reader_process::shell`).

use std::collections::BTreeSet;
use std::fmt::Debug;

use verbatim_model::Pid;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{FromListener, Time, ToListener, ToUnstartedListener};
use verbatim_reader_process::heard::Listened;
use verbatim_reader_process::quiet::{NotQuiet, Quiet, Quiets};
use verbatim_reader_process::reader::{Dump, Effect, Reader};
use verbatim_reader_process::role::ListenerAnswer;
use verbatim_reader_process::shell::{
    Root, ShellInput, Stepped, Stop, decode, message_time, timed,
};
use verbatim_reader_process::win_event::DesktopHook;
use verbatim_reading::saved::{self, Element, Saved, Unrestorable};
use verbatim_windows_calls::api::{Turn, Turns};

use crate::{Input, Listener, StartFailed};

/// The listener's root, as the shell steps it: one value, whose stage says
/// what it takes. Its saved form, its part, holds the listener; it has no
/// `Serialize` of its own, so it is saved only by its [`Saves`](verbatim_reader_process::quiet::Saves),
/// with its own quiet token.
///
/// No save takes a token, so a quiet token of another crew's saves nothing.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(
    remote = "Self",
    bound(serialize = "E: serde::Serialize", deserialize = "E: Element")
)]
#[expect(
    clippy::large_enum_variant,
    reason = "the process has one, which stays the large one from its first message on"
)]
pub enum ListenerRoot<E: Debug> {
    /// It has no rules yet, so it hears nothing: Core's rules start it. Never
    /// saved, since it is not quiet.
    #[serde(skip)]
    Unstarted {
        /// The processes it is to ignore, from its launch line.
        ignored: BTreeSet<Pid>,
    },
    /// It has its rules, and listens.
    Listening(#[serde(with = "Listener")] Listener<E>),
}

impl<E: Clone + Debug> ListenerRoot<E> {
    /// The listener before its rules, which will ignore the processes
    /// `ignored` names, from its `Start`.
    #[must_use]
    pub const fn new(ignored: BTreeSet<Pid>) -> Self {
        Self::Unstarted { ignored }
    }

    /// Its desktop's hooks, none until they are set.
    #[must_use]
    pub fn hooks(&self) -> &[DesktopHook] {
        self.listener().map_or(&[], Listener::hooks)
    }

    /// Its state, that of a listener that holds nothing before its rules.
    #[must_use]
    pub fn dump(&self) -> Dump {
        self.listener().map_or_else(
            || Reader::<E, FromListener>::default().dump(),
            Listener::dump,
        )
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

    /// The listener, `None` before its rules.
    #[must_use]
    pub const fn listener(&self) -> Option<&Listener<E>> {
        match self {
            Self::Unstarted { .. } => None,
            Self::Listening(listener) => Some(listener),
        }
    }
}

/// Its part: the listener's state with its outbox's data, its rules, its
/// probes and its hooks, each element as its recording id.
impl<E: Clone + Debug + serde::Serialize> Quiets for ListenerRoot<E> {
    /// Given only once its hooks are set and judge by its newest rules, and no post
    /// holds a job.
    fn quiet(&self) -> Result<Quiet<'_>, NotQuiet> {
        match self {
            Self::Unstarted { .. } => Err(NotQuiet::Starting),
            Self::Listening(listener) => listener.quiet(),
        }
    }

    fn write<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<E: Clone + Debug> Root<E> for ListenerRoot<E> {
    type Sent = FromListener;

    /// Nothing: its rules start it.
    fn start(&mut self) -> Vec<Effect<E, FromListener>> {
        Vec::new()
    }

    /// Decodes a frame by whether the listener has its rules: before them
    /// only they and a recording's messages decode, after them only what a
    /// listening one takes. A frame that comes with the rules is stepped
    /// next, as any is.
    fn message<T: Turns>(
        &mut self,
        body: &[u8],
        turn: &mut Turn<'_, T>,
    ) -> Result<Vec<Effect<E, FromListener>>, Stop> {
        let now = message_time(turn)?;
        match self {
            Self::Unstarted { ignored } => match decode::<ToUnstartedListener>(body)? {
                ToUnstartedListener::Rules(rules) => {
                    let (listener, started) = Listener::new(std::mem::take(ignored), rules);
                    *self = Self::Listening(listener);
                    Ok(started)
                }
                ToUnstartedListener::Recording(message) => Ok(vec![Effect::Recording(message)]),
            },
            Self::Listening(listener) => {
                let message = decode::<ToListener>(body)?;
                let stepped = listener.step(Input::Core(message), now);
                stepped.map_err(|StartFailed| Stop::Ends(ReaderEnd::StartFailed))
            }
        }
    }

    fn step<T: Turns>(
        &mut self,
        input: ShellInput<E, FromListener>,
        turn: &mut Turn<'_, T>,
    ) -> Stepped<E, FromListener> {
        // Nothing is asked of the process before the rules, so nothing comes
        // but Core's messages.
        let Self::Listening(listener) = self else {
            return Err(ReaderEnd::Defect.into());
        };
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
            ShellInput::Delivered(Listened::HooksSet(hooks)) => Input::HooksSet(hooks),
            ShellInput::Delivered(Listened::RefusalsTaken(generation)) => {
                Input::RefusalsTaken(generation)
            }
        };
        // Only the desktop's registration, made at its start, fails it.
        listener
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
    use verbatim_protocol::peer::fixtures::{RUN, rules, text, window_rules};
    use verbatim_protocol::peer::recording::ToReader;
    use verbatim_protocol::peer::{ListenerAsk, ProcessKey, Time, ToListener, ToUnstartedListener};
    use verbatim_reader_process::heard::Listened;
    use verbatim_reader_process::quiet::{NotQuiet, Quiets, Saves};
    use verbatim_reader_process::role::ListenerAnswer;
    use verbatim_reader_process::shell::{Root, ShellInput, Stop};
    use verbatim_reader_process::win_event::DesktopHook;

    use verbatim_rule_types::{ListenerRules, RulesGeneration, WindowRules};
    use verbatim_windows_calls::api::At;

    use super::ListenerRoot;
    use crate::{ListenedApp, Listener, Workers};

    type Listening = ListenerRoot<String>;

    /// Where a test's elements stray: nowhere, as none holds anything.
    fn forget(_: String) {}

    const NOW: Time = Time(1_000);

    fn ask(number: u64, ask: ListenerAsk) -> Vec<u8> {
        let message = ToListener::Ask(verbatim_protocol::peer::fixtures::ask(number, ask));
        serde_json::to_vec(&message).expect("a frame")
    }

    /// A desktop hook of event 0x8005 with its recording id.
    fn hook() -> DesktopHook {
        DesktopHook {
            event: 0x8005,
            hook: Some(serde_json::from_str("\"o3.1\"").expect("an object id")),
        }
    }

    fn first_rules() -> Vec<u8> {
        serde_json::to_vec(&ToUnstartedListener::Rules(rules())).expect("a frame")
    }

    fn generation(number: u64) -> RulesGeneration {
        serde_json::from_value(number.into()).expect("a generation")
    }

    /// The first rules again, as those of generation `number`.
    fn rules_of(number: u64) -> Vec<u8> {
        let windows = WindowRules {
            generation: generation(number),
            ..window_rules()
        };
        let rules = ListenerRules {
            windows: windows.into(),
            ..rules()
        };
        serde_json::to_vec(&ToListener::Rules(rules)).expect("a frame")
    }

    /// A listener given its rules, whose hooks `hooks` are set.
    fn started(ignored: BTreeSet<Pid>, hooks: Vec<DesktopHook>) -> Listening {
        let mut root = Listening::new(ignored);
        root.message(&first_rules(), &mut At(NOW.0).turn())
            .expect("its rules");
        let set = ShellInput::Delivered(Listened::HooksSet(hooks));
        root.step(set, &mut At(NOW.0).turn()).expect("its hooks");
        root
    }

    /// Before its rules it takes nothing but them and a recording's messages,
    /// and it asks for its hooks only as they come, and for its registration
    /// once those are set; its first `Barrier` waits for both.
    #[test]
    fn it_listens_only_once_it_has_its_rules() {
        let ignored = || BTreeSet::from([Pid::of::<77>()]);
        let mut root = Listening::new(ignored());
        assert_eq!(text(&root.start()), "[]");
        for early in [ask(1, ListenerAsk::Ping), ask(1, ListenerAsk::Barrier)] {
            let refused = root.message(&early, &mut At(NOW.0).turn());
            assert!(matches!(refused, Err(Stop::Undecoded(_))), "{refused:?}");
        }
        let stop = ToUnstartedListener::Recording(ToReader::StopRecording);
        let stop = serde_json::to_vec(&stop).expect("a frame");
        let recorded = text(&root.message(&stop, &mut At(NOW.0).turn()));
        assert_eq!(recorded, "Ok([Recording(StopRecording)])");
        let begun = text(&root.message(&first_rules(), &mut At(NOW.0).turn()));
        assert!(begun.contains("Own(SetHooks(HookRefusals"), "{begun}");
        assert!(!begun.contains("RegisterDesktop"), "{begun}");
        // All its listener does at its start, its first worker's among it.
        let (_, starts) = Listener::<String>::new(ignored(), rules());
        assert_eq!(begun, format!("Ok({})", text(&starts)));
        assert_eq!(root.next_due(), None);
        // Any that come later are its from then on, before its hooks are set too, and
        // its hook thread is sent their refusals.
        let again = text(&root.message(&rules_of(2), &mut At(NOW.0).turn()));
        assert!(again.contains("Own(ChangeRefusals(HookRefusals"), "{again}");
        let waits = text(&root.message(&ask(2, ListenerAsk::Barrier), &mut At(NOW.0).turn()));
        assert_eq!(waits, "Ok([])");
        let set = ShellInput::Delivered(Listened::HooksSet(vec![hook()]));
        let registers = text(&root.step(set, &mut At(NOW.0).turn()));
        assert_eq!(registers, "Ok([Own(RegisterDesktop)])");
        let registered = ShellInput::Answered(ListenerAnswer::Registered(Ok(())));
        let waits = text(&root.step(registered, &mut At(NOW.0).turn()));
        assert_eq!(waits, "Ok([])");
        let taken = ShellInput::Delivered(Listened::RefusalsTaken(generation(2)));
        let idle = text(&root.step(taken, &mut At(NOW.0).turn()));
        assert!(idle.contains("Send(Answer"), "{idle}");
    }

    /// A quiet listener with what its part holds: `hooks`, its desktop
    /// registering with a barrier waiting for it, and an application heard
    /// from with its workers and a probe of the last half second.
    fn filled(hooks: Vec<DesktopHook>) -> Listening {
        let mut root = started(BTreeSet::from([Pid::of::<77>()]), hooks);
        root.message(&ask(9, ListenerAsk::Barrier), &mut At(NOW.0).turn())
            .expect("a barrier");
        let Listening::Listening(listener) = &mut root else {
            panic!("it has its rules");
        };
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
        assert_eq!(text(&restored), text(&root));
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

    /// A root with no rules, or whose hooks are not set or judge by older ones, is not
    /// quiet, and its own
    /// `serialize`, which `remote` makes an inherent function, refuses
    /// outside its save, inside a restore too.
    #[test]
    fn a_root_is_saved_only_quiet_and_by_its_save() {
        let mut root = Listening::new(BTreeSet::new());
        assert_eq!(root.quiet().err(), Some(NotQuiet::Starting));
        root.message(&first_rules(), &mut At(NOW.0).turn())
            .expect("its rules");
        assert_eq!(root.quiet().err(), Some(NotQuiet::Starting));
        let set = ShellInput::Delivered(Listened::HooksSet(Vec::new()));
        root.step(set, &mut At(NOW.0).turn()).expect("its hooks");
        assert!(root.quiet().is_ok());
        root.message(&rules_of(2), &mut At(NOW.0).turn())
            .expect("new rules");
        assert_eq!(root.quiet().err(), Some(NotQuiet::Refusals));
        let taken = ShellInput::Delivered(Listened::RefusalsTaken(generation(2)));
        root.step(taken, &mut At(NOW.0).turn())
            .expect("its hook thread has them");
        assert!(root.quiet().is_ok());
        let mut text = Vec::new();
        let outside = Listening::serialize(&root, &mut serde_json::Serializer::new(&mut text));
        assert!(outside.is_err(), "saved outside its save");
        let saved = root.saved().expect("quiet").expect("saved");
        let inside = verbatim_reading::saved::restore(&saved, forget, |deserializer| {
            <serde::de::IgnoredAny as serde::Deserialize>::deserialize(deserializer)?;
            let mut text = Vec::new();
            Listening::serialize(&root, &mut serde_json::Serializer::new(&mut text))
        });
        assert!(inside.is_err(), "saved inside a restore");
    }
}
