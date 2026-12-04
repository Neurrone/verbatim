//! What the tests share: a world from captured lines, and a control.

use std::collections::BTreeMap;

use verbatim_world::World;
use verbatim_world::format::{FORMAT, Header, Line, Property};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, ES_MULTILINE, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::w;

/// The lines as they are written, loaded.
pub(crate) fn world(defaults: &BTreeMap<String, Property>, lines: &[Line]) -> World {
    let header = Line::Header(Box::new(Header {
        format: FORMAT,
        windows_build: 26100,
        display_version: "24H2".to_owned(),
        revision: 1,
        uia_core: "10.0.26100.1".to_owned(),
        recorder: "a test".to_owned(),
        clock_frequency: 10_000_000,
        dpi: 96,
        monitors: vec![[0, 0, 1920, 1080]],
        keyboard_layout: "00000809".to_owned(),
        sticky_keys: false,
        locale: "en-GB".to_owned(),
        time_format: "HH:mm".to_owned(),
        date_format: "dd/MM/yyyy".to_owned(),
        custom_properties: BTreeMap::new(),
        custom_annotations: BTreeMap::new(),
        defaults: defaults.clone(),
    }));
    let lines = std::iter::once(&header).chain(lines);
    let lines = lines.map(|line| serde_json::to_string(line).expect("a line is JSON"));
    let text = lines.collect::<Vec<_>>().join("\n");
    World::load(&text).expect("what was captured loads")
}

/// An edit control that no desktop shows.
pub(crate) fn control() -> HWND {
    let style = WINDOW_STYLE(ES_MULTILINE.cast_unsigned());
    // SAFETY: a window of a system class; both texts outlive the call.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!("one\r\ntwo"),
            style,
            0,
            0,
            500,
            500,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
    };
    window.expect("an edit control")
}
