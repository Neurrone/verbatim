//! The frames Core's shell posts the control plane as it applies an effect: an
//! utterance's as it is said, with its place among what the plane sends one
//! client, an entry's as its job starts, and an outpost's end.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use verbatim_control::client::Client;
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_core::{ControlInput, Effect, Idleness, Input, Saying, Sounded, Span, Tell};
use verbatim_model::{CallerUtteranceId, Earcon, Pid, TraceId, UtteranceId};
use verbatim_protocol::cause::{Began, Cause};
use verbatim_protocol::path::Unsaid;
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::{ProcessRun, Time};
use verbatim_recording::recorder::testing::by;
use verbatim_settings::Rendering;

use super::control_tests::{reducer, shell, starting_shell, taken};
use super::{CoreShell, Devices};
use crate::Shell as _;
use crate::windows::System;

/// How long a test waits for a frame before it fails.
const BOUND: Duration = Duration::from_secs(5);

/// When the key was pressed.
const PRESSED: Time = Time(5_000_000);

fn trace() -> TraceId {
    "core-1:17".parse().expect("a trace id")
}

/// Core says `text` as utterance `id`, for a trace begun as `began`.
fn say(id: CallerUtteranceId, text: &str, began: Began) -> Saying {
    let cause = Cause::new(trace(), began, Time(5_000_100));
    let ran = (Time(5_000_100), Time(5_000_100));
    let unsaid = Unsaid::fixture(cause, ran, (0, 0, (0, 0, 0)), (0, 0), [0; 4]);
    Saying::fixture(id, text, Rendering::fixture(), unsaid)
}

fn apply<D: Devices>(shell: &mut CoreShell<System, D>, effect: Effect) {
    let mut inline = Vec::new();
    let now = crate::tests::now();
    let applied = shell.apply(effect, now, &by(), &mut inline);
    applied.expect("Core goes on");
    assert!(inline.is_empty(), "{inline:?}");
}

/// A client of the shell serving `pipe`, subscribed to speech.
fn heard(pipe: &str) -> Client {
    let mut client = Client::connect_pipe_named(pipe).expect("the client connects");
    client
        .request(Request::SubscribeSpeech)
        .expect("subscribed");
    client
}

/// What a client of the shell serving `pipe`, subscribed to events, is sent.
fn events(pipe: &str) -> Receiver<Frame> {
    let mut client = Client::connect_pipe_named(pipe).expect("the client connects");
    let subscribed = client.request(Request::SubscribeEvents);
    let subscribed = subscribed.expect("subscribed");
    let ok = matches!(&subscribed, Frame::Reply { payload, .. } if *payload == ReplyPayload::Ok);
    assert!(ok, "{subscribed:?}");
    sent(client)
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
    let (mut shell, pipe) = starting_shell();
    let sent = sent(heard(&pipe));
    // Its theme has no sound file, so an event's words are said.
    shell.facts.renderer = verbatim_speech::Renderer::builtin();
    let first = CallerUtteranceId::FIRST;
    let second = UtteranceId(first.id().0 + 1).caller().expect("Core's");
    apply(
        &mut shell,
        Effect::Say(say(first, "one", Began::Key(PRESSED))),
    );
    apply(
        &mut shell,
        Effect::Say(say(second, "two", Began::Core(PRESSED))),
    );
    let browses = Sounded::fixture(Earcon::BrowseMode, trace());
    apply(&mut shell, Effect::Play(browses));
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
    let (mut shell, pipe) = shell();
    let sent = sent(heard(&pipe));
    let began = Began::Core(PRESSED);
    let id = CallerUtteranceId::FIRST;
    let unsaid = say(id, "", began).unsaid();
    let mut rendering = Rendering::fixture();
    rendering.spelling.say_cap_for_capitals = true;
    let capital = [Span::character('A')];
    let saying = Saying::fixture(id, capital, rendering, unsaid);
    apply(&mut shell, Effect::Say(saying));
    assert_eq!(next(&sent), (id.id(), Some(("cap A".to_owned(), None))));
}

/// A client answered that Core is idle has been sent the frame of every
/// utterance said before the answer.
#[test]
fn an_idle_answer_follows_the_frame_of_all_said_before_it() {
    let (mut shell, pipe) = shell();
    let mut client = heard(&pipe);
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
        apply(&mut shell, Effect::Say(say(id, text, Began::Key(PRESSED))));
        id = UtteranceId(id.id().0 + 1).caller().expect("Core's");
    }
    // What `Effect::Answer` does for an idle wait.
    reply.answer(Idleness::Idle);
    // Each utterance's frame, then the answer.
    let mut said = Vec::new();
    let answered = loop {
        let frame = sent.recv_timeout(BOUND).expect("a frame in time");
        if let Frame::SpeechQueued { text, .. } = frame {
            said.push(text);
        } else {
            break frame;
        }
    };
    let Frame::Reply { payload, .. } = answered else {
        panic!("a reply: {answered:?}");
    };
    assert_eq!(payload, ReplyPayload::Idle);
    assert_eq!(said, ["one", "two", "three"]);
}

/// An outpost's end is posted once to the plane, which writes it to an
/// event subscriber.
#[test]
fn an_outposts_end_reaches_an_event_subscriber() {
    let (mut shell, pipe) = shell();
    let sent = events(&pipe);
    let program = ProcessRun {
        pid: Pid::of::<40>(),
        created: 30_000,
    };
    let end = ChildEnd::Deliberate(ReaderEnd::ProgramGone);
    apply(&mut shell, Effect::Tell(Tell::OutpostEnded(program, end)));
    assert_eq!(
        sent.recv_timeout(BOUND).expect("the outpost's end in time"),
        Frame::OutpostEnded { program, end }
    );
}

/// An entry's start is posted once to the plane, which writes it to an event
/// subscriber with every field.
#[test]
fn an_entrys_start_reaches_an_event_subscriber() {
    use verbatim_control::protocol::JobPlace;
    use verbatim_core::Started;
    use verbatim_model::WindowHandle;
    use verbatim_protocol::peer::{EventKind, NoAnswer, ProcessKey, ServedBy, Time};

    let (mut shell, pipe) = shell();
    let sent = events(&pipe);
    let program = ProcessKey::Unopenable(Pid::of::<40>());
    let served = ServedBy::Process(program);
    let window = WindowHandle::of::<9>();
    let why = NoAnswer::Gone;
    let trace: TraceId = "listener-1.1:7".parse().expect("a trace id");
    let kind = EventKind::UiaFocus;
    let rows = [
        (
            Some(kind),
            JobPlace::Window {
                served_by: served,
                window,
            },
        ),
        (None, JobPlace::Program(program)),
        (Some(kind), JobPlace::WindowUnread { program, why }),
        (None, JobPlace::Nowhere),
    ];
    for (event, place) in rows {
        let started = Started::fixture((trace, Time(5)), "a job", event, place);
        let effect = Effect::Tell(Tell::Started(started));
        assert_eq!(effect.trace(), Some(trace));
        apply(&mut shell, effect);
        assert_eq!(
            sent.recv_timeout(BOUND).expect("the job's start in time"),
            Frame::JobStarted {
                trace_id: trace,
                at: Time(5),
                job: "a job".to_owned(),
                event: event.map(|_| "UI Automation focus".to_owned()),
                place,
            }
        );
    }
}
