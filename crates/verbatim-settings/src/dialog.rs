//! The messages between the settings dialog and Core, declared here once: Core,
//! the recording and the GUI carry the same values whole.
//!
//! The dialog never waits for Core. It posts a [`FromDialog`], and Core's
//! [`ToDialog`] comes back when it is ready: an [`Open`](FromDialog::Open) is
//! answered by [`ToDialog::Show`], a [`Change`](FromDialog::Change) by one
//! [`ToDialog::Answer`] of its number, and [`Cancel`](FromDialog::Cancel) by
//! nothing of its own: where it undoes a try, the answer of the newest one undone
//! comes, a second time if it came before, once speech has gone back. A
//! [`Try`](How::Try) that another follows before speech has answered may have none of
//! its own: the answer of a later one settles it. A [`ToDialog::Notice`] answers
//! nothing: it is a box of Core's own.

use std::borrow::Cow;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use verbatim_model::synth::RunningSynth;

use crate::ConfigValue;

/// What the GUI's thread tells Core.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FromDialog {
    /// The user asks for this page.
    Open {
        /// The page.
        page: PageId,
    },
    /// The user changed settings, or presses OK or Apply.
    Change {
        /// Its number, which its answer repeats.
        number: ChangeNumber,
        /// The settings with their new values. A keep names those never sent,
        /// which may be none.
        changes: Vec<Change>,
        /// What is asked of them.
        how: How,
    },
    /// The dialog closes without keeping what was tried.
    Cancel,
}

/// What Core tells the GUI's thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToDialog {
    /// Open the window at this page, or bring it there.
    Show {
        /// The page asked for.
        page: PageId,
        /// What it shows.
        shown: Shown,
    },
    /// What became of a change.
    Answer {
        /// The change's number.
        number: ChangeNumber,
        /// What every open window is to show now.
        shown: Shown,
        /// What went wrong: nothing where there is none.
        problems: Vec<Problem>,
    },
    /// Tell the user of this in a box, whatever windows are open.
    ///
    /// **Provisional:** Dickson let it be built (2026-12-28) and has not ruled on it.
    Notice(Notice),
}

/// What Core tells the user of in a box and no change of the dialog's asked for.
///
/// **Provisional,** with [`ToDialog::Notice`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Notice {
    /// The settings file could not be used as Core started, so the defaults are.
    SettingsFileFailed,
    /// The command that saves the settings could not write their file.
    NotSaved(SaveFailure),
}

/// Why the settings file was not written, as far as NVDA's words tell it apart
/// (`nvda/source/gui/__init__.py` 246 to 262).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SaveFailure {
    /// Windows denied the write, as on a disk that is only read.
    Denied,
    /// Anything else, such as a full disk.
    Other,
}

/// The saver's word on a write of the settings file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "OutcomeLine", into = "OutcomeLine")]
pub enum SaveOutcome {
    /// The file holds the settings.
    Written,
    /// It does not.
    Failed(SaveFailure),
}

/// A [`SaveOutcome`] as a recording's line holds it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum OutcomeLine {
    /// Whether it was written: `false` is a write that Windows denied.
    Written(bool),
    /// It failed for this.
    Failed(SaveFailure),
}

impl From<OutcomeLine> for SaveOutcome {
    fn from(line: OutcomeLine) -> Self {
        match line {
            OutcomeLine::Written(true) => Self::Written,
            OutcomeLine::Written(false) => Self::Failed(SaveFailure::Denied),
            OutcomeLine::Failed(why) => Self::Failed(why),
        }
    }
}

impl From<SaveOutcome> for OutcomeLine {
    fn from(outcome: SaveOutcome) -> Self {
        match outcome {
            SaveOutcome::Written => Self::Written(true),
            SaveOutcome::Failed(SaveFailure::Denied) => Self::Written(false),
            SaveOutcome::Failed(why @ SaveFailure::Other) => Self::Failed(why),
        }
    }
}

/// The number of one [`FromDialog::Change`], which the GUI's thread counts up
/// over all its windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ChangeNumber(pub NonZeroU64);

/// What waits for the settings file to be written, a keep or the command that saves
/// it: what a save carries to the saver, and the saver's word back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WaitingKeep {
    /// All that it named is in what is saved. Its line is the number alone.
    Whole(ChangeNumber),
    /// All but the audio device, which is judged by itself.
    ButDevice {
        /// The change.
        number: ChangeNumber,
        /// What went wrong with the device.
        device: Box<Problem>,
    },
    /// No keep: a command. Its line is the command's name.
    Command(SavingCommand),
}

/// A command that is told of what became of its save.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavingCommand {
    /// NVDA's `script_saveConfiguration`.
    SaveConfiguration,
}

/// What a change asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum How {
    /// Have it heard, until it is kept or the dialog is cancelled.
    Try,
    /// Keep it, with all that was tried, and save the settings file.
    Keep,
}

/// A setting with the value it is to have.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// The setting.
    pub setting: SettingAt,
    /// Its value.
    pub value: ConfigValue,
}

/// A setting by its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingAt {
    /// Whose it is.
    pub owner: Owner,
    /// Its name: for one of Verbatim's own, its path in the settings file, such
    /// as `reader.follow_caret`. It is compared whole and never split at its dots,
    /// since a synthesizer's id in it may have one.
    pub name: String,
}

/// A page of a window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageId {
    /// Whose it is.
    pub owner: Owner,
    /// Its name.
    pub name: String,
}

/// Whose a setting or a page is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Owner {
    /// Verbatim's own.
    Verbatim,
    /// This extension's.
    Extension(ExtensionId),
}

/// An extension by its id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExtensionId(pub String);

/// What the windows show, whole, so that moving between pages asks nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    /// The value of each setting that has a control in one of the
    /// [`windows`](crate::pages::windows), but for the synthesizer's own settings,
    /// which `synthesizer` has.
    pub values: Vec<(SettingAt, ConfigValue)>,
    /// The lists that only Core knows.
    pub choices: Vec<(SettingAt, Vec<Choice>)>,
    /// The synthesizer that runs, each of its settings at the value commands
    /// read; none while none runs, at the start or in a switch, where the value of
    /// `speech.synthesizer` is the one on its way.
    pub synthesizer: Option<RunningSynth>,
}

/// One of a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// The setting's value that chooses it.
    pub value: String,
    /// What it is called.
    pub label: Words,
}

/// What a window says of something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Words {
    /// The message of this id among Verbatim's own.
    Message(Cow<'static, str>),
    /// These words as they are.
    Text(String),
}

/// What went wrong with a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Problem {
    /// There is no such setting.
    NoSuchSetting(SettingAt),
    /// The setting cannot have the value.
    NotAllowed(SettingAt),
    /// The setting cannot be changed now.
    NotRunning(SettingAt),
    /// A synthesizer or an audio device could not be used.
    ///
    /// **Provisional:** that it carries the whole change, so that what tells of
    /// it can name what was chosen after its window has closed.
    CouldNotUse(Change),
    /// The settings file could not be written. What was kept is in use.
    NotSaved,
}
