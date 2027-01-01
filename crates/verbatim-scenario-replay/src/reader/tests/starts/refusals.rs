//! The refusals the hook thread judges by, in a listener restored at a checkpoint: its
//! root's, and then those it takes between two callbacks.

use super::*;

use super::super::to_child;

use verbatim_protocol::peer::fixtures;
use verbatim_protocol::peer::{ToListener, WinEvent};
use verbatim_reader_process::callbacks::{self, Callbacks, HookCallbacks, Refusing};
use verbatim_reader_process::heard::EventTraces;
use verbatim_reader_process::win_event::HookRefusals;
use verbatim_rule_types::ListenerRules;
use verbatim_windows_calls::api::Refusal;

thread_local! {
    /// What the hook thread's sinks judge by.
    static REFUSING: Rc<Refusing> = Rc::new(Refusing::new(HookRefusals::of(&rules(1))));
    /// What it handed the root since this was last taken.
    static HANDED: RefCell<Vec<Stamped<serde_json::Value>>> = const { RefCell::new(Vec::new()) };
}

/// Rules of generation `number`: the first refuse every focus of a "Notepad", which
/// [`Fake`]'s window in front is, and the later none.
fn rules(number: u64) -> ListenerRules {
    let refused = serde_json::json!([{"programs": "Any", "rule": {
        "module": "Test", "id": "a", "rule": {"ByMsaa": {"kinds": ["Focus"], "when":
            {"Fact": {"Class": {"Is": ["Raw", [{"Is": ["Notepad"]}]]}}}}},
    }}]);
    let none = serde_json::json!([]);
    let refusals = if number == 1 { refused } else { none };
    let mut windows = serde_json::to_value(fixtures::window_rules()).unwrap();
    windows["generation"] = number.into();
    let windows: verbatim_rule_types::WindowRules = serde_json::from_value(windows).unwrap();
    ListenerRules {
        windows: windows.into(),
        refusals: serde_json::from_value(refusals).unwrap(),
    }
}

/// The live hook thread's callbacks, over [`Fake`].
struct Live(EventTraces, &'static Recorder);

impl Live {
    fn handed(&self, heard: Listened<Element>) {
        let sent = self
            .1
            .send(Route::CallbackToRoot, content(&Item::Delivered(heard)));
        HANDED.with_borrow_mut(|handed| handed.push(sent));
    }
}

impl Callbacks<Listened<Element>> for Live {
    type Api = Recorded<Fake>;

    fn traces(&self) -> &EventTraces {
        &self.0
    }

    fn reading<T>(&self, read: impl FnOnce(&mut Self::Api) -> T) -> Result<T, Refusal> {
        Ok(read(&mut Recorded::new(Fake::default(), self.1)))
    }

    fn hand(&self, heard: Listened<Element>) {
        self.handed(heard);
    }
}

impl HookCallbacks<Listened<Element>> for Live {
    fn received(&self, _: MsaaCallback) -> impl FnOnce(bool) {
        |_| {}
    }
}

/// The hook thread's hook is called back with a focus in the window in front; what that
/// handed the root.
fn front_focused(threads: &mut Threads) -> Vec<Stamped<serde_json::Value>> {
    threads.on(EVENTS, |_| {
        SINK.with(|sink| sink.borrow().as_ref().unwrap().deliver(FRONT_FOCUSED));
        HANDED.take()
    })
}

/// A listener's log after a checkpoint, whose hook thread takes new refusals between
/// two callbacks of the same event, where `takes` has it judge by them.
fn around_a_reload(takes: bool) -> Log {
    let memory = recorder();
    let mut threads = Threads::new(memory.recorder);
    let hook = threads.on(EVENTS, |recorder| {
        let live = Live(EventTraces::new(TRACE.origin()), recorder);
        let numbers = live.0.numbers();
        let refusing = REFUSING.with(Rc::clone);
        let sink = WinEventSink::new(numbers, move |callback, number| {
            callbacks::win_event(&live, &refusing, callback, number)
        });
        let mut api = Recorded::new(Fake::default(), recorder);
        let hook = api.set_win_event_hook(0x8005, HookScope::AllProcesses, sink);
        let hook = hook.unwrap().unwrap();
        let id = hook.id();
        std::mem::forget(hook);
        id
    });
    let hooks = vec![DesktopHook {
        event: 0x8005,
        hook,
    }];
    let mut root = listening_by(rules(1), hooks);
    let registered = ShellInput::Answered(ListenerAnswer::Registered(Ok(())));
    drop(root.step(registered, &mut At(NOW.0).turn()).unwrap());
    let saved = root.saved().unwrap().unwrap();
    threads.root_part(saved.as_str().to_owned(), &[]);
    let registrar = Registrar::<Replayed<Turns>>::default();
    let part = registrar.save().unwrap().as_str().to_owned();
    threads.part(REGISTRATIONS, PartName::Registrations, part);

    // The restored hook thread refuses it by the root's rules.
    assert_eq!(front_focused(&mut threads).len(), 0);
    let sent = HookRefusals::of(&rules(2));
    let given = serde_json::to_value(ToListener::Rules(rules(2))).unwrap();
    let sent = serde_json::to_value(sent).unwrap();
    let sent = threads.on(MAIN, move |recorder| {
        drop(recorder.receive(to_child(1), given));
        let sent = recorder.send(Route::RootToHooks, sent);
        recorder.pipe_send(to_core(1));
        sent
    });
    let taken = threads.on(EVENTS, move |recorder| {
        drop(recorder.take(sent));
        let refusing = REFUSING.with(Rc::clone);
        let new = HookRefusals::of(&rules(2));
        let taken: Listened<Element> = if takes {
            refusing.take(new)
        } else {
            // One that answers and goes on judging by the old.
            Refusing::new(HookRefusals::of(&rules(1))).take(new)
        };
        recorder.send(Route::CallbackToRoot, content(&Item::Delivered(taken)))
    });
    let told = front_focused(&mut threads);
    assert_eq!(told.len(), usize::from(takes));
    for (written, sent) in (2..).zip(std::iter::once(taken).chain(told)) {
        threads.take(MAIN, sent);
        threads.on(MAIN, move |recorder| recorder.pipe_send(to_core(written)));
    }
    memory.log().unwrap()
}

/// A listener's restored hook thread judges by its root's rules, and by those it takes
/// from the next callback on alone: the same event is refused before and told after,
/// each as in the log and each by its generation. A log whose hook thread said it took
/// them and went on refusing by the old departs.
#[test]
fn the_hook_thread_refuses_by_what_it_took_last() {
    let replay = replayed(around_a_reload(true));
    assert_eq!(replay.judge.misses, Vec::<String>::new());
    assert_eq!(replay.judge.departures, Vec::<String>::new());
    assert_eq!(replay.from_recorded, 0);
    let [both, taken, told] = replay.written.as_slice() else {
        panic!("{:?}", replay.written);
    };
    assert_eq!(both["RulesInUse"], serde_json::json!([2, 1]));
    assert_eq!(taken["RulesInUse"], serde_json::json!([2, 2]));
    assert_eq!(told["Event"]["rules"], 2);
    assert_eq!(
        told["Event"]["tell"]["WinEvent"]["event"],
        serde_json::to_value(WinEvent::Focus).unwrap()
    );

    let judge = replayed(around_a_reload(false)).judge;
    assert_ne!(judge, Judge::default());
}

/// The place of the listener's message `place` to Core.
fn to_core(place: u32) -> PipePlace {
    PipePlace {
        pipe: PipeId {
            child: LISTENER,
            dir: Dir::ToCore,
        },
        place: NonZeroU32::new(place).unwrap(),
    }
}
