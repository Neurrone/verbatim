//! The documents, folders and settings pages a scenario opens.

use std::collections::HashSet;
use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{ForegroundInfo, WindowCondition, WindowInfo};

use super::cleanup::{Closing, close_launch};
use super::foreground::{
    bring_launched_forward, describe_foreground, dialogs_of, not_brought_forward,
};
use super::names::is_harness_name;
use super::starting::{SETTINGS_TITLE, with_cleanup};
use super::{CLOSE_TIMEOUT, Launched, Scenario, WINDOW_TIMEOUT, harness_marker};
use crate::agent_client::AgentClient;

impl Scenario {
    /// Brings the harness document `name`, which Notepad opened before
    /// Verbatim started ([`Document`]) and the starting state minimized, to
    /// the foreground, as clicking its taskbar button does, and waits on
    /// window events until it is in front.
    ///
    /// # Errors
    ///
    /// Returns an error if a request fails, no window is titled with the
    /// document, or it does not take the foreground in time.
    pub fn bring_document_forward(&mut self, name: &str) -> io::Result<()> {
        self.bring_window_forward(&harness_marker(name))
    }

    /// Saves the harness document `name` with Control+S, as its window is
    /// in front with unsaved changes, and waits, on its title changing,
    /// until the title no longer marks them.
    ///
    /// # Errors
    ///
    /// Returns an error if a request fails or the title still marks unsaved
    /// changes after `timeout`.
    pub fn save_document(&mut self, name: &str, timeout: Duration) -> io::Result<()> {
        let marker = harness_marker(name);
        self.send_keys(&["control+s"])?;
        self.wait_for(
            WindowCondition::Foreground {
                title_contains: marker.clone(),
                unsaved: Some(false),
            },
            timeout,
            &format!("{marker} to be saved"),
        )
    }

    /// Waits until the harness document `name`'s window, in front, marks
    /// unsaved changes in its title: the evidence that an edit with nothing
    /// to hear, such as a paste, has reached the document.
    ///
    /// # Errors
    ///
    /// Returns an error if a request fails or the title does not mark
    /// unsaved changes within `timeout`.
    pub fn expect_unsaved(&mut self, name: &str, timeout: Duration) -> io::Result<()> {
        let marker = harness_marker(name);
        self.wait_for(
            WindowCondition::Foreground {
                title_contains: marker.clone(),
                unsaved: Some(true),
            },
            timeout,
            &format!("{marker} to show unsaved changes"),
        )
    }

    /// Opens a harness folder in File Explorer: writes `files` (paths
    /// relative to the folder, empty contents) into a folder named
    /// [`DOCUMENT_MARKER`](super::DOCUMENT_MARKER) plus `name` ([`Scenario::harness_folder`]),
    /// opens it without the agent's right to take the foreground, and
    /// brings its window, titled with that name, forward as
    /// [`Scenario::launch`] does. The desktop's shell, which holds
    /// the foreground as every scenario starts, opens the folder window in
    /// front by its own right, raising its foreground event before the
    /// window is shown; when it does not, the window opens restored and
    /// inactive and is brought forward. It is not opened minimized: a
    /// folder window the shell opens minimized takes the foreground while
    /// minimized, and once restored its file list has no keyboard focus,
    /// in NVDA as in Verbatim (measured 2026-10-09;
    /// `books/dev/src/how-to/troubleshooting.md`). The window is closed at cleanup by
    /// its handle, recorded as it opened, since File Explorer retitles it
    /// as it navigates.
    ///
    /// The folder is opened as a user opens one, so that the running shell
    /// shows it. `explorer.exe <folder>` starts a process for each window,
    /// which answers no call for about a second as it starts; NVDA cancels
    /// a call after half a second and then never says the focused item.
    /// Returns the folder's name, which is the window's title.
    ///
    /// # Errors
    ///
    /// Returns an error if a request fails or the window does not take the
    /// foreground.
    pub fn open_folder(&mut self, name: &str, files: &[&str]) -> io::Result<String> {
        let marker = harness_marker(name);
        let folder = self.harness_folder(name);
        for file in files {
            self.agent.write_file(&format!(r"{folder}\{file}"), b"")?;
        }
        self.begin_opening_action(
            "open a folder in File Explorer, brought forward",
            &format!("{marker:?}"),
        );
        let open = ["url.dll,FileProtocolHandler".to_owned(), folder];
        let launch = self
            .agent
            .launch_without_foreground_right("rundll32.exe", &open)?;
        self.bring_forward(launch, &marker, Closing::ByHandle, None)?;
        Ok(marker)
    }

    /// Opens a page of the Settings app by its `ms-settings:` URI, minimized
    /// and inactive, and brings the Settings window forward as
    /// [`Scenario::launch`] does, so it takes the foreground
    /// whatever input came last. No Settings window
    /// may be open before, so the window is the scenario's own; it is
    /// closed by its title at cleanup ([`Closing::ByTitle`]). The Settings app's process may stay,
    /// suspended, with its window cloaked, as it does after a user closes
    /// it.
    ///
    /// # Errors
    ///
    /// Returns an error if a Settings window is already open, a request
    /// fails, or the window does not take the foreground.
    pub fn open_settings_page(&mut self, uri: &str) -> io::Result<WindowInfo> {
        self.require_absent(SETTINGS_TITLE)?;
        self.begin_opening_action(
            "open a Settings page",
            &launch_action("explorer.exe", SETTINGS_TITLE),
        );
        let launch = self
            .agent
            .launch_minimized("explorer.exe", &[uri.to_owned()])?;
        self.bring_forward(launch, SETTINGS_TITLE, Closing::ByTitle, None)
    }
}

/// A harness document a scenario edits in Windows 11 Notepad, opened
/// before Verbatim starts ([`Scenario::launch_with`]): the starting state
/// minimizes it with every other window, and the scenario brings it
/// forward ([`Scenario::bring_document_forward`]), so what Verbatim says of
/// it is what it says of a window coming back to the foreground. A window
/// Windows 11 Notepad opens is titled "Notepad" alone for a moment as it
/// first takes the foreground, and then renamed with the document; opened
/// while Verbatim runs, whether Verbatim announces it before or after the
/// rename is a race.
#[derive(Clone, Debug)]
pub struct Document {
    /// The document's name, after [`DOCUMENT_MARKER`](super::DOCUMENT_MARKER).
    pub name: &'static str,
    /// The document's text, its caret at the start.
    pub contents: String,
}

/// What a run's start opens before the reader starts.
#[derive(Clone, Debug)]
pub enum Opened {
    /// A harness document in Notepad, which the starting state minimizes
    /// with every other window ([`Document`]).
    Document(Document),
    /// The harness's text box, brought to the front once the starting state
    /// has minimized every window, its box focused, so the reader starts
    /// with its focus there: a `start body` scenario's fixture, so that the
    /// startup speech it asserts is the same on every machine
    /// (`books/dev/src/reference/testing.md`, "Exact assertions").
    InFront(TextBox),
}

/// The harness's text box a start brings to the front ([`Opened::InFront`]).
#[derive(Clone, Debug)]
pub struct TextBox {
    /// The name its window's title is marked with ([`harness_marker`]).
    pub name: String,
    /// The box's accessible name.
    pub box_name: &'static str,
    /// Its text, with Windows line endings.
    pub text: String,
}

/// Opens `document` in Windows 11 Notepad and waits on window events until
/// it is in the foreground titled with the document. Notepad opens
/// minimized and inactive and is brought forward once its window is
/// titled with the document. No Notepad window may be open before, so the
/// window is the scenario's own and Notepad's process exits once it
/// closes; at cleanup the harness tab is closed as a tab, so Notepad does
/// not keep it for its next session, and the document is deleted.
pub(super) fn open_document(
    agent: &mut AgentClient,
    run_dir: &str,
    document: &Document,
    opened: &mut Vec<Launched>,
) -> io::Result<()> {
    let marker = harness_marker(document.name);
    let open: Vec<String> = agent
        .foreground_info()?
        .windows
        .into_iter()
        .filter(|window| is_notepad(&window.image))
        .map(|window| window.title)
        .collect();
    if !open.is_empty() {
        return Err(io::Error::other(format!(
            "Notepad must not be open when a scenario starts, so its window is the scenario's own; close these first: {open:?}"
        )));
    }
    let path = format!(r"{run_dir}\{marker}.txt");
    agent.write_file(&path, document.contents.as_bytes())?;
    let launch = match agent.launch_minimized("notepad.exe", std::slice::from_ref(&path)) {
        Ok(launch) => launch,
        Err(error) => {
            let deleted = agent.delete_file(&path);
            return Err(with_cleanup(
                error,
                "deleting the harness document",
                deleted,
            ));
        }
    };
    // Recorded at once, so a launch whose window never opens or never
    // comes forward is closed with the rest of what the start opened.
    opened.push(Launched {
        pid: launch.pid,
        title: Some(marker.clone()),
        window: None,
        owners: Vec::new(),
        closing: Closing::NotepadTabs,
        document: Some(path),
        also_exit: Vec::new(),
    });
    // Notepad writes no file once it is shown.
    bring_launched_forward(agent, run_dir, &marker, launch.pid, None, opened)
}

/// Opens the harness's text box `text_box` minimized and brings it to the
/// front once the starting state has minimized every window, and waits for
/// its box to have the keyboard focus, so the reader starts with its focus
/// there ([`Opened::InFront`]). Its text and the file it writes once shown
/// are in `folder`, which cleanup deletes; its process must exit at cleanup.
pub(super) fn open_in_front(
    agent: &mut AgentClient,
    run_dir: &str,
    folder: &str,
    text_box: &TextBox,
    opened: &mut Vec<Launched>,
) -> io::Result<()> {
    let marker = harness_marker(&text_box.name);
    let text_path = format!(r"{folder}\text.txt");
    let ready = format!(r"{folder}\shown");
    agent.write_file(&text_path, text_box.text.as_bytes())?;
    let program = format!(r"{run_dir}\text_box_form.exe");
    let args = [
        marker.clone(),
        ready.clone(),
        text_box.box_name.to_owned(),
        text_path,
    ];
    let launch = agent.launch_minimized(&program, &args)?;
    // Recorded at once, as Notepad's document is.
    opened.push(Launched {
        pid: launch.pid,
        title: Some(marker.clone()),
        window: None,
        owners: Vec::new(),
        closing: Closing::ByOwner,
        document: None,
        also_exit: Vec::new(),
    });
    bring_launched_forward(agent, run_dir, &marker, launch.pid, Some(&ready), opened)?;
    let (focused, element) = agent.focus_named(text_box.box_name, WINDOW_TIMEOUT)?;
    if focused == text_box.box_name {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "the text box {:?} did not take the focus within {WINDOW_TIMEOUT:?}: {focused:?} had it, {}",
            text_box.box_name,
            element.as_deref().unwrap_or("not read")
        )))
    }
}

/// Whether `image` is Windows 11 Notepad's.
pub(super) fn is_notepad(image: &str) -> bool {
    image.eq_ignore_ascii_case("notepad.exe")
}

/// A Notepad tab that holds a document of the harness's, as its window's
/// title says while the tab is the one shown.
#[derive(Debug, PartialEq, Eq)]
struct HarnessTab {
    /// The document's name, as [`harness_marker`] made it.
    document: String,
    /// Whether the title marks unsaved changes.
    unsaved: bool,
}

impl HarnessTab {
    /// The harness's tab a Notepad window titled `title` shows, or `None`
    /// for a tab of any other file, which is a person's.
    fn of(title: &str) -> Option<Self> {
        let (unsaved, shown) = title
            .strip_prefix('*')
            .map_or((false, title), |shown| (true, shown));
        let document = shown.strip_suffix(".txt - Notepad")?;
        is_harness_name(document).then(|| Self {
            document: document.to_owned(),
            unsaved,
        })
    }

    /// The tab of `document` in `window` as `desktop` has it, or `None`
    /// when another window is in front or `window` shows another tab.
    fn in_front(desktop: &ForegroundInfo, window: &WindowInfo, document: &str) -> Option<Self> {
        desktop
            .foreground
            .as_ref()
            .filter(|front| front.window == window.window && is_notepad(&front.image))
            .and_then(|front| Self::of(&front.title))
            .filter(|tab| tab.document == document)
    }
}

/// Closes every Notepad tab of a document of the harness's, this run's or an
/// earlier one's, one at a time:
/// brings its window to the foreground, which the agent may do without
/// input as the program that injected the last input, and presses the key
/// its title asks for ([`closing_key`]). Windows
/// 11 Notepad keeps every tab of a window that closes for its next
/// session, while a closed tab is forgotten; a window whose last tab
/// closes closes with it. Each step waits, on window events, for its
/// evidence: no window having the whole title the tab had, since it closed,
/// was saved, or became unsaved, which the next step then answers. A dialog
/// the window has open would take the keys, so it is closed first, by its
/// handle.
///
/// The title is read again just before the key, and none is sent when the
/// harness's tab is no longer the one in front. What is left is the time from
/// that read until Notepad takes the key: a tab or window that comes to the
/// front within it, by a person's hand or Notepad's own, takes the key, since
/// keys go to whatever is in front.
pub(super) fn close_notepad_tabs(agent: &mut AgentClient) -> io::Result<()> {
    let mut saved = HashSet::new();
    loop {
        let windows = agent.foreground_info()?.windows;
        let Some((window, tab)) = windows
            .iter()
            .filter(|window| is_notepad(&window.image))
            .find_map(|window| Some((window, HarnessTab::of(&window.title)?)))
        else {
            return Ok(());
        };
        for dialog in dialogs_of(window, &windows) {
            let left = agent.close_window(dialog, CLOSE_TIMEOUT).map_err(|error| {
                io::Error::other(format!(
                    "Notepad's dialog {:?} could not be closed, so close it yourself: {error}",
                    dialog.title
                ))
            })?;
            if left.is_some() {
                return Err(io::Error::other(format!(
                    "Notepad's dialog {:?} did not close within {CLOSE_TIMEOUT:?}, so close it yourself",
                    dialog.title
                )));
            }
        }
        let outcome = agent.set_foreground(window.window)?;
        if !outcome.in_front() {
            return Err(io::Error::other(format!(
                "Notepad's tab {:?} could not be brought to the foreground to close it: {}",
                window.title,
                not_brought_forward(agent, outcome)
            )));
        }
        let desktop = agent.foreground_info()?;
        let Some(tab) = HarnessTab::in_front(&desktop, window, &tab.document) else {
            return Err(io::Error::other(format!(
                "Notepad's tab {:?} was no longer in front as its key was to be sent, so it was left open; close it yourself: {}",
                window.title,
                describe_foreground(&desktop)
            )));
        };
        let Some(key) = closing_key(&tab, &mut saved) else {
            return Err(io::Error::other(format!(
                "Notepad's tab of {:?} is unsaved again after it was saved, so it was left open; close it yourself",
                tab.document
            )));
        };
        let title = desktop.foreground.map(|front| front.title);
        let title = title.unwrap_or_else(|| window.title.clone());
        agent.send_keys(&[key.to_owned()])?;
        let (changed, desktop) = agent.wait_for_window(
            WindowCondition::NoneTitledExactly {
                title: title.clone(),
            },
            CLOSE_TIMEOUT,
        )?;
        if !changed {
            return Err(io::Error::other(format!(
                "Notepad's tab {title:?} did not answer {key} within {CLOSE_TIMEOUT:?} (a tab Notepad restored from an earlier session whose document is gone shows a \"Cannot find the file\" dialog, which blocks closing it; dismiss it and close the tab): {}",
                describe_foreground(&desktop)
            )));
        }
    }
}

/// The key that brings the Notepad tab `tab` a step nearer to
/// closed: Control+S while its title marks unsaved changes, else Control+W.
/// A tab can become unsaved by the Control+W itself: sent as a restored tab
/// came to the front, it once typed a "w" into the document (2026-12-17).
/// `saved` holds the documents saved so far, whose names no two tabs share
/// ([`harness_marker`]): `None` is a tab unsaved again after it was saved,
/// whose document something keeps changing.
fn closing_key(tab: &HarnessTab, saved: &mut HashSet<String>) -> Option<&'static str> {
    if !tab.unsaved {
        return Some("control+w");
    }
    saved.insert(tab.document.clone()).then_some("control+s")
}

/// Closes what a start opened before it failed, last opened first, as
/// [`Scenario::clean_up`] closes what a scenario opened
/// ([`close_launch`]): a harness document's Notepad tab as a tab, so
/// Notepad does not keep it for its next session, then Notepad by its own
/// path, or left running when a tab did not close or its window never
/// opened, and every other launch ended with everything in its job when it
/// does not exit, and the documents deleted. Fails naming each problem.
pub(super) fn close_opened(agent: &mut AgentClient, opened: &[Launched]) -> io::Result<()> {
    let problems: Vec<String> = opened
        .iter()
        .rev()
        .flat_map(|launched| close_launch(agent, launched))
        .collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(problems.join("\n")))
    }
}

/// How compare mode's timeline names launching `command`, its window titled
/// with `title` brought forward.
pub(super) fn launch_action(command: &str, title: &str) -> String {
    let program = command.rsplit(['\\', '/']).next().unwrap_or(command);
    format!("{program}, its window titled {title:?} brought forward")
}

#[cfg(test)]
mod tests {
    use super::super::tests::window;
    use super::*;

    fn tab(document: &str, unsaved: bool) -> HarnessTab {
        HarnessTab {
            document: document.to_owned(),
            unsaved,
        }
    }

    /// Each key is chosen from the title the tab has by then: a tab the
    /// Control+W typed into is saved, then closed. One unsaved a second time
    /// has no key, and another tab is judged on its own.
    #[test]
    fn a_tab_that_becomes_unsaved_is_saved_once_and_then_closed() {
        let mut saved = HashSet::new();
        let mut keys = |tabs: &[(&str, bool)]| -> Vec<_> {
            let keys = tabs
                .iter()
                .map(|&(document, unsaved)| closing_key(&tab(document, unsaved), &mut saved));
            keys.collect()
        };
        assert_eq!(
            keys(&[("a", false), ("a", true), ("a", false)]),
            [Some("control+w"), Some("control+s"), Some("control+w")]
        );
        assert_eq!(keys(&[("a", true), ("b", true)]), [None, Some("control+s")]);
    }

    /// A person's file is never saved or closed, whatever its name starts
    /// with.
    #[test]
    fn only_a_tab_of_a_document_the_harness_made_is_its_own() {
        let document = harness_marker("notes");
        let of = |title: &str| HarnessTab::of(title);
        assert_eq!(
            of(&format!("{document}.txt - Notepad")),
            Some(tab(&document, false))
        );
        assert_eq!(
            of(&format!("*{document}.txt - Notepad")),
            Some(tab(&document, true))
        );
        for title in [
            "verbatim-e2e-notes.txt - Notepad".to_owned(),
            "*verbatim-e2e-notes.txt - Notepad".to_owned(),
            format!("{document} - Copy.txt - Notepad"),
            format!("{document}.txt.bak - Notepad"),
            "Notepad".to_owned(),
        ] {
            assert_eq!(of(&title), None, "{title}");
        }
    }

    /// The key goes only to the tab it was chosen for, read as it is just
    /// before: one that became unsaved since is seen so, and another tab,
    /// window or program in front gets none.
    #[test]
    fn a_tab_is_in_front_only_as_its_own_window_shows_it() {
        let (document, other) = (harness_marker("notes"), harness_marker("others"));
        let held = window(&format!("{document}.txt - Notepad"), "Notepad.exe", 4);
        let seen = |front: Option<WindowInfo>| {
            let desktop = ForegroundInfo {
                foreground: front,
                windows: Vec::new(),
            };
            HarnessTab::in_front(&desktop, &held, &document)
        };
        assert_eq!(seen(Some(held.clone())), Some(tab(&document, false)));
        let mut unsaved = held.clone();
        unsaved.title.insert(0, '*');
        assert_eq!(seen(Some(unsaved)), Some(tab(&document, true)));
        let titled = |title: &str| WindowInfo {
            title: title.to_owned(),
            ..held.clone()
        };
        assert_eq!(seen(Some(titled("mine.txt - Notepad"))), None);
        assert_eq!(seen(Some(titled(&format!("{other}.txt - Notepad")))), None);
        let elsewhere = WindowInfo {
            window: held.window + 1,
            ..held.clone()
        };
        assert_eq!(seen(Some(elsewhere)), None);
        assert_eq!(seen(None), None);
    }
}
