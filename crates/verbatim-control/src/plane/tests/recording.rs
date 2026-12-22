//! The two requests of a recording.

use super::super::serving::VIDEO_REFUSED;
use super::*;

/// A recording's start and its stop are forwarded to Core. A start with a video
/// is an error, and the connection serves the next request.
#[test]
fn a_recordings_start_and_stop_are_forwarded_but_no_video() {
    let rig = Rig::new();
    let mut client = rig.client();
    let start = |video| Request::StartRecording {
        folder: "C:\\r".into(),
        video,
    };
    client.send(2, start(true));
    client.send(3, start(false));
    let refused = client.frame();
    assert!(
        matches!(&refused, Frame::Error { to: 2, message } if message == VIDEO_REFUSED),
        "{refused:?}"
    );
    let Forwarded::StartRecording { folder, reply } = rig.forwarded() else {
        panic!("a start is forwarded");
    };
    assert_eq!(folder, "C:\\r");
    reply.answer(Answer::Reply(ReplyPayload::Ok));
    client.frame();
    client.send(4, Request::StopRecording);
    let Forwarded::StopRecording(reply) = rig.forwarded() else {
        panic!("a stop is forwarded");
    };
    reply.answer(Answer::Error("why".into()));
    let refused = client.frame();
    assert!(matches!(refused, Frame::Error { to: 4, .. }), "{refused:?}");
}
