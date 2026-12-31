//! What the plane keeps of speech: the synthesizer that runs, and the last
//! finished latency records.

use super::*;
use crate::protocol::{LatencyRecord, LatencyStage, LatencyStageKind};

/// A status reply names no synthesizer before speech has started, and the
/// one the plane was last told, after.
#[test]
fn a_status_reply_carries_the_active_synthesizer_once_speech_has_started() {
    let rig = Rig::new();
    let mut client = rig.client();
    let core_status = || CoreStatus {
        pid: Pid::of::<1>(),
        version: "v".into(),
        outposts: Vec::new(),
        ready: true,
    };
    let status = |active_synth: Option<&str>| StatusInfo {
        pid: Pid::of::<1>(),
        version: "v".into(),
        active_synth: active_synth.map(str::to_owned),
        outposts: Vec::new(),
        ready: true,
    };
    for (id, synth) in [(2, None), (3, Some("espeak")), (4, Some("onecore"))] {
        if let Some(synth) = synth {
            let inbox = rig.plane.inbox();
            inbox.synthesizer(synth.to_owned()).expect("posted");
        }
        client.send(id, Request::Status);
        let Asked::Read(Read::Status(reply)) = rig.asked() else {
            panic!("the status is forwarded");
        };
        reply.answer(Answer::Status(core_status()));
        assert_eq!(
            client.frame(),
            Frame::Reply {
                to: id,
                payload: ReplyPayload::Status(status(synth)),
            }
        );
    }
}

/// A finished record of the listener's trace `number`.
fn record(number: u64) -> LatencyRecord {
    let trace = format!("listener-1.1:{number}");
    LatencyRecord {
        trace_id: trace.parse().expect("a trace id"),
        began_at: Time(1),
        speech_queued_at: Time(5),
        audio_started_at: Time(9),
        waited_us: Some(2),
        stages: vec![LatencyStage {
            kind: LatencyStageKind::Reads { calls: 3 },
            duration_us: 4,
        }],
    }
}

/// What `client`'s request `id` for the last `last_n` records is answered.
fn latency(client: &mut Client, id: u64, last_n: u32) -> Vec<LatencyRecord> {
    client.send(id, Request::Latency { last_n });
    let Frame::Reply {
        to,
        payload: ReplyPayload::Latency(records),
    } = client.frame()
    else {
        panic!("a latency reply");
    };
    assert_eq!(to, id);
    records
}

/// The last hundred finished records are kept, and are given newest first, each
/// whole, as many as are asked for; none before the first. Core is asked
/// nothing.
#[test]
fn the_last_hundred_finished_are_given_newest_first() {
    let rig = Rig::new();
    let mut client = rig.client();
    assert_eq!(latency(&mut client, 2, 3), []);
    for number in 1..=101 {
        rig.plane.inbox().latency(record(number)).expect("posted");
    }
    assert_eq!(latency(&mut client, 3, 0), []);
    assert_eq!(latency(&mut client, 4, 2), [record(101), record(100)]);
    let all: Vec<LatencyRecord> = (2..=101).rev().map(record).collect();
    assert_eq!(latency(&mut client, 5, 100), all);
    assert_eq!(latency(&mut client, 6, u32::MAX), all);
    rig.nothing_forwarded_before(&mut client, 7);
}
