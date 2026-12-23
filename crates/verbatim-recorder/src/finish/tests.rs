//! Finishing folders whose logs the product's recorder and copier wrote.

mod following;

use std::num::{NonZeroU32, NonZeroU64};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use verbatim_log::LineKind;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_process::recording::args::RecordingLevel;
use verbatim_process::recording::link::{RecorderLink, RecorderStart};
use verbatim_recording::copying::{Copying, LOGS, Rest, copy, frames_file, save_rest};
use verbatim_recording::finalize::{Recorded, finalize};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{
    Apartment, Exit, ExitLine, Got, Header, Kind, ProcessStart, Profile, ThreadRole, ThreadStart,
    VERSION, VideoStart, Windows,
};
use verbatim_recording::load::{Ending, FramesLog, load_recorded, startless};
use verbatim_recording::recorder::Recorder;
use verbatim_recording::recorder::route::Route;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::ring::{RingReader, SLOT_BYTES, ring};
use verbatim_recording::utf16::Utf16;
use verbatim_test_log::logged;
use verbatim_test_temp::TempFolder;
use verbatim_win32::token::Token;

use super::{GuardianExit, Ready, Running};
use crate::allocated::most_held;

/// The logs' folder of `folder`, made at the first ask.
fn logs(folder: &TempFolder) -> PathBuf {
    let logs = folder.path().join(LOGS);
    std::fs::create_dir_all(&logs).unwrap();
    logs
}

/// The log of a Core of `generation` in `folder`, whose `process` line
/// names this test's own process, with `created` as its creation time,
/// copied by the product's copier and its rest saved where `rest`. It says
/// that it launched outpost 9, which has no log.
fn copied(folder: &TempFolder, generation: u32, created: u64, rest: bool) -> LogId {
    let rest = rest.then_some(Rest::Ended);
    copied_after(folder, core(generation), created, rest, (0, true))
}

/// The log of a Core of `generation`, this test's own process.
fn core(generation: u32) -> LogId {
    LogId::Core {
        pid: NonZeroU32::new(std::process::id()).unwrap(),
        generation: NonZeroU32::new(generation).unwrap(),
    }
}

/// The log `id`, as [`copied`] has it, its copying begun after `before` lines,
/// with none written after it unless it `launches`, and saved to `rest`.
fn copied_after(
    folder: &TempFolder,
    id: LogId,
    created: u64,
    rest: Option<Rest>,
    (before, launches): (u64, bool),
) -> LogId {
    copied_writing(folder, id, created, rest, before, |recorder| {
        if launches {
            recorder.send(
                Route::CoreInbox,
                serde_json::json!({"Launched": [5, {"pid": 9, "kind": "Outpost"}]}),
            );
        }
    })
}

/// The log `id`, its copying begun after `before` lines, with what `write` writes
/// after it, and saved to `rest`.
fn copied_writing(
    folder: &TempFolder,
    id: LogId,
    created: u64,
    rest: Option<Rest>,
    before: u64,
    write: impl FnOnce(&Recorder),
) -> LogId {
    let pid = match id {
        LogId::Core { pid, .. } => pid,
        LogId::Guardian | LogId::Reader { .. } => NonZeroU32::new(std::process::id()).unwrap(),
    };
    let header = Header {
        version: VERSION,
        commit: "x".to_owned(),
        profile: Profile::Debug,
        windows: Windows {
            build: 1,
            revision: 1,
            display_version: Utf16::from("25H2"),
            uia_core: Utf16::from("1"),
        },
        frequency: NonZeroU64::MIN,
        offset: 0,
        video: VideoStart::None,
    };
    let words: Arc<[AtomicU64]> = (0..1 << 19).map(|_| AtomicU64::new(0)).collect();
    let (sink, store) = ring(Arc::clone(&words), SLOT_BYTES).unwrap();
    let recorder = Recorder::start(
        Box::new(sink),
        Box::new(store),
        id,
        &header,
        ProcessStart {
            pid,
            image: Utf16::from("core.exe"),
            created,
            start: verbatim_recording::start::Start::Unreplayed,
        },
        ThreadStart {
            name: Some("main".to_owned()),
            role: ThreadRole::Named("main".to_owned()),
            apartment: Apartment::None,
        },
        Box::new(|| 1),
    )
    .unwrap();
    let reader = || RingReader::of(Arc::clone(&words)).unwrap();
    for us in 0..before {
        recorder.clock(us);
    }
    let copying = Arc::new(Copying::from_newest(reader()));
    let mut held = Some(Arc::clone(&copying));
    write(&recorder);
    let make = || std::fs::File::create_new(logs(folder).join(frames_file(id)));
    assert_eq!(copy(copying, make, || drop(held.take())), None);
    if let Some(rest) = rest {
        save_rest(&reader(), &logs(folder), id, rest).unwrap();
    }
    id
}

/// A Core's whole log, as [`copied`] leaves it.
fn log_of_this_process(folder: &TempFolder, created: u64) {
    copied(folder, 1, created, true);
}

/// This process's creation time.
fn created() -> u64 {
    ProcessHandle::open(std::process::id(), Access::Watch)
        .unwrap()
        .created()
        .unwrap()
}

/// `--finalize` refuses a folder whose process still runs, leaving it
/// unfinished.
#[test]
fn the_finalize_command_refuses_a_live_folder() {
    let folder = TempFolder::new("finalize-live");
    log_of_this_process(&folder, created());
    let refused = super::finalize_command(folder.path());
    assert!(refused.is_err(), "{refused:?}");
    assert!(!folder.path().join("recorder.jsonl").exists());
}

/// A log whose process id is now another process's, made later, is
/// taken as ended and finalized.
#[test]
fn a_reused_process_id_is_taken_as_ended() {
    let folder = TempFolder::new("finalize-reused");
    log_of_this_process(&folder, created().saturating_sub(1));
    assert_eq!(super::finalize_command(folder.path()), Ok(()));
    assert!(folder.path().join("recorder.jsonl").exists());
}

/// The names in `folder`, less the database and the account.
fn extra(folder: &TempFolder) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| !["recording.sqlite", "recorder.jsonl"].contains(&name.as_str()))
        .collect();
    names.sort();
    names
}

/// The names the database of `folder` lists, none of them missing or
/// changed and none unlisted.
fn listed(folder: &TempFolder) -> Vec<String> {
    let database = folder.path().join(verbatim_recording_db::DATABASE);
    let files = verbatim_recording_db::files(&database).unwrap();
    assert_eq!(files.wrong(), Vec::<String>::new());
    files
        .listed
        .into_iter()
        .map(|(file, _)| file.name)
        .collect()
}

/// A folder whose recording process died before the seal, a crash's
/// dump and an unfinished one in it, is finished by `--finalize`, which
/// lists all it leaves beside the database: here the capture and the
/// join's own log too, which the failed join makes, so the seal came
/// after the join. Its account names the sound file its Core never made.
#[test]
fn a_folder_finished_later_lists_every_file_left_in_it() {
    use verbatim_recording::video::{VideoLine, line_text};
    let folder = TempFolder::new("finalize-extra");
    log_of_this_process(&folder, created().saturating_sub(1));
    let start = VideoLine::VideoStart {
        at: 5,
        rate: 15,
        width: 8,
        height: 6,
    };
    for (name, text) in [
        ("recorder.jsonl.part", ""),
        ("crash-core-7-1-crash.dmp", "a dump"),
        ("crash-core-8-2-hang.dmp.part", ""),
        ("video-capture.mp4", "no video"),
        ("video.jsonl", line_text(&start).unwrap().as_str()),
    ] {
        std::fs::write(folder.path().join(name), text).unwrap();
    }
    let (finished, lines) = logged(|| super::finalize_command(folder.path()));
    assert_eq!(finished, Ok(()));
    let unjoined = lines
        .iter()
        .find(|line| line.message.contains("video was not joined"))
        .expect("the failed join is logged");
    assert_eq!(unjoined.kind, LineKind::Error);
    let kept = unjoined.fields.iter().find(|(name, _)| *name == "kept");
    let kept = &kept.expect("the files kept").1;
    assert!(kept.contains("video-capture.mp4, video-join.log"), "{kept}");
    let left = [
        "crash-core-7-1-crash.dmp",
        "crash-core-8-2-hang.dmp.part",
        "video-capture.mp4",
        "video-join.log",
    ];
    assert_eq!(extra(&folder), left);
    assert_eq!(listed(&folder), left);
    let silent = format!(r#""entry":"speech-{}.wav""#, core(1));
    let sounds = account(&folder);
    assert_eq!(sounds.matches(&silent).count(), 1, "{sounds}");

    // Its recording process died after the seal and before the account:
    // finished again, it is as its database lists it.
    std::fs::remove_file(folder.path().join("recorder.jsonl")).unwrap();
    assert_eq!(super::finalize_command(folder.path()), Ok(()));
    assert_eq!(listed(&folder), left);
    let account = std::fs::read_to_string(folder.path().join("recorder.jsonl")).unwrap();
    assert!(
        account.contains("sealed with its video unjoined"),
        "{account}"
    );
}

/// A folder that cannot be sealed once its video is joined keeps every
/// file, is an error, and its account says why; once the cause is gone and the
/// account deleted, `--finalize` seals it, with its video listed.
#[test]
fn a_seal_that_fails_after_the_join_loses_nothing() {
    let folder = TempFolder::new("finalize-unsealed");
    log_of_this_process(&folder, created().saturating_sub(1));
    let finish = |unsealable: bool| {
        let token = Token::take(&folder.path().join("recorder.jsonl.part"), false).unwrap();
        let ready = super::finalize_folder(
            folder.path(),
            &super::GuardianExit::NotHeld,
            super::Running::Refuse,
        );
        super::finish(
            ready.unwrap(),
            token,
            super::By::FinalizeCommand,
            |folder, _| {
                let folder = folder.path();
                std::fs::write(folder.join("video.mp4"), "joined").unwrap();
                if unsealable {
                    std::fs::write(folder.join("markers.jsonl"), "cut").unwrap();
                }
                super::Join::Joined {
                    joined: 1,
                    skipped: Vec::new(),
                }
            },
        )
    };
    let before = extra(&folder);
    let failed = finish(true);
    assert!(
        failed
            .as_ref()
            .is_err_and(|why| why.contains("markers.jsonl, line 1: ")),
        "{failed:?}"
    );
    let account = std::fs::read_to_string(folder.path().join("recorder.jsonl")).unwrap();
    assert!(account.contains("markers.jsonl, line 1: "), "{account}");
    let kept = extra(&folder);
    for name in before.iter().map(String::as_str).chain(["video.mp4"]) {
        assert!(kept.iter().any(|left| left == name), "{name}: {kept:?}");
    }

    std::fs::remove_file(folder.path().join("markers.jsonl")).unwrap();
    std::fs::remove_file(folder.path().join("recorder.jsonl")).unwrap();
    assert_eq!(super::finalize_command(folder.path()), Ok(()));
    assert_eq!(listed(&folder), ["video.mp4"]);
}

/// The account of `folder`, as text.
fn account(folder: &TempFolder) -> String {
    std::fs::read_to_string(folder.path().join("recorder.jsonl")).unwrap()
}

/// `path` held open by another program that lets nobody delete it.
fn held(path: &Path) -> std::fs::File {
    const SHARE_READ_WRITE: u32 = 3;
    std::fs::File::options()
        .read(true)
        .share_mode(SHARE_READ_WRITE)
        .open(path)
        .unwrap()
}

/// The logs another program holds as the folder is sealed stay, named as
/// left over and not as unlisted, and the folder is sealed; so it is
/// however often `--finalize` runs, as after a recording process gone as it
/// deleted them, until they can be deleted.
#[test]
fn logs_held_open_are_left_over_in_a_sealed_folder() {
    let folder = TempFolder::new("finalize-held");
    let id = copied(&folder, 1, created().saturating_sub(1), true);
    let kept = held(&logs(&folder).join(frames_file(id)));
    for _ in 0..2 {
        assert_eq!(super::finalize_command(folder.path()), Ok(()));
        let account = account(&folder);
        assert!(!account.contains("failed"), "{account}");
        assert!(account.contains("logs\",\"why\""), "{account}");
        assert_eq!(extra(&folder), ["logs"]);
        assert_eq!(listed(&folder), Vec::<String>::new());
        std::fs::remove_file(folder.path().join("recorder.jsonl")).unwrap();
    }
    drop(kept);
    assert_eq!(super::finalize_command(folder.path()), Ok(()));
    assert!(!account(&folder).contains("why"));
    assert_eq!(extra(&folder), Vec::<String>::new());
}

/// A log whose rest nobody saved is sealed with a `cut` that says why,
/// one ended before its start was written is named as not recorded and
/// fails nothing, and one that is another's file fails the seal.
#[test]
fn a_short_log_is_sealed_as_cut_and_one_not_begun_as_not_recorded() {
    let folder = TempFolder::new("finalize-short");
    let before = created().saturating_sub(1);
    copied(&folder, 1, before, true);
    copied(&folder, 2, before, false);
    std::fs::write(logs(&folder).join("core-9-3.frames"), b"").unwrap();
    let another = logs(&folder).join("core-9-4.frames");
    std::fs::write(&another, [7; 64]).unwrap();
    let refused = super::finalize_command(folder.path());
    assert!(refused.is_err(), "{refused:?}");
    assert!(account(&folder).contains("is not its file's mark"));
    std::fs::remove_file(another).unwrap();
    std::fs::remove_file(folder.path().join("recorder.jsonl")).unwrap();

    assert_eq!(super::finalize_command(folder.path()), Ok(()));
    let account = account(&folder);
    // One whose file was never made is named by the process that knows it.
    for missing in ["guardian", "core-9-3", "outpost-9-1-5", "outpost-9-2-5"] {
        let line = format!("\"{missing}\",\"outcome\":\"not_recorded\"");
        assert!(account.contains(&line), "{missing}: {account}");
    }
    let database = folder.path().join(verbatim_recording_db::DATABASE);
    let sealed = verbatim_recording_db::load(&database).unwrap();
    let cuts = sealed.logs.iter().map(|log| {
        log.lines.iter().any(|line| {
            matches!(&line.line.kind, Kind::Cut(cut)
                if cut.why.contains("nothing holds what its ring had after"))
        })
    });
    assert_eq!(cuts.collect::<Vec<_>>(), [false, true], "{account}");
}

/// A process recorded in mid-run is sealed with how many lines it wrote
/// before, which the account gives too; one that wrote nothing after is empty,
/// and one whose rest was not saved lost what it wrote, and neither fails anything.
#[test]
fn a_log_begun_in_mid_run_says_what_it_lacks_and_an_empty_one_fails_nothing() {
    let folder = TempFolder::new("finalize-mid-run");
    let before = created().saturating_sub(1);
    let ended = Some(Rest::Ended);
    copied_after(&folder, core(1), before, ended, (4, true));
    copied_after(&folder, core(2), before, ended, (4, false));
    copied_after(&folder, core(3), before, None, (4, false));
    assert_eq!(super::finalize_command(folder.path()), Ok(()));
    let account = account(&folder);
    assert!(
        account.contains(r#""short":null,"before":4,"startless":true,"#),
        "{account}"
    );
    assert!(account.contains(r#""outcome":"empty""#), "{account}");
    assert!(
        account.contains(r#""outcome":{"lost":"it ends at"#),
        "{account}"
    );
    let database = folder.path().join(verbatim_recording_db::DATABASE);
    let sealed = verbatim_recording_db::load(&database).unwrap();
    let lacks = sealed
        .logs
        .iter()
        .map(|log| log.lacks.map(|lacks| (lacks.first.get(), lacks.count)));
    assert_eq!(lacks.collect::<Vec<_>>(), [Some((3, 4))]);
}

/// A recording that was stopped is sealed though its processes run on, each
/// log ending at the stop where its rest was saved then, also where its
/// process has ended since, short where none was, and with its process where
/// that ended before. Until the guardian has saved its own rest, last of all,
/// the folder is refused.
#[test]
fn a_stopped_recording_is_sealed_while_its_processes_run() {
    let folder = TempFolder::new("finalize-stopped");
    let (runs, ended) = (created(), created().saturating_sub(1));
    let (stop, all) = (Some(Rest::Stopped), (0, true));
    copied_after(&folder, core(1), runs, stop, all);
    copied_after(&folder, core(2), runs, None, all);
    copied_after(&folder, core(3), ended, Some(Rest::Ended), all);
    copied_after(&folder, core(4), ended, stop, all);
    let refused = super::finalize_command(folder.path());
    assert!(
        refused
            .as_ref()
            .is_err_and(|why| why.contains("still runs")),
        "{refused:?}"
    );

    copied_after(&folder, LogId::Guardian, runs, stop, all);
    assert_eq!(super::finalize_command(folder.path()), Ok(()));
    let wanted = [
        (LogId::Guardian, false, Exit::RanOn),
        (core(1), false, Exit::RanOn),
        (core(2), true, Exit::Unknown),
        (core(3), false, Exit::Unknown),
        (core(4), false, Exit::RanOn),
    ];
    assert_eq!(sealed_ends(&folder), wanted, "{}", account(&folder));
}

/// The logs sealed in `folder`: whether each was cut, and its exit.
fn sealed_ends(folder: &TempFolder) -> Vec<(LogId, bool, Exit)> {
    let database = folder.path().join(verbatim_recording_db::DATABASE);
    let mut ends = Vec::new();
    for log in &verbatim_recording_db::load(&database).unwrap().logs {
        let cut = (log.lines.iter()).any(|line| matches!(line.line.kind, Kind::Cut(_)));
        let Ending::Finalized { exit } = log.ending else {
            panic!("{} has no end", log.id);
        };
        ends.push((log.id, cut, exit));
    }
    ends.sort_by_key(|(id, ..)| *id);
    ends
}

/// A stop's rests end their logs though the guardian did not live to save its
/// own.
#[test]
fn a_stop_the_guardian_did_not_finish_ends_the_logs_it_saved() {
    let folder = TempFolder::new("finalize-stop-unfinished");
    let ended = created().saturating_sub(1);
    copied_after(&folder, core(1), ended, Some(Rest::Stopped), (0, true));
    copied_after(&folder, LogId::Guardian, ended, None, (0, true));
    assert_eq!(super::finalize_command(folder.path()), Ok(()));
    let wanted = [
        (LogId::Guardian, true, Exit::Unknown),
        (core(1), false, Exit::RanOn),
    ];
    assert_eq!(sealed_ends(&folder), wanted, "{}", account(&folder));
}

/// A log whose process's id another account's process has now, here Windows'
/// own, is finalized at a stop and at a quit; `--finalize`, whose user may not
/// be allowed to open a Verbatim that runs, refuses it.
#[test]
fn a_process_that_cannot_be_opened_leaves_no_log_unfinalized() {
    let folder = TempFolder::new("finalize-unopened");
    let system = LogId::Core {
        pid: NonZeroU32::new(4).unwrap(),
        generation: NonZeroU32::MIN,
    };
    copied_after(&folder, system, 1, Some(Rest::Ended), (0, true));
    let state = super::probe(NonZeroU32::new(4).unwrap(), 1);
    let finalized = |running| {
        let folder = super::finalize_folder(folder.path(), &GuardianExit::NotHeld, running);
        let Ok(Ready::Unsealed(_, finalized)) = folder else {
            panic!("it is not sealed");
        };
        finalized.map(|finalized| finalized.all)
    };
    for running in [
        Running::Stopped,
        Running::WaitUntil(std::time::Instant::now()),
    ] {
        assert_eq!(finalized(running), Ok(true), "{running:?}: {state:?}");
    }
    // One allowed to open it finds that it is another.
    let unknown = matches!(state, super::ProcessState::Unknown(_));
    assert_eq!(finalized(Running::Refuse).is_err(), unknown);
}

/// The recording process, told of a stop, seals and ends while the guardian
/// and the recorded processes, here this test's own, run on.
#[test]
fn a_recording_process_told_of_a_stop_seals_while_the_guardian_runs() {
    let folder = TempFolder::new("record-stopped");
    let runs = created();
    for id in [core(1), LogId::Guardian] {
        copied_after(&folder, id, runs, Some(Rest::Stopped), (0, true));
    }
    let link = RecorderLink::new().unwrap();
    link.stop.set().unwrap();
    let start = RecorderStart {
        folder: folder.path().to_owned(),
        level: RecordingLevel::Detailed,
        guardian: ProcessHandle::own().unwrap(),
        ready: link.ready,
        video_running: link.video_running,
        stop: link.stop,
    };
    assert_eq!(crate::record::run(start, std::time::Duration::ZERO), Ok(()));
    let database = folder.path().join(verbatim_recording_db::DATABASE);
    let sealed = verbatim_recording_db::load(&database).unwrap();
    let ran_on = Ending::Finalized { exit: Exit::RanOn };
    let ends: Vec<_> = sealed.logs.iter().map(|log| log.ending).collect();
    assert_eq!(ends, [ran_on; 2], "{}", account(&folder));
}

/// A second finalizer of a folder, as a second recording process or the
/// finalize command beside the first, is refused while the token is
/// held.
#[test]
fn a_second_finalizer_is_refused_while_the_first_holds_the_folder() {
    let folder = TempFolder::new("finalize-twice");
    let held = Token::take(&folder.path().join("recorder.jsonl.part"), true).unwrap();
    assert!(Token::take(&folder.path().join("recorder.jsonl.part"), true).is_err());
    let refused = super::finalize_command(folder.path());
    assert!(
        refused
            .as_ref()
            .is_err_and(|why| why.contains("another finalizer")),
        "{refused:?}"
    );
    drop(held);
}

/// The files of the logs in `folder`, copied into another.
fn logs_copied(folder: &TempFolder) -> TempFolder {
    let copy = TempFolder::new("finalize-copied-logs");
    for file in std::fs::read_dir(logs(folder)).unwrap() {
        let file = file.unwrap();
        std::fs::copy(file.path(), copy.join(file.file_name())).unwrap();
    }
    copy
}

/// Writes into `folder` a log of each kind: one of a process that quit, one that
/// crashed, one cut, one begun in mid-run and one of a process that ran on past a stop.
fn each_kind(folder: &TempFolder) {
    let ended = created().saturating_sub(10);
    let pid = NonZeroU32::new(std::process::id()).unwrap();
    // Each Core's process, told apart by its creation time, with its exit code.
    let exits = [(1_u32, 0), (2, 5)];
    let launched = |recorder: &Recorder| {
        recorder.send(Route::CoreInbox, "an item");
        recorder.clock(3);
    };
    copied_writing(
        folder,
        LogId::Guardian,
        ended,
        Some(Rest::Ended),
        0,
        |guardian| {
            for (generation, code) in exits {
                guardian.line(&Kind::Exit(ExitLine {
                    pid,
                    created: Got::Read(ended.saturating_add(u64::from(generation))),
                    code: Got::Read(code),
                }));
            }
        },
    );
    let core_of = |generation: u32, rest, before, write: &dyn Fn(&Recorder)| {
        let created = ended.saturating_add(u64::from(generation));
        copied_writing(folder, core(generation), created, rest, before, write);
    };
    core_of(1, Some(Rest::Ended), 0, &|recorder| {
        launched(recorder);
        recorder.quits();
    });
    core_of(2, Some(Rest::Ended), 0, &launched);
    core_of(3, None, 0, &launched);
    core_of(4, Some(Rest::Ended), 4, &launched);
    core_of(5, Some(Rest::Stopped), 0, &launched);
}

/// Each kind of log is sealed as the loader reads its files and finalizing ends it
/// ([`each_kind`]).
#[test]
fn each_log_is_sealed_as_its_files_load() {
    let folder = TempFolder::new("finalize-kinds");
    each_kind(&folder);
    let files = logs_copied(&folder);
    assert_eq!(super::finalize_command(folder.path()), Ok(()));
    let database = folder.path().join(verbatim_recording_db::DATABASE);
    let sealed = verbatim_recording_db::load(&database).unwrap().logs;
    let account = account(&folder);
    let wanted = [
        (LogId::Guardian, Exit::Unknown, false),
        (core(1), Exit::Code(0), false),
        (core(2), Exit::Code(5), false),
        (core(3), Exit::Unknown, true),
        (core(4), Exit::Unknown, false),
        (core(5), Exit::RanOn, false),
    ];
    assert_eq!(sealed.len(), wanted.len(), "{account}");
    for (sealed, (id, exit, cut)) in sealed.into_iter().zip(wanted) {
        let (FramesLog::Loaded { log, short }, _) = load_recorded(&files, id).unwrap() else {
            panic!("{id} was recorded");
        };
        let now = sealed.lines.last().unwrap().line.t;
        let whole = finalize(Recorded { log: *log, short }, exit, now);
        assert_eq!(sealed, whole.log, "{id}");
        assert_eq!(whole.short.is_some(), cut, "{id}");
        let startless = id != LogId::Guardian && startless(&sealed);
        let said = serde_json::json!({
            "log": id.to_string(),
            "outcome": {"finalized": {
                "short": whole.short,
                "before": sealed.lacks.map(|lacks| lacks.count),
                "startless": startless,
                "exit": format!("{exit:?}"),
            }},
        });
        let account: serde_json::Value = serde_json::from_str(&account).unwrap();
        let logs = account["logs"]["finished"]["logs"].as_array().unwrap();
        assert!(logs.contains(&said), "{said}: {account}");
    }
}

/// A log whose lines are another process's, and one made under another header than
/// the first, refuse the folder, which keeps their files.
#[test]
fn a_log_of_another_process_or_header_refuses_the_folder() {
    let ended = created().saturating_sub(1);
    let refused = |why: &str, spoil: &dyn Fn(&Path)| {
        let folder = TempFolder::new("finalize-foreign");
        copied(&folder, 1, ended, true);
        copied(&folder, 2, ended, true);
        spoil(&logs(&folder));
        let files = logs_copied(&folder);
        let refused = super::finalize_command(folder.path()).unwrap_err();
        assert!(refused.contains(why), "{refused}");
        assert!(account(&folder).contains(why), "{}", account(&folder));
        assert_eq!(extra(&folder), ["logs"]);
        assert!(!folder.path().join(verbatim_recording_db::DATABASE).exists());
        for file in std::fs::read_dir(files.path()).unwrap() {
            let file = file.unwrap();
            let kept = std::fs::read(logs(&folder).join(file.file_name())).unwrap();
            assert_eq!(kept, std::fs::read(file.path()).unwrap());
        }
    };
    let pid = std::process::id();
    let why = format!("a line of core-{pid}-1 in core-{pid}-2's log");
    refused(&why, &|logs| {
        let file = |generation| logs.join(frames_file(core(generation)));
        std::fs::copy(file(1), file(2)).unwrap();
    });
    let why = format!("core-{pid}-2's header differs from the recording's");
    refused(&why, &|logs| {
        let file = logs.join(frames_file(core(2)));
        let mut bytes = std::fs::read(&file).unwrap();
        let commit = br#""commit":"x""#;
        let mut found = bytes.windows(commit.len());
        let at = found.position(|bytes| bytes == commit).unwrap();
        bytes[at + commit.len() - 2] = b'y';
        std::fs::write(&file, bytes).unwrap();
    });
}

/// A log refused once some of its lines are written leaves no database and all its
/// files, and the readers that those lines launched are named; with the fault gone,
/// it is sealed.
#[test]
fn a_log_refused_in_its_midst_is_kept_and_its_readers_named() {
    let folder = TempFolder::new("finalize-midst");
    let ended = created().saturating_sub(1);
    let id = copied_writing(&folder, core(1), ended, None, 0, |recorder| {
        let launch = serde_json::json!({"Launched": [5, {"pid": 9, "kind": "Outpost"}]});
        recorder.send(Route::CoreInbox, launch);
        recorder.clock(3);
    });
    let file = logs(&folder).join(frames_file(id));
    let whole = std::fs::read(&file).unwrap();
    let name = id.to_string().into_bytes();
    let last = whole.windows(name.len()).rposition(|bytes| bytes == name);
    let mut spoiled = whole.clone();
    spoiled[last.unwrap() + name.len() - 1] = b'2';
    std::fs::write(&file, &spoiled).unwrap();
    let outcome = |log: &str| {
        let account: serde_json::Value = serde_json::from_str(&account(&folder)).unwrap();
        let logs = account["logs"]["finished"]["logs"].as_array().unwrap();
        let found = logs.iter().find(|said| said["log"] == log);
        found.map(|said| said["outcome"].clone())
    };
    assert!(super::finalize_command(folder.path()).is_err());
    let refused = outcome(&id.to_string()).unwrap();
    assert!(refused.get("refused").is_some(), "{refused}");
    let missing = Some(serde_json::json!("not_recorded"));
    assert_eq!(outcome("outpost-9-1-5"), missing);
    assert_eq!(extra(&folder), ["logs"]);
    assert!(!folder.path().join(verbatim_recording_db::DATABASE).exists());
    assert!(std::fs::read(&file).unwrap() == spoiled);

    std::fs::write(&file, whole).unwrap();
    std::fs::remove_file(folder.path().join("recorder.jsonl")).unwrap();
    assert_eq!(super::finalize_command(folder.path()), Ok(()));
    assert_eq!(outcome("outpost-9-1-5"), missing);
    assert_eq!(sealed_ends(&folder), [(id, true, Exit::Unknown)]);
}

/// Finishing a recording eight times as long takes no more memory: no line of it is
/// held.
#[test]
fn finishing_a_longer_recording_holds_no_more() {
    let finished = |lines: u64| {
        let folder = TempFolder::new("finalize-long");
        let ended = created().saturating_sub(1);
        let write = |recorder: &Recorder| (0..lines).for_each(|_| recorder.clock(7));
        copied_writing(&folder, core(1), ended, Some(Rest::Ended), 0, write);
        let (done, peak) = most_held(|| super::finalize_command(folder.path()));
        assert_eq!(done, Ok(()));
        peak
    };
    let (short, long) = (finished(2_000), finished(16_000));
    assert!(long < short + short / 4, "{short} bytes, then {long}");
}
