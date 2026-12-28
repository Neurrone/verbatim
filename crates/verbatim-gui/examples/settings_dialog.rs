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
//!   `general`, `speech`, `audio` or `keyboard`, or `synthesizer` for Select Synthesizer.
//! - The second is what each change comes to: `taken`, the default, by which another
//!   synthesizer runs with its first values, `refused`,
//!   `unsaved`, or `unstarted`, as of a synthesizer that does not start and an audio
//!   device that does not open. With `unlisted` each is taken, and the audio devices
//!   cannot be listed.
//! - The third is how many seconds pass before a keep that names the audio device is
//!   answered, as one that is slow to open has it; none without it.
//!
//! The program ends as the settings dialog is cancelled, unless an answer is still
//! held back: it goes on then, with no window once that is told, and is to be stopped
//! by its process id. So is one opened at Select Synthesizer, which tells Core nothing
//! as it closes.

#![allow(
    clippy::print_stderr,
    clippy::unwrap_used,
    reason = "a program for a person at the desktop"
)]

use std::cell::RefCell;
use std::env;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use verbatim_audio::{AudioError, ListedOutput};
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
    Unlisted,
}

/// Each control's first value while `synthesizer` runs: a check box checked, a list's
/// second option, a slider at its end.
fn shown(synthesizer: &SynthId) -> Shown {
    let windows = windows(synthesizer);
    let controls = windows.iter().flat_map(Page::controls);
    let values = controls.map(|control| {
        let value = match &control.kind {
            Kind::Check => ConfigValue::Flag(true),
            Kind::Choice(options) => ConfigValue::Text(options.get(1).unwrap().value.clone()),
            Kind::AudioDevices { .. } => ConfigValue::Text("default".to_owned()),
            Kind::ListOfCore | Kind::Named { .. } => ConfigValue::Text(synthesizer.0.clone()),
            Kind::Number { most, .. } | Kind::Typed { most, .. } => {
                ConfigValue::Integer((*most).into())
            }
        };
        (control.setting.clone(), value)
    });
    let synthesizers = ids::ALL.map(|id| Choice {
        value: id.to_owned(),
        label: Words::Message(ids::message(id).unwrap().into()),
    });
    Shown {
        values: values.collect(),
        choices: vec![(SettingAt::synthesizer(), synthesizers.into())],
        synthesizer: Some(running(synthesizer)),
    }
}

/// `synthesizer` as it starts: that of Windows with other voices, and with a
/// check box of its own.
fn running(synthesizer: &SynthId) -> RunningSynth {
    let onecore = synthesizer.0 == ids::ONECORE;
    let voices = if onecore {
        ["Microsoft David", "Microsoft Hazel"]
    } else {
        ["English (Great Britain)", "French (France)"]
    };
    let voices = voices.map(|voice| (voice.to_owned(), voice.to_owned()));
    let mut running = RunningSynth {
        synthesizer: synthesizer.clone(),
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
    };
    if onecore {
        let boost = SettingId::new("rate-boost");
        running.settings.push(SettingDescriptor::Toggle {
            id: boost.clone(),
            label_key: "setting-rate-boost".to_owned(),
        });
        running.values.push((boost, SettingValue::Toggle(false)));
    }
    running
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
        Outcome::Taken | Outcome::Unsaved | Outcome::Unlisted => {}
    }
    for Change { setting, value } in changes {
        if let (true, ConfigValue::Text(chosen)) = (setting == SettingAt::synthesizer(), &value) {
            *values = shown(&SynthId::new(chosen));
            continue;
        }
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
        Outcome::Taken | Outcome::Refused | Outcome::Unstarted | Outcome::Unlisted => Vec::new(),
    }
}

fn main() {
    let mut arguments = env::args().skip(1);
    let page = match arguments.next().as_deref() {
        Some("settings") | None => PageId::settings(),
        Some("general") => PageId::general(),
        Some("speech") => PageId::speech(),
        Some("audio") => PageId::audio(),
        Some("keyboard") => PageId::keyboard(),
        Some("synthesizer") => PageId::synthesizer(),
        Some(other) => return eprintln!("no page is named {other}"),
    };
    let outcome = match arguments.next().as_deref() {
        Some("taken") | None => Outcome::Taken,
        Some("refused") => Outcome::Refused,
        Some("unsaved") => Outcome::Unsaved,
        Some("unstarted") => Outcome::Unstarted,
        Some("unlisted") => Outcome::Unlisted,
        Some(other) => return eprintln!("no change comes to {other}"),
    };
    let slow = arguments.next().map(|seconds| seconds.parse().unwrap());
    let slow = Duration::from_secs(slow.unwrap_or(0));
    let (core, gui) = menu();
    let values = RefCell::new(shown(&SynthId::new(ids::ESPEAK)));
    let shown = values.borrow().clone();
    let _ = core.tell(Box::new(ToDialog::Show { page, shown }));
    // Each answer held back has a share of it.
    let held = Arc::new(());
    let tell = Box::new(move |said| match said {
        FromGui::Dialog(FromDialog::Change {
            number, changes, ..
        }) => {
            let mut values = values.borrow_mut();
            let mut settings = changes.iter().map(|change| &change.setting);
            let opens = settings.any(|setting| *setting == SettingAt::output_device());
            let problems = answer(outcome, changes, &mut values);
            let shown = values.clone();
            let answer = Box::new(ToDialog::Answer {
                number,
                shown,
                problems,
            });
            if opens && !slow.is_zero() {
                let (core, held) = (core.clone(), Arc::clone(&held));
                thread::spawn(move || {
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "the time a slow device takes, which the user chose"
                    )]
                    thread::sleep(slow);
                    let _ = core.tell(answer);
                    drop(held);
                });
            } else {
                let _ = core.tell(answer);
            }
        }
        FromGui::Dialog(FromDialog::Cancel) if Arc::strong_count(&held) > 1 => {}
        FromGui::Quit | FromGui::Dialog(FromDialog::Cancel) => drop(core.end()),
        FromGui::Dialog(FromDialog::Open { page }) => {
            let shown = values.borrow().clone();
            let _ = core.tell(Box::new(ToDialog::Show { page, shown }));
        }
        FromGui::Blocked => eprintln!("refused, since a message box is up"),
    });
    let list = Box::new(move || {
        if let Outcome::Unlisted = outcome {
            return Err(AudioError::Device("asked to fail".to_owned()));
        }
        let names = ["Speakers", "Headphones"];
        let outputs = names.map(|name| ListedOutput {
            id: name.to_lowercase(),
            name: Some(name.to_owned()),
        });
        Ok(outputs.to_vec())
    });
    match gui.run(tell, list) {
        Ok(end) => eprintln!("the dialog's program ended: {end:?}"),
        Err(error) => eprintln!("the dialog's program failed: {error}"),
    }
}
