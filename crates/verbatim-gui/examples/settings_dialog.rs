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
//!   `general` or `audio`.
//! - The second is what each change comes to: `taken`, the default, `refused` or
//!   `unsaved`.

#![allow(
    clippy::print_stderr,
    clippy::unwrap_used,
    reason = "a program for a person at the desktop"
)]

use std::cell::RefCell;
use std::env;

use verbatim_config::ConfigValue;
use verbatim_config::dialog::{Change, FromDialog, PageId, Problem, Shown, ToDialog};
use verbatim_config::pages::{Kind, pages};
use verbatim_gui::{FromGui, menu};

/// What becomes of each change.
#[derive(Clone, Copy)]
enum Outcome {
    Taken,
    Refused,
    Unsaved,
}

/// Each control's first value: a check box checked, a list's second option, a
/// slider at its end.
fn shown() -> Shown {
    let controls = pages().into_iter().flat_map(|page| page.controls);
    let values = controls.map(|control| {
        let value = match control.kind {
            Kind::Check => ConfigValue::Flag(true),
            Kind::Choice(options) => ConfigValue::Text(options.into_iter().nth(1).unwrap().value),
            Kind::Number { most, .. } => ConfigValue::Integer(most.into()),
        };
        (control.setting, value)
    });
    Shown {
        values: values.collect(),
        choices: Vec::new(),
        synthesizer: None,
    }
}

/// What the change of `changes` comes to: `values` as they are after it, and what
/// is wrong.
fn answer(outcome: Outcome, changes: Vec<Change>, values: &mut Shown) -> Vec<Problem> {
    if matches!(outcome, Outcome::Refused) {
        let named = changes.into_iter().map(|change| change.setting);
        return named.map(Problem::NotAllowed).collect();
    }
    for Change { setting, value } in changes {
        let mut held = values.values.iter_mut();
        held.find(|(of, _)| *of == setting).unwrap().1 = value;
    }
    match outcome {
        Outcome::Unsaved => vec![Problem::NotSaved],
        Outcome::Taken | Outcome::Refused => Vec::new(),
    }
}

fn main() {
    let mut arguments = env::args().skip(1);
    let page = match arguments.next().as_deref() {
        Some("settings") | None => PageId::settings(),
        Some("general") => PageId::general(),
        Some("audio") => PageId::audio(),
        Some(other) => return eprintln!("no page is named {other}"),
    };
    let outcome = match arguments.next().as_deref() {
        Some("taken") | None => Outcome::Taken,
        Some("refused") => Outcome::Refused,
        Some("unsaved") => Outcome::Unsaved,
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
