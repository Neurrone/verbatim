//! The two requests of a recording.

use super::*;

/// A recording's start, with a video or without, and its stop are forwarded to
/// Core.
#[test]
fn a_recordings_start_and_stop_are_forwarded() {
    let rig = Rig::new();
    let mut client = rig.client();
    let start = |video| Request::StartRecording {
        folder: "C:\\r".into(),
        video,
    };
    for (id, asked) in [(2, true), (3, false)] {
        client.send(id, start(asked));
        let Forwarded::StartRecording {
            folder,
            video,
            reply,
        } = rig.forwarded()
        else {
            panic!("a start is forwarded");
        };
        assert_eq!((folder.as_str(), video), ("C:\\r", asked));
        reply.answer(Answer::Reply(ReplyPayload::Ok));
        client.frame();
    }
    client.send(4, Request::StopRecording);
    let Forwarded::StopRecording(reply) = rig.forwarded() else {
        panic!("a stop is forwarded");
    };
    reply.answer(Answer::Error("why".into()));
    let refused = client.frame();
    assert!(matches!(refused, Frame::Error { to: 4, .. }), "{refused:?}");
}
