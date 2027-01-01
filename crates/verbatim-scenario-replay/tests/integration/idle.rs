//! The recording of a Core that did nothing after its start, written by the recorder
//! and sealed as a recording is, for the tests of the program and of its parts.

use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};

use verbatim_core_shell_logic::start::KeysStart;
use verbatim_recording::files::Disk;
use verbatim_recording::finalize::{Recorded, finalize};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Apartment, Exit, Gap, Kind};
use verbatim_recording::load::Piece;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, carrier};
use verbatim_recording::start::{CoreStart, FileRead, Start};
use verbatim_recording::threads::{CORE, MAIN};
use verbatim_recording_db::FolderState;
use verbatim_settings::Settings;
use verbatim_speech::Renderer;
use verbatim_windows_calls::api;
use verbatim_windows_calls::utf16::Utf16;

/// The folder the Core ran from, which holds nothing.
const FOLDER: &str = "C:\\verbatim";

/// The path of its recording in `folder`, whose log lost lines where it `lost`.
pub(crate) fn idle(folder: &Path, lost: bool) -> PathBuf {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    });
    let memory = memory.unwrap();
    let recorder = memory.recorder;
    let main = move || {
        let _ = recorder.thread(MAIN, "main", Apartment::None);
        let mut files = api::Recorded::new(Disk, recorder);
        let settings = Settings::default();
        drop(Renderer::read(&mut files, Path::new(FOLDER), &settings));
    };
    std::thread::spawn(main).join().unwrap();
    let core = move || {
        let _ = recorder.thread(CORE, "core", Apartment::None);
        let start = Carrier::<carrier::Start>::of(recorder);
        let _ = KeysStart::new(&Settings::default()).tell(&start);
        if lost {
            let lost = NonZeroU64::MIN;
            let _ = recorder.line(&Kind::Gap(Gap { lost }));
        }
    };
    std::thread::spawn(core).join().unwrap();
    recorder.quits();
    let mut log = memory.log().unwrap();
    for line in &mut log.lines {
        if let Kind::Process(process) = &mut line.line.kind {
            process.start = Start::Core(CoreStart {
                arguments: Vec::new(),
                folder: Utf16::from(FOLDER),
                settings: FileRead::Code(2),
                variables: Vec::new(),
            });
        }
    }
    let now = log.lines.last().unwrap().line.t;
    let log = finalize(Recorded { log, short: None }, Exit::Code(0), now).log;
    let FolderState::Unsealed(unsealed) = FolderState::of(folder).unwrap() else {
        panic!("{} is sealed", folder.display());
    };
    let mut sealing = unsealed.begin().unwrap();
    for (hash, bytes) in &log.blobs {
        sealing.piece(&Piece::Blob(*hash, bytes.to_vec())).unwrap();
    }
    for line in &log.lines {
        sealing.piece(&Piece::Line(line.clone())).unwrap();
    }
    sealing.log(log.id, &log.header, log.lacks).unwrap();
    unsealed.seal(sealing).unwrap().database()
}
