//! The frames Core's shell posts the control plane as it applies an effect: an
//! utterance's as it is said, with its place among what the plane sends one
//! client, and an entry's as its job starts.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use verbatim_config::SpellingConfig;
use verbatim_control::client::Client;
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_core_rewrite::{ControlInput, Effect, Idleness, Input, Span, Unsaid};
use verbatim_model::{CallerUtteranceId, Earcon, KeySeq, Pid, TraceId, UtteranceId};
use verbatim_protocol::cause::{Began, Cause, SeenKey};
use verbatim_protocol::peer::Time;
use verbatim_recording::recorder::testing::by;

use super::CoreShell;
use super::control_tests::{Noting, reducer, shell, starting_shell, taken};
use crate::Shell as _;
use crate::windows::System;

/// How long a test waits for a frame before it fails.
const BOUND: Duration = Duration::from_secs(10);

/// When the key was pressed.
const PRESSED: Time = Time(5_000_000);

fn trace() -> TraceId {
    "core-1:17".parse().expect("a trace id")
}

/// Core says `text` as utterance `id`, for a trace begun as `began`.
fn say(id: CallerUtteranceId, text: &str, began: Began) -> Effect {
    let cause = Cause::new(trace(), began, Time(5_000_100));
    let ran = (Time(5_000_100), Time(5_000_100));
    let unsaid = Unsaid::fixture(cause, ran, (0, 0, (0, 0, 0)), (0, 0), [0; 4]);
    let (key, spelling) = (KeySeq::new(1), SpellingConfig::default());
    Effect::Say(id, key, text.into(), spelling, unsaid, SeenKey::NoneYet)
}

fn apply(shell: &mut CoreShell<System, Noting>, effect: Effect) {
    let mut inline = Vec::new();
    let now = crate::tests::now();
    let applied = shell.apply(effect, now, None, &by(), &mut inline);
    applied.expect("Core goes on");
    assert!(inline.is_empty(), "{inline:?}");
}

/// A shell whose devices start each utterance as they are handed it, and a
/// client subscribed to speech.
fn heard() -> (CoreShell<System, Noting>, Client) {
    let (shell, pipe) = starting_shell();
    let mut client = Client::connect_pipe_named(&pipe).expect("the client connects");
    client
        .request(Request::SubscribeSpeech)
        .expect("subscribed");
    (shell, client)
}

/// What `client` is sent from now on, read on a thread of its own, so that a
/// frame that never comes fails the test at its bound.
fn sent(mut client: Client) -> Receiver<Frame> {
    let (tell, told) = channel();
    std::thread::spawn(move || {
        while let Ok(frame) = client.next_frame() {
            if tell.send(frame).is_err() {
                return;
            }
        }
    });
    told
}

/// The next frame but for its times: each utterance's queueing with its text
/// and its event's time, or its start.
fn next(sent: &Receiver<Frame>) -> (UtteranceId, Option<(String, Option<Time>)>) {
    let frame = sent.recv_timeout(BOUND).expect("a frame in time");
    if let Frame::SpeechStarted { utterance, .. } = frame {
        return (utterance, None);
    }
    let Frame::SpeechQueued {
        utterance,
        trace_id,
        text,
        event_observed_at,
        ..
    } = frame
    else {
        panic!("a speech frame: {frame:?}");
    };
    assert_eq!(trace_id, trace());
    (utterance, Some((text, event_observed_at)))
}

/// Each utterance's frame is sent ahead of its start, though it starts as it
/// is handed on, with the time of its key; what no key or event caused, an
/// event's words among it, has none.
#[test]
fn an_utterances_frame_comes_before_its_start_with_its_keys_time() {
    let (mut shell, client) = heard();
    let sent = sent(client);
    // Its theme has no sound file, so an event's words are said.
    shell.renderer = verbatim_speech::Renderer::builtin();
    let first = CallerUtteranceId::FIRST;
    let second = UtteranceId(first.id().0 + 1).caller().expect("Core's");
    apply(&mut shell, say(first, "one", Began::Key(PRESSED)));
    apply(&mut shell, say(second, "two", Began::Core(PRESSED)));
    apply(&mut shell, Effect::Play(Earcon::BrowseMode, trace()));
    let said = |text: &str, observed| Some((text.to_owned(), observed));
    assert_eq!(next(&sent), (first.id(), said("one", Some(PRESSED))));
    assert_eq!(next(&sent), (first.id(), None));
    assert_eq!(next(&sent), (second.id(), said("two", None)));
    assert_eq!(next(&sent), (second.id(), None));
    let (words, queued) = next(&sent);
    assert_eq!(
        (words.caller(), queued.map(|(_, at)| at)),
        (None, Some(None))
    );
    assert_eq!(next(&sent), (words, None));
}

/// Core's settings for characters reach what is said with its words.
#[test]
fn what_is_said_is_worded_by_the_settings_core_gives_with_it() {
    let (mut shell, client) = heard();
    let sent = sent(client);
    let began = Began::Core(PRESSED);
    let Effect::Say(id, key, _, spelling, unsaid, last) = say(CallerUtteranceId::FIRST, "", began)
    else {
        panic!("a thing said");
    };
    let spelling = SpellingConfig {
        say_cap_for_capitals: true,
        ..spelling
    };
    let capital = vec![Span::character('A')].into();
    apply(
        &mut shell,
        Effect::Say(id, key, capital, spelling, unsaid, last),
    );
    assert_eq!(next(&sent), (id.id(), Some(("cap A".to_owned(), None))));
}

/// A client answered that Core is idle has been sent the frame of every
/// utterance said before the answer.
#[test]
fn an_idle_answer_follows_the_frame_of_all_said_before_it() {
    let (mut shell, mut client) = heard();
    let waits = Request::AwaitIdle {
        after_input: None,
        timeout_us: 250_000,
    };
    client.send(waits).expect("sent");
    let sent = sent(client);
    let mut inputs = taken(&mut shell, &reducer());
    let Some(Input::Control(ControlInput::AwaitIdle { reply, within, .. })) = inputs.pop() else {
        panic!("an idle wait");
    };
    assert_eq!(within, Duration::from_millis(250));
    let mut id = CallerUtteranceId::FIRST;
    for text in ["one", "two", "three"] {
        apply(&mut shell, say(id, text, Began::Key(PRESSED)));
        id = UtteranceId(id.id().0 + 1).caller().expect("Core's");
    }
    // What `Effect::Answer` does for an idle wait.
    reply.answer(Idleness::Idle);
    // Each utterance's frame, but for its start's, then the answer.
    let mut said = Vec::new();
    let answered = loop {
        let frame = sent.recv_timeout(BOUND).expect("a frame in time");
        if let Frame::SpeechQueued { text, .. } = frame {
            said.push(text);
        } else if !matches!(frame, Frame::SpeechStarted { .. }) {
            break frame;
        }
    };
    let Frame::Reply { payload, .. } = answered else {
        panic!("a reply: {answered:?}");
    };
    assert_eq!(payload, ReplyPayload::Idle);
    assert_eq!(said, ["one", "two", "three"]);
}

/// An entry's start is posted once to the plane, which writes it to an event
/// subscriber with every field.
#[test]
fn an_entrys_start_reaches_an_event_subscriber() {
    use verbatim_control::protocol::JobPlace;
    use verbatim_core_rewrite::{Started, StartedPlace};
    use verbatim_model::WindowHandle;
    use verbatim_protocol::peer::{EventKind, NoAnswer, ProcessKey, ServedBy, Time};

    let (mut shell, pipe) = shell();
    let mut client = Client::connect_pipe_named(&pipe).expect("the client connects");
    client
        .request(Request::SubscribeEvents)
        .expect("subscribed");
    let program = ProcessKey::Unopenable(Pid::of::<40>());
    let served = ServedBy::Process(program);
    let window = WindowHandle::of::<9>();
    let why = NoAnswer::Gone;
    let trace: TraceId = "listener-1.1:7".parse().expect("a trace id");
    let kind = EventKind::UiaFocus;
    let rows = [
        (
            Some(kind),
            StartedPlace::Window {
                program: served,
                window,
            },
            JobPlace::Window {
                served_by: served,
                window,
            },
        ),
        (
            None,
            StartedPlace::Program(program),
            JobPlace::Program(program),
        ),
        (
            Some(kind),
            StartedPlace::WindowUnread { program, why },
            JobPlace::WindowUnread { program, why },
        ),
        (None, StartedPlace::Nowhere, JobPlace::Nowhere),
    ];
    for (event, place, written) in rows {
        let started = Started::fixture((trace, Time(5)), "a job", event, place);
        let effect = Effect::Started(started);
        assert_eq!(
            verbatim_core_shell_logic::effects::trace_of(&effect),
            Some(trace)
        );
        let mut inline = Vec::new();
        shell
            .apply(effect, crate::tests::now(), None, &by(), &mut inline)
            .expect("Core goes on");
        assert!(inline.is_empty());
        assert_eq!(
            client.next_frame().expect("a frame"),
            Frame::JobStarted {
                trace_id: trace,
                at: Time(5),
                job: "a job".to_owned(),
                event: event.map(|_| "UI Automation focus".to_owned()),
                place: written,
            }
        );
    }
}
