//! The built-in modules read again by the loader's thread, as Core's shell has it
//! read them and takes what it read.

use std::convert::Infallible;
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use verbatim_core::{
    Answered, BuiltInModules, ControlInput, Effect, Exit, Input, Leaving, ModulesTicket,
    NotReloaded, ReloadOf, Reply, ShellAct,
};
use verbatim_core_shell_logic::modules::LoadedModules;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Sent};
use verbatim_recording::memory::Memory;
use verbatim_windows_calls::api::{FilesApi, FilesObjects, FolderRead, Misses};
use verbatim_windows_calls::start::FileRead;
use verbatim_windows_calls::utf16::Utf16;

use super::tests::{apply, detached, detached_into, until};
use super::{CoreShell, Detached, ShellStart};
use crate::loader::{Loader, Reply as LoaderReply, UNFINISHED};
use crate::windows::System;

/// What the shell takes from the loader of a read asked of it.
fn read(shell: &mut CoreShell<System, Detached>) -> BuiltInModules {
    until(shell, |input| match input {
        Input::ModulesRead(_, modules) => Some(modules),
        _ => None,
    })
}

/// A disk whose folder's listing does as the test says.
struct Lists<F>(F);

impl<F> Misses for Lists<F> {
    type Miss = Infallible;
}

impl<F> FilesObjects for Lists<F> {
    type Blob = Vec<u8>;
}

impl<F: FnMut() -> FolderRead> FilesApi for Lists<F> {
    fn read(&mut self, _: &Utf16) -> Result<FileRead<Vec<u8>>, Infallible> {
        panic!("no file is listed")
    }

    fn list(&mut self, _: &Utf16) -> Result<FolderRead, Infallible> {
        Ok((self.0)())
    }
}

/// What Core takes of the modules is what its line holds of them, once the
/// replay has read that back.
#[test]
#[expect(clippy::disallowed_methods, reason = "the test makes its own files")]
fn what_is_read_is_written_and_reads_back_as_the_same() {
    let folder = verbatim_test_temp::TempFolder::new("core-shell-loader");
    for (name, text) in [
        ("Good", "applications = [\"notepad\"]\n"),
        ("Bad", "applications = 3\n"),
    ] {
        let module = folder.join("extensions").join("builtin").join(name);
        std::fs::create_dir_all(&module).expect("a module's folder");
        std::fs::write(module.join("module.toml"), text).expect("a module's file");
    }
    let one = std::num::NonZeroU32::MIN;
    let core = LogId::Core {
        pid: one,
        generation: one,
    };
    let memory = Memory::start(core).expect("a memory recorder");
    let mut shell = detached_into(memory.recorder);
    shell.loader = Loader::new(folder.to_path_buf());
    assert!(
        apply(
            &mut shell,
            Effect::Act(ShellAct::ReadModules(ModulesTicket::fixture()))
        )
        .is_empty()
    );
    let taken = read(&mut shell);
    let BuiltInModules::Listed(modules) = &taken else {
        panic!("{taken:?}");
    };
    let loaded: Vec<_> = modules
        .iter()
        .map(|read| (read.folder(), read.outcome().is_ok()))
        .collect();
    assert_eq!(loaded, [("Bad", false), ("Good", true)]);
    let lines = memory.log().expect("the log loads").lines;
    let calls = lines.iter().filter_map(|line| match &line.line.kind {
        Kind::Typed(call) => Some(call.0.kind()),
        _ => None,
    });
    let calls: Vec<_> = calls.filter(|call| call.starts_with("files")).collect();
    assert_eq!(calls, ["files list", "files read", "files read"]);
    let mut written = lines.into_iter().filter_map(|line| match line.line.kind {
        Kind::Send(Sent::Hand { item, .. }) => {
            let item: serde_json::Value = serde_json::from_str(item.text()).expect("JSON");
            item.pointer("/ModulesRead/modules").cloned()
        }
        _ => None,
    });
    let line = written.next().expect("its line");
    assert!(written.next().is_none(), "it is answered once");
    let back: LoadedModules = serde_json::from_value(line).expect("it reads back");
    assert_eq!(back.into_built_in(), taken);
}

/// A reload whose files could not be read is answered with why, once, and Core's
/// next turns ask for no other read; another reload does.
#[test]
fn a_failed_read_is_answered_once_and_not_tried_again() {
    let mut shell = detached(ShellStart::of_test());
    let mut reducer = super::control_tests::reducer();
    let (answers, answered) = mpsc::channel();
    // Steps Core by `input` and does what it asks: how many reads it asked.
    let mut steps = |shell: &mut _, input| {
        let mut reads = 0;
        for effect in reducer.step(input, crate::tests::now()).into_effects() {
            reads += usize::from(matches!(effect, Effect::Act(ShellAct::ReadModules(_))));
            apply(shell, effect);
        }
        reads
    };
    for _ in 0..2 {
        let answers = answers.clone();
        let reload = Input::Control(ControlInput::ReloadRules {
            of: ReloadOf::All,
            reply: Reply::new(move |answer| drop(answers.send(answer))),
        });
        assert_eq!(steps(&mut shell, reload), 1);
        let read = until(&mut shell, |input| {
            matches!(input, Input::ModulesRead(..)).then_some(input)
        });
        assert_eq!(steps(&mut shell, read), 0);
        for _ in 0..3 {
            assert_eq!(steps(&mut shell, Input::Time), 0);
        }
        let Ok(Answered::Given(Err(NotReloaded::Unread(reason)))) = answered.try_recv() else {
            panic!("the reload failed");
        };
        assert_ne!(reason, "");
        assert!(answered.try_recv().is_err(), "it is answered once");
    }
}

/// A reply dropped unanswered, as by a thread that could not start, answers as a
/// folder that could not be read.
#[test]
fn a_reply_dropped_unanswered_answers_as_failed() {
    let mut shell = detached(ShellStart::of_test());
    drop(LoaderReply::new(
        shell.inbox.outside(),
        ModulesTicket::fixture(),
    ));
    let unfinished = BuiltInModules::Unlisted(UNFINISHED.to_owned());
    assert_eq!(read(&mut shell), unfinished);
}

/// Names the process that [`a_read_that_never_ends_holds_no_exit`] starts.
const STUCK: &str = "VERBATIM_TEST_STUCK_LOADER";

/// Core quits while a read of the modules is stuck, waiting for nothing of it,
/// and its process ends with the loader's thread in the read.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test starts a process of its own"
)]
fn a_read_that_never_ends_holds_no_exit() {
    const CODE: i32 = 77;
    if std::env::var_os(STUCK).is_none() {
        let name = std::thread::current().name().expect("its name").to_owned();
        let ended = Command::new(std::env::current_exe().expect("this program"))
            .args([&name, "--exact", "--test-threads=1"])
            .env(STUCK, "1")
            .output()
            .expect("the process ends");
        assert_eq!(ended.status.code(), Some(CODE), "{ended:?}");
        return;
    }
    let mut shell = detached(ShellStart::of_test());
    let bound = crate::tests::instant() + Duration::from_secs(5);
    let (begun, begins) = mpsc::channel();
    let (_never, answers) = mpsc::channel();
    let stuck = Lists(move || {
        begun.send(()).expect("the test waits");
        // Its end bounds the process, should something wait for it.
        answers
            .recv_timeout(Duration::from_secs(10))
            .expect("the process ends first")
    });
    (shell.loader).read_from(stuck, ModulesTicket::fixture(), shell.inbox.outside());
    begins
        .recv_timeout(Duration::from_secs(10))
        .expect("the read begins");
    let after = crate::tests::after_turns(verbatim_recording::recorder::unrecorded());
    let trace = verbatim_protocol::peer::fixtures::TRACE;
    shell.wind_down(Exit::asked(Leaving::Quit, trace), bound, &after);
    assert!(crate::tests::instant() < bound, "it waited for the read");
    verbatim_live::core_shell::door::process::end_without_detach(CODE.unsigned_abs())
}
