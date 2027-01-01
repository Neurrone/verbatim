//! The Windows platform's typed call lines, read back from a recorder
//! installed as this test binary's own: a call writes its typed call and its raw
//! answer, a failure as its code, never as the failure decoded, and an
//! object a call answers is named by a recording id that its release names
//! again.

use std::num::{NonZeroU32, NonZeroU64};

use verbatim_model::WindowHandle;
use verbatim_model::objects::{MsaaIds, objid};
use verbatim_reader_live::reader::platform::{end, worker};
use verbatim_reader_rules::platform::{ReadsBy, Runs};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::memory::Memory;
use verbatim_win32::threads::Sta;
use verbatim_window_facts::Windows as _;
use verbatim_windows_calls::api::program::{Shape, Shapes};

/// A window handle no window has: Windows' handles are even.
const NO_WINDOW: WindowHandle = WindowHandle::of::<0x7FFF_FFF1>();

#[test]
fn a_call_writes_its_raw_answer_and_an_object_its_release() {
    let memory = Memory::install(LogId::Reader {
        role: ReaderRole::Outpost,
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::MIN,
    })
    .expect("the test's recorder");
    let recorder = memory.recorder;
    std::thread::spawn(move || {
        let sta = Sta::join().expect("the apartment");
        let (lease, leased) = verbatim_reader_live::Lease::new();
        let mut platform =
            worker(sta, Runs::Outpost(ReadsBy::Programs), leased, recorder).expect("a client");
        let desktop = platform
            .desktop()
            .expect("a live read misses nothing")
            .expect("the desktop's window");
        let element = platform
            .connecting()
            .expect("an outpost\'s")
            .window_element(desktop, &[])
            .expect("the desktop's element");
        let mut shapes = Shapes::new();
        shapes.push(Shape::Visible).expect("a step with no point");
        let ran = platform.api().run(&element, &Vec::new(), &shapes);
        assert!(ran.is_ok(), "a live call has no miss: {ran:?}");
        drop(element);
        let failed = platform.object(MsaaIds {
            window: NO_WINDOW,
            object: objid::WINDOW,
            child: 0,
        });
        assert!(failed.is_err());
        end(platform).leave();
        drop(lease);
    })
    .join()
    .expect("the platform's thread");
    let written = memory.written().expect("the log");
    let line = |kind: &str, holding: &str| {
        written
            .iter()
            .position(|(name, content)| *name == kind && content.contains(holding))
            .unwrap_or_else(|| panic!("no {kind} line holding {holding}: {written:#?}"))
    };
    // The element's answer names it by its id, and its release names it
    // again, after it.
    let asked = line("typed", "[\"uia element_from_handle\",");
    let (_, answered) = &written[asked + 1];
    let id = answered
        .split("{\"Ok\":")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .unwrap_or_else(|| panic!("an object's id: {answered}"));
    assert!(line("release", id) > asked, "{written:#?}");
    // A remote program's call is its steps' shapes, never its bytecode, on
    // the element by its id; its answer is written after it, here the
    // failure's kind with its code: the desktop's element is a client-side
    // proxy, which no program imports (`E_UNEXPECTED`).
    let ran = line("typed", &format!("[\"uia run\",{id},[],[\"visible\"]]"));
    let (kind, answered) = &written[ran + 1];
    assert_eq!(*kind, "returned", "{written:#?}");
    assert!(
        answered.ends_with("{\"Err\":{\"import\":-2147418113}}]"),
        "an import's failure: {answered}"
    );
    // The failed call's answer is the code Windows gave, a number, where
    // the platform decodes it into a failure.
    let asked = line("typed", "[\"msaa object_from_event\",");
    let (kind, answered) = &written[asked + 1];
    assert_eq!(*kind, "returned");
    // `E_INVALIDARG`, for a window that is none.
    assert!(
        answered.ends_with("{\"Err\":-2147024809}]"),
        "a code: {answered}"
    );
}
