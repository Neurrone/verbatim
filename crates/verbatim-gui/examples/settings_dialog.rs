//! The settings dialog alone, to be heard with another reader: the real window
//! with fixed values, and a stand-in for Core that answers each change as the
//! arguments say. For listening with NVDA, which cannot run beside Verbatim
//! (`books/dev/src/how-to/nvda.md`):
//!
//! ```text
//! cargo build -p verbatim-gui --example settings_dialog
//! cargo xtask nvda capture --launch <path>\settings_dialog.exe --arg general ...
//! ```
//!
//! - The first argument is the page to open: `settings`, as the menu's item does,
//!   `general`, `speech` or `audio`, or `synthesizer` for Select Synthesizer.
//! - The second is what each change comes to: `taken`, the default, `refused`,
//!   `unsaved`, or `unstarted`, as of a synthesizer that does not start.
//!
//! The program ends as the settings dialog is cancelled. Select Synthesizer tells
//! Core nothing as it closes, so a program opened at it goes on with no window, and
//! is to be stopped by its process id.

#![allow(
    clippy::print_stderr,
    clippy::unwrap_used,
    reason = "a program for a person at the desktop"
)]

use std::cell::RefCell;
use std::env;

use verbatim_config::ConfigValue;
use verbatim_config::dialog::{
    Change, Choice, FromDialog, PageId, Problem, SettingAt, Shown, ToDialog, Words,
};
use verbatim_config::pages::{Kind, Page, windows};
use verbatim_gui::{FromGui, menu};
use verbatim_model::synth::{
    RunningSynth, SettingDescriptor, SettingId, SettingValue, SynthId, ids,
};

/// What becomes of each change.
#[derive(Clone, Copy)]
enum Outcome {
    Taken,
    Refused,
    Unsaved,
    Unstarted,
}

/// Each control's first value: a check box checked, a list's second option, a
/// slider at its end.
fn shown() -> Shown {
    let windows = windows(&SynthId::new(ids::ESPEAK));
    let controls = windows.iter().flat_map(Page::controls);
    let values = controls.map(|control| {
        let value = match &control.kind {
            Kind::Check => ConfigValue::Flag(true),
            Kind::Choice(options) => ConfigValue::Text(options.get(1).unwrap().value.clone()),
            Kind::ListOfCore | Kind::Named { .. } => ConfigValue::Text(ids::ESPEAK.to_owned()),
            Kind::Number { most, .. } | Kind::Typed { most, .. } => {
                ConfigValue::Integer((*most).into())
            }
        };
        (control.setting.clone(), value)
    });
    let voices = ["English (Great Britain)", "French (France)"];
    let voices = voices.map(|voice| (voice.to_owned(), voice.to_owned()));
    let synthesizers = ids::ALL.map(|id| Choice {
        value: id.to_owned(),
        label: Words::Message(ids::message(id).unwrap().into()),
    });
    Shown {
        values: values.collect(),
        choices: vec![(SettingAt::synthesizer(), synthesizers.into())],
        synthesizer: Some(RunningSynth {
            synthesizer: SynthId::new(ids::ESPEAK),
            settings: vec![
                SettingDescriptor::Choice {
                    id: SettingId::new("voice"),
                    label_key: "setting-voice".to_owned(),
                    options: voices.to_vec(),
                },
                SettingDescriptor::standard_numeric("rate", "setting-rate"),
            ],
            values: vec![
                (
                    SettingId::new("voice"),
                    SettingValue::Choice(voices[0].0.clone()),
                ),
                (SettingId::new("rate"), SettingValue::Number(50)),
            ],
        }),
    }
}

/// What the change of `changes` comes to: `values` as they are after it, and what
/// is wrong.
fn answer(outcome: Outcome, changes: Vec<Change>, values: &mut Shown) -> Vec<Problem> {
    match outcome {
        Outcome::Refused => {
            let named = changes.into_iter().map(|change| change.setting);
            return named.map(Problem::NotAllowed).collect();
        }
        Outcome::Unstarted => return changes.into_iter().map(Problem::CouldNotUse).collect(),
        Outcome::Taken | Outcome::Unsaved => {}
    }
    for Change { setting, value } in changes {
        let running = values.synthesizer.as_mut().unwrap();
        if let Some(id) = setting.among(&running.synthesizer) {
            let mut own = running.values.iter_mut();
            own.find(|(of, _)| of.0 == id).unwrap().1 = value.taken().unwrap();
            continue;
        }
        let mut held = values.values.iter_mut();
        held.find(|(of, _)| *of == setting).unwrap().1 = value;
    }
    match outcome {
        Outcome::Unsaved => vec![Problem::NotSaved],
        Outcome::Taken | Outcome::Refused | Outcome::Unstarted => Vec::new(),
    }
}

fn main() {
    let mut arguments = env::args().skip(1);
    let page = match arguments.next().as_deref() {
        Some("settings") | None => PageId::settings(),
        Some("general") => PageId::general(),
        Some("speech") => PageId::speech(),
        Some("audio") => PageId::audio(),
        Some("synthesizer") => PageId::synthesizer(),
        Some(other) => return eprintln!("no page is named {other}"),
    };
    let outcome = match arguments.next().as_deref() {
        Some("taken") | None => Outcome::Taken,
        Some("refused") => Outcome::Refused,
        Some("unsaved") => Outcome::Unsaved,
        Some("unstarted") => Outcome::Unstarted,
        Some(other) => return eprintln!("no change comes to {other}"),
    };
    let (core, gui) = menu();
    let values = RefCell::new(shown());
    let shown = values.borrow().clone();
    let _ = core.tell(Box::new(ToDialog::Show { page, shown }));
    let tell = Box::new(move |said| match said {
        FromGui::Dialog(FromDialog::Change {
            number, changes, ..
        }) => {
            let mut values = values.borrow_mut();
            let problems = answer(outcome, changes, &mut values);
            let shown = values.clone();
            let _ = core.tell(Box::new(ToDialog::Answer {
                number,
                shown,
                problems,
            }));
        }
        FromGui::Quit | FromGui::Dialog(FromDialog::Cancel) => drop(core.end()),
        FromGui::Dialog(FromDialog::Open { page }) => {
            let shown = values.borrow().clone();
            let _ = core.tell(Box::new(ToDialog::Show { page, shown }));
        }
        FromGui::Blocked => eprintln!("refused, since a message box is up"),
    });
    match gui.run(tell) {
        Ok(end) => eprintln!("the dialog's program ended: {end:?}"),
        Err(error) => eprintln!("the dialog's program failed: {error}"),
    }
}
