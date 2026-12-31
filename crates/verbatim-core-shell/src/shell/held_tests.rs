//! Work that another program can hold, as Core's shell has it done and as its answers
//! reach Core.

use std::io::Error;
use std::num::NonZeroU32;
use std::sync::mpsc::channel;
use std::time::Duration;

use verbatim_core::{
    ClipboardText, Effect, Held, HeldDone, HeldWork, Input, Posted, ReadClipboard, ShellAct,
};
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::peer::fixtures::request;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Typed};
use verbatim_recording::memory::Memory;
use verbatim_windows_calls::api::{Call, OutsideCall};

use super::tests::{apply, detached, until};
use super::{CoreShell, Detached, ShellStart};
use crate::held::{Reply, start_by};
use crate::windows::System;

/// A piece of held work, of this number.
fn asked(number: u64) -> HeldWork {
    HeldWork::fixture(request(number), Held::ReadClipboard(ReadClipboard(8)))
}

/// The next answer of a held work.
fn answered(shell: &mut CoreShell<System, Detached>) -> (RequestNumber, Option<HeldDone>) {
    until(shell, |input| match input {
        Input::Posted(Posted::Worked { request, done }) => Some((request, done)),
        _ => None,
    })
}

/// What the read of `work` gives, holding `text`.
fn gives(work: Held, text: &str) -> HeldDone {
    match work {
        Held::ReadClipboard(read) => {
            let text = ClipboardText::of(Some(text.to_owned()), read.0);
            read.done(text)
        }
    }
}

/// The live shell does the work that it is handed: whatever the clipboard of this run
/// holds, the read of it answers the work's number, and has a start and an end in the
/// recording.
#[test]
fn the_shell_does_held_work_and_answers_its_number() {
    let memory = Memory::start(LogId::Core {
        generation: NonZeroU32::MIN,
        pid: NonZeroU32::MIN,
    });
    let memory = memory.unwrap();
    let mut shell = detached(ShellStart {
        recorder: memory.recorder,
        ..ShellStart::of_test()
    });
    let inline = apply(&mut shell, Effect::Act(ShellAct::Work(asked(1))));
    assert!(inline.is_empty(), "nothing is answered inline: {inline:?}");
    assert_eq!(answered(&mut shell).0, request(1));
    let lines = memory.log().unwrap().lines;
    let read = Kind::Typed(Typed(Call::Outside(OutsideCall::ReadClipboard)));
    let read = lines.iter().find(|line| line.line.kind == read);
    let read = read.expect("the read's start").n;
    let ends = |kind: &Kind| matches!(kind, Kind::Returned(returned) if returned.call == read);
    assert!(lines.iter().any(|line| ends(&line.line.kind)));
}

/// Work that hangs holds no other, and work that failed is answered so: each answer
/// has its own work's number, whichever comes first.
#[test]
fn work_that_hangs_holds_no_other() {
    let mut shell = detached(ShellStart::of_test());
    let (frees, hangs) = channel();
    let hung = move |work| {
        let text: &str = hangs
            .recv_timeout(Duration::from_secs(10))
            .expect("the test frees it");
        Ok(gives(work, text))
    };
    start_by(hung, asked(1), shell.inbox.outside());
    start_by(
        |_| Err(Error::other("refused")),
        asked(2),
        shell.inbox.outside(),
    );
    assert_eq!(answered(&mut shell), (request(2), None));
    frees.send("text").expect("it waits");
    let read = HeldDone::ReadClipboard(ClipboardText::Whole("text".to_owned()));
    assert_eq!(answered(&mut shell), (request(1), Some(read)));
}

/// A thread that cannot start drops the work's reply, which answers that it failed.
#[test]
fn work_whose_thread_cannot_start_is_answered_as_failed() {
    let mut shell = detached(ShellStart::of_test());
    let reply = Reply::new(shell.inbox.outside(), request(4));
    // More stack than a process has addresses.
    let threads = std::thread::Builder::new().stack_size(usize::MAX >> 1);
    let ((), log) = verbatim_test_log::logged(|| {
        crate::short_lived::start_by(threads, "no stack", move || {
            drop(reply);
            panic!("it cannot start");
        });
    });
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(answered(&mut shell), (request(4), None));
}
