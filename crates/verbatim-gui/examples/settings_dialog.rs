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
//!   `general`, `speech`, `audio` or `keyboard`. After a comma, others that Core shows
//!   while the program runs, each after so many seconds from its start, `synthesizer`
//!   among them for Select Synthesizer, which opens over the dialog:
//!   `audio,synthesizer@10`.
//! - The second is what each change comes to: `taken`, the default, by which another
//!   synthesizer runs with its first values, `refused`,
//!   `unsaved`, or `unstarted`, as of a synthesizer that does not start and an audio
//!   device that does not open. With `unopened` the device alone does not open, and
//!   the rest is taken. With `unlisted` each is taken, and the audio devices cannot be
//!   listed.
//! - The third is how many seconds pass before a keep that names the audio device is
//!   answered, as one that is slow to open has it; none without it.
//! - The fourth is the same for a keep that names the synthesizer.
//!
//! The program ends as the settings dialog is cancelled, unless an answer is still
//! held back: it goes on then, with no window once that is told, and is to be stopped
//! by its process id.

#![allow(
    clippy::print_stderr,
    clippy::unwrap_used,
    reason = "a program for a person at the desktop"
)]

use std::env;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use verbatim_audio::{AudioError, ListedOutput, ListedOutputs};
use verbatim_gui::{FromGui, GuiOutside, menu};
use verbatim_model::synth::{RunningSynth, Setting, SettingId, SynthId, ids};
use verbatim_settings::ConfigValue;
use verbatim_settings::dialog::{
    Change, ChangeNumber, Choice, FromDialog, PageId, Problem, SettingAt, Shown, ToDialog, Words,
};
use verbatim_settings::gui::ToGui;
use verbatim_settings::pages::{Kind, Page, windows};

/// What becomes of each change.
#[derive(Clone, Copy)]
enum Outcome {
    Taken,
    Refused,
    Unsaved,
    Unstarted,
    Unopened,
    Unlisted,
}

/// Each control's first value while `synthesizer` runs: a check box checked, a list's
/// second option, a slider at its end.
fn shown(synthesizer: &SynthId) -> Shown {
    let windows = windows(synthesizer);
    let controls = windows.iter().flat_map(Page::controls);
    let values = controls.map(|control| {
        let value = match &control.kind {
            Kind::Check | Kind::SkipEffects => ConfigValue::Flag(true),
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
            Setting::Choice {
                id: SettingId::new("voice"),
                label_key: "setting-voice".to_owned(),
                options: voices.to_vec(),
                at: 0,
            },
            Setting::standard_number("rate", "setting-rate", 50),
            Setting::standard_number("inflection", "setting-inflection", 80),
        ],
    };
    if onecore {
        running.settings.push(Setting::Toggle {
            id: SettingId::new("rate-boost"),
            label_key: "setting-rate-boost".to_owned(),
            on: false,
        });
    }
    running
}

/// The page the arguments call `name`.
fn page(name: &str) -> Option<PageId> {
    Some(match name {
        "settings" => PageId::settings(),
        "general" => PageId::general(),
        "speech" => PageId::speech(),
        "audio" => PageId::audio(),
        "keyboard" => PageId::keyboard(),
        "synthesizer" => PageId::synthesizer(),
        _ => return None,
    })
}

/// Does `act` once `wait` has passed.
fn after(wait: Duration, act: impl FnOnce() + Send + 'static) {
    thread::spawn(move || {
        #[expect(clippy::disallowed_methods, reason = "a time the user chose")]
        thread::sleep(wait);
        act();
    });
}

/// The number of the change that `said` asks for, and each setting it names with its
/// value; none where it asks for none.
fn changes(said: FromDialog) -> Option<(ChangeNumber, Vec<Change>)> {
    Some(match said {
        FromDialog::Try {
            number,
            synthesizer,
            setting,
            value,
        } => {
            let setting = SettingAt::of_synthesizer(&synthesizer, &setting);
            (number, vec![Change { setting, value }])
        }
        FromDialog::Keep { number, changes } => (number, changes),
        FromDialog::ChooseSynthesizer {
            number,
            synthesizer: SynthId(chosen),
        } => {
            let (setting, value) = (SettingAt::synthesizer(), ConfigValue::Text(chosen));
            (number, vec![Change { setting, value }])
        }
        FromDialog::Open { .. } | FromDialog::Cancel | FromDialog::SaveConfiguration => {
            return None;
        }
    })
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
        Outcome::Taken | Outcome::Unsaved | Outcome::Unopened | Outcome::Unlisted => {}
    }
    let mut unopened = Vec::new();
    for Change { setting, value } in changes {
        if matches!(outcome, Outcome::Unopened) && setting == SettingAt::output_device() {
            unopened.push(Problem::CouldNotUse(Change { setting, value }));
            continue;
        }
        if let (true, ConfigValue::Text(chosen)) = (setting == SettingAt::synthesizer(), &value) {
            *values = shown(&SynthId::new(chosen));
            continue;
        }
        let RunningSynth {
            synthesizer,
            settings,
        } = values.synthesizer.as_mut().unwrap();
        let of = |own: &Setting| SettingAt::of_synthesizer(synthesizer, own.which());
        if let Some(own) = settings.iter_mut().find(|own| of(own) == setting) {
            *own = own.clone().holding(&value.taken().unwrap()).unwrap();
            continue;
        }
        let mut held = values.values.iter_mut();
        held.find(|(of, _)| *of == setting).unwrap().1 = value;
    }
    match outcome {
        Outcome::Unsaved => vec![Problem::NotSaved],
        Outcome::Unopened => unopened,
        Outcome::Taken | Outcome::Refused | Outcome::Unstarted | Outcome::Unlisted => Vec::new(),
    }
}

fn main() {
    let mut arguments = env::args().skip(1);
    let asked = arguments.next().unwrap_or_else(|| "settings".to_owned());
    let mut asked = asked.split(',');
    let first = asked.next().unwrap();
    let Some(first) = page(first) else {
        return eprintln!("no page is named {first}");
    };
    if first == PageId::synthesizer() {
        return eprintln!("Select Synthesizer opens over the settings dialog: name a page first");
    }
    let mut later = Vec::new();
    for asked in asked {
        let named = asked.split_once('@').and_then(|(name, seconds)| {
            Some((page(name)?, Duration::from_secs(seconds.parse().ok()?)))
        });
        let Some(named) = named else {
            return eprintln!("{asked} is not a page and its seconds");
        };
        later.push(named);
    }
    let outcome = match arguments.next().as_deref() {
        Some("taken") | None => Outcome::Taken,
        Some("refused") => Outcome::Refused,
        Some("unsaved") => Outcome::Unsaved,
        Some("unstarted") => Outcome::Unstarted,
        Some("unopened") => Outcome::Unopened,
        Some("unlisted") => Outcome::Unlisted,
        Some(other) => return eprintln!("no change comes to {other}"),
    };
    let mut slow = || {
        let seconds = arguments.next().map(|seconds| seconds.parse().unwrap());
        Duration::from_secs(seconds.unwrap_or(0))
    };
    let (device, synthesizer) = (slow(), slow());
    let (core, gui) = menu();
    let shown = shown(&SynthId::new(ids::ESPEAK));
    let values = Arc::new(Mutex::new(shown.clone()));
    for (page, wait) in later {
        let (core, values) = (core.clone(), Arc::clone(&values));
        after(wait, move || {
            let shown = values.lock().unwrap().clone();
            let _ = core.tell(ToDialog::Show { page, shown }.into());
        });
    }
    let _ = core.tell(ToDialog::Show { page: first, shown }.into());
    // Each answer held back has a share of it.
    let held = Arc::new(());
    let tell = Box::new(move |said| match said {
        FromGui::Dialog(
            said @ (FromDialog::Try { .. }
            | FromDialog::Keep { .. }
            | FromDialog::ChooseSynthesizer { .. }),
        ) => {
            let (number, changes) = changes(said).unwrap();
            let mut values = values.lock().unwrap();
            let names = |named| changes.iter().any(|change| change.setting == named);
            let slow = if names(SettingAt::output_device()) {
                device
            } else if names(SettingAt::synthesizer()) {
                synthesizer
            } else {
                Duration::ZERO
            };
            let problems = answer(outcome, changes, &mut values);
            let shown = values.clone();
            let answer = ToGui::from(ToDialog::Answer {
                number,
                shown,
                problems,
            });
            if slow.is_zero() {
                let _ = core.tell(answer);
            } else {
                let (core, held) = (core.clone(), Arc::clone(&held));
                after(slow, move || {
                    let _ = core.tell(answer);
                    drop(held);
                });
            }
        }
        FromGui::Dialog(FromDialog::Cancel) if Arc::strong_count(&held) > 1 => {}
        FromGui::Quit | FromGui::Dialog(FromDialog::Cancel) => drop(core.end()),
        FromGui::Dialog(FromDialog::Open { page }) => {
            let shown = values.lock().unwrap().clone();
            let _ = core.tell(ToDialog::Show { page, shown }.into());
        }
        // Only the menu says it, and the example shows none.
        FromGui::Dialog(FromDialog::SaveConfiguration) => {}
        FromGui::Blocked => eprintln!("refused, since a message box is up"),
    });
    let list_outputs = Box::new(move || {
        if let Outcome::Unlisted = outcome {
            return Err(AudioError::Device("asked to fail".to_owned()));
        }
        let outputs = [("Speakers", true), ("Headphones", false)];
        let outputs = outputs.map(|(name, skips_effects)| ListedOutput {
            id: name.to_lowercase(),
            name: Some(name.to_owned()),
            skips_effects,
        });
        Ok(ListedOutputs {
            devices: outputs.to_vec(),
            default_skips_effects: true,
        })
    });
    match gui.run(
        GuiOutside { tell, list_outputs },
        verbatim_recording::recorder::unrecorded(),
    ) {
        Ok(end) => eprintln!("the dialog's program ended: {end:?}"),
        Err(error) => eprintln!("the dialog's program failed: {error}"),
    }
}
