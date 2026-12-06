//! What the tests share: a world from captured lines, a control, and a
//! Windows that answers as it is told.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use verbatim_world::World;
use verbatim_world::format::{
    FORMAT, GuiThread, Header, Hwnd, Line, Process, Property, Window, WorldTime,
};
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, ES_MULTILINE, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::{Result, w};

use crate::facts::{Answer, Front, Windows};

/// The time that the fakes of one test share.
#[derive(Clone, Debug)]
pub(crate) struct Time(pub Rc<Cell<u64>>);

impl Time {
    pub(crate) fn at(t: u64) -> Self {
        Self(Rc::new(Cell::new(t)))
    }

    /// One call takes one.
    pub(crate) fn tick(&self) {
        self.0.set(self.0.get() + 1);
    }

    pub(crate) fn now(&self) -> WorldTime {
        WorldTime(self.0.get())
    }
}

/// Top-level windows of one process, under the desktop's, which is 1.
pub(crate) struct Desktop {
    pub time: Time,
    pub front: u64,
    /// Each window with its class.
    pub windows: Vec<(u64, &'static str)>,
    /// The clipboard's number and text.
    pub clipboard: (u32, Option<&'static str>),
    /// Whether another program holds the clipboard.
    pub held: bool,
    /// How often it was opened.
    pub opened: usize,
    /// The windows with a UI Automation provider of their own.
    pub served: Vec<u64>,
    /// The windows that do not answer.
    pub hung: Vec<u64>,
}

impl Desktop {
    pub(crate) fn new(t: u64) -> Self {
        Self {
            time: Time::at(t),
            front: 2,
            windows: vec![(1, "#32769"), (2, "Progman")],
            clipboard: (1, None),
            held: false,
            opened: 0,
            served: Vec::new(),
            hung: Vec::new(),
        }
    }
}

impl Windows for Desktop {
    fn now(&self) -> WorldTime {
        self.time.now()
    }

    fn foreground(&mut self) -> Front {
        let gui_thread = self.thread(9);
        Front {
            hwnd: gui_thread.active,
            tid: Some(9),
            gui_thread,
        }
    }

    fn thread(&mut self, _: u32) -> GuiThread {
        let front = Some(Hwnd(self.front));
        GuiThread {
            active: front,
            focus: front,
            capture: None,
            caret: None,
            menu_owner: None,
            flags: 0,
        }
    }

    fn window(&mut self, hwnd: Hwnd, _: bool) -> Option<Window> {
        self.time.tick();
        let window = self.windows.iter().find(|window| window.0 == hwnd.0)?;
        Some(Window {
            t: WorldTime(0),
            ended: None,
            hwnd,
            class: window.1.to_owned(),
            text: String::new(),
            style: 0,
            exstyle: 0,
            control_id: 0,
            parent: (hwnd.0 != 1).then_some(Hwnd(1)),
            owner: None,
            pid: 8,
            tid: 9,
            visible: true,
            enabled: true,
            rect: [0; 4],
            hung: self.hung.contains(&hwnd.0),
            uia_server_side: self.served.contains(&hwnd.0),
            ghost: None,
        })
    }

    fn process(&mut self, _: u32) -> Option<Process> {
        None
    }

    fn exited(&mut self, _: u32) -> bool {
        false
    }

    fn session(&mut self) -> Result<(String, bool)> {
        Ok(("Default".to_owned(), false))
    }

    fn send(&mut self, _: Hwnd, _: u32, _: u64) -> Option<Answer> {
        None
    }

    fn clipboard_number(&mut self) -> u32 {
        self.clipboard.0
    }

    fn clipboard(&mut self) -> Result<(Option<String>, u32)> {
        if self.held {
            return Err(E_ACCESSDENIED.into());
        }
        self.opened += 1;
        let (number, text) = self.clipboard;
        Ok((text.map(str::to_owned), number))
    }
}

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
