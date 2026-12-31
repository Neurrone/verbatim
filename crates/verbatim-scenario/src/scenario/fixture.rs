//! What a scenario opens before its steps: its fixtures, each parsed from a
//! `fixture` line.

use super::{Application, head};
use crate::text;

/// Text a fixture shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    /// A file beside the scenario.
    File(String),
    /// The text itself.
    Inline(String),
}

/// A common setup, with its cleanup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fixture {
    /// Windows 11 Notepad with a document, opened before the reader starts.
    Notepad(Text),
    /// The harness's Windows Forms text box.
    TextBox(Text),
    /// A shell at its prompt in Windows Terminal.
    WindowsTerminal,
    /// File Explorer on a folder of empty files named as those in this
    /// folder beside the scenario.
    ExplorerFolder(String),
    /// Windows' File Explorer Options, a dialog of classic controls, which no
    /// step may confirm, so that it changes no setting.
    FolderOptions,
    /// A browser on a page, with a profile of the run's own.
    WebPage {
        /// The browser, which the scenario always names.
        browser: Browser,
        /// The page's file, beside the scenario, which refers to no other:
        /// it alone is copied to where Edge reads it.
        page: String,
        /// The accessible name of the element the page gives the focus as it
        /// loads.
        focus: String,
    },
    /// A program that is no part of Windows, the release the harness pins, with
    /// settings of the run's own.
    Application(Application),
}

/// A browser that a [`Fixture::WebPage`] opens its page in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browser {
    /// Microsoft Edge: `edge`.
    Edge,
}

impl Browser {
    fn parse(written: &str) -> Result<Self, String> {
        match written {
            "edge" => Ok(Self::Edge),
            _ => Err(format!(
                "{written:?} is no browser a web-page opens in; today there is edge"
            )),
        }
    }
}

impl Fixture {
    /// Its name, which `front` takes.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Notepad(_) => "notepad",
            Self::TextBox(_) => "text-box",
            Self::WindowsTerminal => "windows-terminal",
            Self::ExplorerFolder(_) => "explorer-folder",
            Self::FolderOptions => "folder-options",
            Self::WebPage { .. } => "web-page",
            Self::Application(_) => "application",
        }
    }

    pub(super) fn parse(written: &str) -> Result<Self, String> {
        let (name, rest) = head(written);
        let argument = rest.split_once('=').filter(|(_, value)| !value.is_empty());
        let shown = |value: &str| {
            Ok::<_, String>(if value.starts_with('"') {
                Text::Inline(text::read(value)?)
            } else {
                Text::File(value.to_owned())
            })
        };
        match (name, argument) {
            ("notepad", Some(("text", value))) => shown(value).map(Self::Notepad),
            ("text-box", Some(("text", value))) => shown(value).map(Self::TextBox),
            ("explorer-folder", Some(("files", folder))) => {
                Ok(Self::ExplorerFolder(folder.to_owned()))
            }
            ("web-page", _) => Self::web_page(written),
            ("application", _) => Application::parse(rest).map(Self::Application),
            _ if written == "windows-terminal" => Ok(Self::WindowsTerminal),
            _ if written == "folder-options" => Ok(Self::FolderOptions),
            _ => Err(format!("{written:?} is no fixture with its argument")),
        }
    }

    fn web_page(written: &str) -> Result<Self, String> {
        let parts = written
            .strip_prefix("web-page browser=")
            .and_then(|rest| rest.split_once(" page="))
            .and_then(|(browser, rest)| Some((browser, rest.split_once(" focus=")?)))
            .filter(|(_, (page, focus))| !page.is_empty() && !focus.is_empty());
        let Some((browser, (page, focus))) = parts else {
            return Err(format!(
                "{written:?} is not web-page browser=<browser> page=<file> focus=<name>, the name of what the page gives the focus"
            ));
        };
        Ok(Self::WebPage {
            browser: Browser::parse(browser)?,
            page: page.to_owned(),
            focus: focus.to_owned(),
        })
    }
}
