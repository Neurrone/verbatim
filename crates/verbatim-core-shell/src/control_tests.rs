//! Core's shell and the control plane, over a real pipe of each test's own:
//! a request forwarded to Core's thread, taken between two steps, and
//! answered through its token.

use std::thread::JoinHandle;
use std::time::Duration;

use verbatim_control::client::Client;
use verbatim_control::plane::ABANDONED;
use verbatim_control::protocol::{
    Frame, OutpostState, OutpostStatus, Program, ReplyPayload, Request, StatusInfo,
};
use verbatim_core_rewrite::{ControlInput, Effect, HarnessNumber, Idleness, Input, Reducer};
use verbatim_model::peer::end::{ChildEnd, ReaderEnd};
use verbatim_model::peer::{ProcessRun, Time};
use verbatim_model::{Pid, ReaderSettings, WindowHandle};
use verbatim_process::arguments::OutpostOptions;
use verbatim_process::held::IgnoredProcesses;

use crate::harness::{Fault, ReadyEvent};
use crate::launch::Launcher;
use crate::shell::{CoreShell, Detached, Unstarted, Watched, test_pipe};
use crate::windows::Windows;
use crate::{Shell, Taken};

/// How long a test waits for what it is owed before it fails.
const BOUND: Duration = Duration::from_secs(10);

struct NoWindows;

impl Windows for NoWindows {
    fn hung(&self, _: WindowHandle) -> bool {
        false
    }

    fn in_use(&self) -> Option<verbatim_core_rewrite::InUse> {
        None
    }
}

fn start(pipe: &str) -> Result<CoreShell<NoWindows, Detached>, Unstarted> {
    let launcher = Launcher::beside(&std::env::temp_dir(), OutpostOptions::default(), Vec::new());
    let control = (pipe, ReadyEvent::Unnamed);
    CoreShell::start(
        launcher,
        IgnoredProcesses::default(),
        NoWindows,
        control,
        (Watched::unwatched().0, Fault::None),
        Detached::attach,
    )
}

/// A shell serving a pipe of the test's own, and that pipe's name.
fn shell() -> (CoreShell<NoWindows, Detached>, String) {
    let pipe = test_pipe();
    let shell = start(&pipe).expect("the shell starts");
    (shell, pipe)
}

/// A reducer as Core's thread makes it.
fn reducer(shell: &CoreShell<NoWindows, Detached>) -> Reducer {
    let own = ProcessRun {
        pid: Pid(std::process::id()),
        created: 1,
    };
    Reducer::new(shell.now(), &ReaderSettings::default(), own)
}

/// What Core's thread takes from its next wake, which must come by the
/// bound.
fn taken(shell: &mut CoreShell<NoWindows, Detached>, reducer: &Reducer) -> Vec<Input> {
    let due = Time(shell.now().0 + u64::try_from(BOUND.as_micros()).expect("fits"));
    let woken = shell.wait(Some(due)).expect("the wait");
    assert_eq!(woken.len(), 1, "one item: {woken:?}");
    let woken = woken.into_iter().next().expect("one");
    match shell.take(woken, reducer) {
        Taken::Inputs(inputs) => inputs,
        Taken::Release(released) => panic!("no thread panicked: {released:?}"),
    }
}

/// A client on `pipe` that sends `request` and reads its answer.
fn ask(pipe: &str, request: Request) -> JoinHandle<Frame> {
    let pipe = pipe.to_owned();
    std::thread::spawn(move || {
        let mut client = Client::connect_pipe_named(&pipe).expect("the client connects");
        client.request(request).expect("an answer")
    })
}

/// A second Verbatim's Core fails its start, naming the control pipe.
#[test]
fn a_held_control_pipe_fails_the_start() {
    let (_held, pipe) = shell();
    let refused = start(&pipe).expect_err("the pipe is held");
    assert!(
        matches!(&refused, Unstarted::ControlPipe(error) if error.kind() == std::io::ErrorKind::PermissionDenied),
        "{refused:?}"
    );
}

/// `Status` is read from the reducer's records between two steps, with no
/// input stepped.
#[test]
fn a_status_is_answered_from_the_reducers_records() {
    let (mut shell, pipe) = shell();
    let reducer = reducer(&shell);
    let client = ask(&pipe, Request::Status);
    assert!(taken(&mut shell, &reducer).is_empty());
    let Frame::Reply { payload, .. } = client.join().expect("the client") else {
        panic!("a reply");
    };
    assert_eq!(
        payload,
        ReplyPayload::Status(StatusInfo {
            pid: Pid(std::process::id()),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            active_synth: None,
            // Core's own program's outpost, wanted from the start.
            outposts: vec![OutpostStatus {
                program: Program {
                    pid: Pid(std::process::id()),
                    created_ms: 0,
                },
                state: OutpostState::Starting { outpost: None },
            }],
            ready: false,
        })
    );
}

/// `AwaitIdle` is stepped with a token whose answer is the client's reply,
/// and whose drop answers it abandoned.
#[test]
fn an_idle_wait_is_stepped_and_its_token_answers_the_client() {
    let (mut shell, pipe) = shell();
    let reducer = reducer(&shell);
    for answered in [true, false] {
        let client = ask(
            &pipe,
            Request::AwaitIdle {
                after_input: Some(4),
                timeout_ms: 250,
            },
        );
        let mut inputs = taken(&mut shell, &reducer);
        let Some(Input::Control(ControlInput::AwaitIdle {
            after,
            within,
            reply,
        })) = inputs.pop()
        else {
            panic!("an idle wait");
        };
        assert_eq!(
            (after, within),
            (Some(HarnessNumber::new(4)), Duration::from_millis(250))
        );
        if answered {
            reply.answer(Idleness::Idle);
        } else {
            drop(reply);
        }
        let frame = client.join().expect("the client");
        match (answered, frame) {
            (true, Frame::Reply { payload, .. }) => assert_eq!(payload, ReplyPayload::Idle),
            (false, Frame::Error { message, .. }) => assert_eq!(message, ABANDONED),
            (_, frame) => panic!("{frame:?}"),
        }
    }
}

/// A tree dump is stepped with whether locations are read, and a token
/// whose answer is the client's reply.
#[test]
fn a_tree_dump_is_stepped_and_its_token_answers_the_client() {
    let (mut shell, pipe) = shell();
    let reducer = reducer(&shell);
    let client = ask(&pipe, Request::DumpTree { locations: true });
    let mut inputs = taken(&mut shell, &reducer);
    let Some(Input::Control(ControlInput::DumpTree { locations, reply })) = inputs.pop() else {
        panic!("a tree dump");
    };
    assert!(inputs.is_empty(), "{inputs:?}");
    assert!(locations);
    reply.answer(Err(verbatim_core_rewrite::DumpFailed::NoFocus));
    let Frame::Error { message, .. } = client.join().expect("the client") else {
        panic!("an error");
    };
    assert_eq!(message, "no focus is committed");
}

/// A quit is stepped, and the client is sent nothing.
#[test]
fn a_quit_is_stepped() {
    let (mut shell, pipe) = shell();
    let reducer = reducer(&shell);
    let mut client = Client::connect_pipe_named(&pipe).expect("the client connects");
    client.send(Request::Quit).expect("sent");
    let inputs = taken(&mut shell, &reducer);
    assert!(
        matches!(&inputs[..], [Input::Control(ControlInput::Quit)]),
        "{inputs:?}"
    );
}

/// An outpost's end is posted once to the plane, which writes it to an
/// event subscriber.
#[test]
fn an_outposts_end_reaches_an_event_subscriber() {
    let (mut shell, pipe) = shell();
    let mut client = Client::connect_pipe_named(&pipe).expect("the client connects");
    let subscribed = client
        .request(Request::SubscribeEvents)
        .expect("subscribed");
    assert!(
        matches!(
            subscribed,
            Frame::Reply {
                payload: ReplyPayload::Ok,
                ..
            }
        ),
        "{subscribed:?}"
    );
    let program = ProcessRun {
        pid: Pid(40),
        created: 30_000,
    };
    let end = ChildEnd::Deliberate(ReaderEnd::ProgramGone);
    let mut inline = Vec::new();
    shell.apply(Effect::OutpostEnded(program, end), &mut inline);
    assert!(inline.is_empty());
    assert_eq!(
        client.next_frame().expect("a frame"),
        Frame::OutpostEnded {
            program: Program {
                pid: Pid(40),
                created_ms: 3,
            },
            end,
        }
    );
}

/// Devices that count the error sounds played, and do nothing else.
struct Sounds(std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl crate::shell::Devices for Sounds {
    fn speak(&self, _: crate::speech::SpeechEffect) {}

    fn keys(
        &mut self,
        _: &verbatim_process::overlapped::Completion,
    ) -> Option<Vec<verbatim_input::FromHook>> {
        None
    }

    fn after_speech(&self, answer: verbatim_core_rewrite::IdleAnswer) {
        answer.give();
    }

    fn stop_keys(&mut self) {}

    fn error_sound(&mut self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// An error logged in Core's process, posted to Core's thread as the log's
/// hook posts it, plays the error sound there and steps nothing.
#[test]
fn an_error_logged_plays_the_error_sound_on_cores_thread() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let played = Arc::new(AtomicUsize::new(0));
    let pipe = test_pipe();
    let launcher = Launcher::beside(&std::env::temp_dir(), OutpostOptions::default(), Vec::new());
    let devices = Sounds(Arc::clone(&played));
    let mut shell = CoreShell::start(
        launcher,
        IgnoredProcesses::default(),
        NoWindows,
        (&pipe, ReadyEvent::Unnamed),
        (Watched::unwatched().0, Fault::None),
        |_, _| Ok(devices),
    )
    .expect("the shell starts");
    let own = ProcessRun {
        pid: Pid(std::process::id()),
        created: 1,
    };
    let reducer = Reducer::new(shell.now(), &ReaderSettings::default(), own);
    shell
        .inbox
        .send(crate::shell::Item::ErrorLogged.into())
        .expect("Core's inbox takes it");
    let due = Time(shell.now().0 + u64::try_from(BOUND.as_micros()).expect("fits"));
    let woken = shell.wait(Some(due)).expect("the wait");
    let [woken] = <[_; 1]>::try_from(woken).expect("one item");
    let Taken::Inputs(inputs) = shell.take(woken, &reducer) else {
        panic!("no thread panicked")
    };
    assert!(inputs.is_empty(), "{inputs:?}");
    assert_eq!(played.load(Ordering::Relaxed), 1);
}
