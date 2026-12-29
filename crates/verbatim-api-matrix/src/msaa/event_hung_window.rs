//! `event HungWindow` through MSAA: a `WinEvent` of a window that Windows calls
//! hung, heard by the listener's hooks, and what Core then reads of that window
//! to make the report. Each test waits for Windows to call the window hung, about
//! 5 seconds.

use verbatim_model::window::ServingProcess;
use verbatim_protocol::peer::EventKind::{MsaaFocus, NameChange};
use verbatim_protocol::peer::WinEventTell;
use verbatim_reader_rules::event::acceptance;

use crate::common::{
    Api, Listener, MockApp, OwnWindow, bring_to_front, on_platform, until_active, until_ghosted,
    until_hung,
};

/// Whether the window `tell` names is now read as hung, and the process it is
/// read to be served by, with no message to it.
fn hung(tell: &WinEventTell) -> (bool, Option<u32>) {
    let window = tell.ids.window;
    on_platform(move |platform| {
        let hung = platform.hung(window).expect("a live call");
        let facts = acceptance(platform, window).expect("a live call");
        let facts = facts.expect("the window is there");
        let process = match facts.window.process {
            ServingProcess::Process(process) => Some(process.get()),
            ServingProcess::UnreadConsole => None,
        };
        (hung, process)
    })
}

/// An application whose window a ghost stands in for raises a focus event while
/// its thread handles no message: the event is heard, and its window is read hung
/// and as that application's.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_shown(Api::Msaa);
    let _own = OwnWindow::show_in_front();
    bring_to_front(app.window());
    let listener = Listener::hooks();
    app.hang();
    until_ghosted(app.window());
    app.while_hung("focus level");
    let heard = listener.win_events(&[app.window()], &[MsaaFocus], 1);
    let read = hung(&heard[0]);
    app.release();
    assert_eq!(read, (true, Some(app.process())));
}

/// Three events of a hung window are heard in their order while it hangs, and
/// one raised after it handles messages again finds it hung no more.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_without_ghosting();
    // In front before it hangs, or Windows could make it active as it hangs, and
    // the focus that brings would come after it answers again. The command is
    // handled after all that coming to the front does.
    bring_to_front(app.window());
    until_active(app.window());
    app.apply("focus bare");
    let listener = Listener::hooks();
    app.hang();
    until_hung(app.window());
    app.while_hung("focus level");
    app.while_hung("set-name bare Changed");
    app.while_hung("focus notes");
    let kinds = [MsaaFocus, NameChange];
    let mut heard = listener.win_events(&[app.window()], &kinds, 3);
    let during = hung(&heard[2]).0;
    app.release();
    app.apply("focus bare");
    heard.extend(listener.win_events(&[app.window()], &kinds, 1));
    let after = hung(&heard[3]).0;
    let heard: Vec<_> = heard
        .iter()
        .map(|tell| (tell.event.kind(), tell.ids.object))
        .collect();
    let expected = [
        (MsaaFocus, 3),
        (NameChange, 4),
        (MsaaFocus, 2),
        (MsaaFocus, 4),
    ];
    assert_eq!(
        (heard.as_slice(), during, after),
        (&expected[..], true, false)
    );
}
