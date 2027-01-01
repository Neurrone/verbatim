//! The table by itself, with no reducer behind it.

use std::sync::mpsc::channel;

use verbatim_protocol::peer::fixtures::{RUN, TRACE, request, window};
use verbatim_protocol::peer::{
    Outcome, PeerGeneration, ProcessKey, RequestNumber, Time, Unanswered,
};

use super::out::Out;
use super::{
    Backlog, Ended, Ending, Given, Gone, Halt, Owner, Replied, Reply, RunRequests, Unsent,
};
use crate::machinery::jobs::tickets::{Timed, Timers};
use crate::machinery::processes::links::Paired;
use crate::machinery::saved::round_trip;

/// The run asked.
fn run() -> PeerGeneration {
    PeerGeneration(request(1))
}

/// The ping `number`, about window `handle`, until `due`.
fn unsent(timers: &mut Timers, number: u64, handle: u64, due: u64) -> Unsent {
    let number = request(number);
    let mut out = Out::new(Owner::Ping(run()), Time(0), TRACE);
    out.program = Some(ProcessKey::Run(RUN));
    out.window = Some(window(handle));
    out.due = Some(timers.at(Time(due), Timed::Request(number)));
    let ask = Paired::UnassignedPing;
    Unsent {
        number,
        deadline: Some(Time(due)),
        ask,
        out,
    }
}

/// A run whose first ping, request 2, has ended, with the requests
/// `numbers` out to it, each about the window of its number.
fn out(timers: &mut Timers, numbers: &[u64]) -> RunRequests {
    let ping = (request(2), Paired::UnassignedPing);
    let (mut requests, _) = RunRequests::of(run(), ping, Time(9), (TRACE, Time(0)));
    drop(requests.end(request(2), Ending::NotWritten));
    for number in numbers {
        let _ = requests.send(unsent(timers, *number, *number, 9), Time(5));
    }
    requests
}

fn timers() -> Timers {
    Timers::new(channel().0)
}

/// Which request ended, and why it has no answer.
fn halted(ended: Ended) -> (RequestNumber, Halt) {
    let Given::Ping(_, reply) = ended.given else {
        panic!("each is a ping");
    };
    (ended.number, reply.expect_err("none is answered"))
}

#[test]
fn a_request_ends_once_and_the_others_stay() {
    let mut requests = out(&mut timers(), &[3, 4]);
    let ended = requests.end(request(3), Ending::Withdrawn);
    assert_eq!(ended.map(halted), Some((request(3), Halt::Withdrawn)));
    assert!(requests.end(request(3), Ending::TimedOut).is_none());
    assert!(!requests.let_go(request(3)));
    let left: Vec<_> = requests.unended().map(|each| each.number).collect();
    assert_eq!(left, [request(4)]);
}

#[test]
fn an_answer_ends_its_request_alone_and_says_who_gave_it() {
    let mut requests = out(&mut timers(), &[3, 4]);
    let spent = verbatim_protocol::peer::fixtures::ended(request(3), Outcome::NotThere).spent;
    let ended = requests
        .answered(request(3), spent, Outcome::Result(Replied::Idle))
        .expect("it is out");
    assert_eq!(ended.answered.map(|(by, _)| by), Some(run()));
    assert!(matches!(
        ended.given,
        Given::Ping(_, Reply::Ok(Replied::Idle))
    ));
    let again = requests.answered(request(3), spent, Outcome::Refused);
    assert!(again.is_none());
    assert_eq!(requests.take_cancels(), []);
    let left = requests.reader_gone(Gone::Reader).map(halted);
    let ended = Halt::Unanswered(Unanswered::ReaderEnded);
    assert_eq!(Vec::from_iter(left), [(request(4), ended)]);
}

#[test]
fn a_waiting_request_is_sent_with_its_deadline_after_a_restore_too() {
    let mut timers = timers();
    let mut waiting = Backlog::default();
    for number in [3, 4, 5] {
        waiting.push(unsent(&mut timers, number, 1, number * 10));
    }
    assert!(waiting.let_go(request(3)));
    assert!(!waiting.let_go(request(3)));
    let waiting = round_trip(&waiting);
    assert!(waiting.unended().all(|each| each.due.is_some()));
    let mut requests = out(&mut timers, &[]);
    let sent = waiting.into_unsent().into_iter().map(|unsent| {
        let sent = requests.send(unsent, Time(7));
        (sent.head.number, sent.head.deadline)
    });
    assert_eq!(
        Vec::from_iter(sent),
        [(request(4), Some(Time(40))), (request(5), Some(Time(50)))]
    );
}
