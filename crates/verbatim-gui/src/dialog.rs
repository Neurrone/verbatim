//! The settings dialog's state, with no window: what each control shows and
//! whether its change was sent, and whether the window waits for a keep.
//!
//! - A control's change waits here until OK or Apply sends it in a keep, and goes
//!   back to waiting where Core took nothing of that keep. A value Core shows is
//!   taken by a control whose change does not wait, once its keep is answered.
//! - A value its control asks about first ([`Question`]) is sent only once the user
//!   has said yes to it. A no leaves it in the control, neither sent nor in the way
//!   of closing, and the next OK or Apply asks again.
//! - The check boxes of one list are one choice: a change of any has them all wait,
//!   and so go in one keep ([`check_list`]).
//! - The audio device is judged by itself: a keep of which only that was refused was
//!   taken, and the control shows the device Core has.
//! - A setting of the running synthesizer's own is sent as it is changed, to be
//!   heard, and never in a keep: Core keeps what was tried ([`own`]). When another
//!   synthesizer runs, only these controls are made anew, and those whose setting
//!   each synthesizer has its own value of are the new one's. Every other keeps its
//!   change.
//! - One keep is out at a time. OK closes the window once a keep is answered as
//!   good and no control was changed since, nor anything tried; otherwise it sends one
//!   more.
//! - The window's state ends before any widget does, so that nothing is sent
//!   after [`FromDialog::Cancel`], whatever a control that is being destroyed
//!   tells.
//!
//! Select Synthesizer is a window of its own, open or not beside the settings
//! dialog's ([`select`]).

use std::num::NonZeroU64;

use verbatim_config::ConfigValue;
use verbatim_config::dialog::{
    Change, ChangeNumber, Choice, FromDialog, How, Notice, PageId, Problem, SaveFailure, SettingAt,
    Shown, ToDialog, Words,
};
use verbatim_config::pages::{Control, Kind, Page, Question};
use verbatim_log::{self as log, Category};
use verbatim_model::synth::ids;

use check_list::Together;
pub(crate) use devices::DevicesShown;
use own::Tried;
pub(crate) use select::SelectView;
use select::{Select, Switch};

/// A control's place among all of the dialog's, the pages' one after the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ControlAt(pub(crate) usize);

/// The settings dialog, open or not, over the whole run.
#[derive(Debug)]
pub(crate) struct Dialog {
    /// The number of the newest change sent, by any window; 0 before the first.
    sent: u64,
    /// The window's state, while it is open.
    window: Option<Window>,
    /// Select Synthesizer's, while it is open.
    select: Option<Select>,
    /// Each page Core asked to show after what a box is to tell of, until that box
    /// is up, under which it is refused as one that came later would be.
    behind: Vec<ToDialog>,
}

/// What an open window holds.
#[derive(Debug)]
struct Window {
    controls: Vec<Held>,
    /// The lists of check boxes among them.
    lists: Vec<Together>,
    /// Those of the running synthesizer's own settings.
    own: Vec<Held<Tried>>,
    stage: Stage,
}

/// Whether a keep of the window is out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// None is.
    Open,
    /// The keep of this number is.
    Keeping {
        number: ChangeNumber,
        then: Then,
        /// Whether something was tried since, which the keep does not have.
        tried_since: bool,
    },
}

/// What the window does once a keep is answered as good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    /// It stays, as Apply asks.
    Stay,
    /// It closes, as OK asks.
    Close,
}

/// A control and what it holds, its change as a `C`.
#[derive(Debug)]
struct Held<C = Waiting> {
    control: Control,
    /// What there is to choose from, where it is a list. Of the audio devices there is
    /// nothing until their page is shown, nor where the system gave no list.
    options: Vec<Choice>,
    /// The value Core showed last; none where Core has no such setting, or no value
    /// this control can show.
    core: Option<ConfigValue>,
    /// The user's change of it, which the control shows instead.
    change: Option<C>,
}

/// A change Core has not answered.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Waiting {
    /// Not yet sent.
    Edited(ConfigValue, Said),
    /// Not yet sent, and not the user's: the audio device Core has is not among those
    /// listed, so this one is asked for. It ends once Core has one that is.
    Fallback(ConfigValue),
    /// Sent in the keep of this number.
    Sent(ChangeNumber, ConfigValue),
}

/// What the user said of a change its control asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    /// Nothing yet, or nothing is to be asked.
    Nothing,
    /// To keep it.
    Yes,
    /// Not to.
    No,
}

/// What a control's widget is to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct View {
    /// Its value as the widget holds it ([`position`]); none leaves the widget's.
    pub(crate) position: Option<i32>,
    /// Whether the user can change it.
    pub(crate) available: bool,
}

/// What OK or Apply comes to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    /// This is sent.
    Keep(FromDialog),
    /// The user is asked this first, and what is said goes to [`Dialog::said`].
    First(ToAsk),
}

/// A question, and what waits for it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ToAsk {
    /// What to ask.
    pub(crate) question: Question,
    /// The control whose change it is about.
    control: ControlAt,
    /// What was pressed.
    then: Then,
}

/// What Core's messages come to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Taken {
    /// What becomes of the window.
    pub(crate) next: Next,
    /// Whether the controls of the synthesizer's own settings were made anew.
    pub(crate) own_anew: bool,
    /// Whether Select Synthesizer closes: its state has ended.
    pub(crate) select_closes: bool,
    /// The page of the settings dialog to show, the newest asked for.
    pub(crate) shows: Option<PageId>,
    /// Whether Select Synthesizer is to be shown.
    pub(crate) shows_select: bool,
    /// What to tell the user of, in order.
    pub(crate) failures: Vec<Failure>,
}

/// What becomes of the window.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Nothing.
    Stay,
    /// It stays, and what Apply asked for is kept, so the focus goes to the list
    /// of categories, as NVDA's does (`nvda/source/gui/settingsDialogs.py`,
    /// `onApply` of both dialogs and `postInit`), unless the user has moved it since
    /// Apply: NVDA's Apply keeps the user waiting, and this one does not.
    Applied,
    /// It stays until this too is answered.
    Post(FromDialog),
    /// It stays, and OK is pressed for the user once nothing else waits, since it
    /// has something to ask first.
    PressOk,
    /// It closes: its state has ended.
    Close,
}

/// What the user is told of in a box.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// Nothing of the open window's keep was taken, because of the controls with
    /// these labels.
    NotTaken(Vec<Words>, Asker),
    /// Nothing of the open settings dialog's keep was taken, because what is checked
    /// in a list breaks its rule.
    AgainstRule {
        /// The rule.
        rule: Words,
        /// The title of the list's page.
        page: Words,
        /// The list's label.
        list: Words,
    },
    /// The synthesizer called this did not start.
    CouldNotStart(Words, Asker),
    /// The audio device chosen did not open, and the one before stays.
    DeviceNotOpened(Asker),
    /// The open settings dialog's audio device was not taken, since one chosen before
    /// it is still being opened.
    DeviceStillChanging,
    /// The settings file was not written for a keep.
    NotSaved(Asker),
    /// It was not for the command that saves it.
    ConfigurationNotSaved(SaveFailure),
    /// The settings file could not be used as Verbatim started.
    SettingsFileFailed,
}

/// Whose keep it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asker {
    /// The open settings dialog's.
    Settings,
    /// The open Select Synthesizer's.
    Select,
    /// One that has closed.
    Closed,
}

/// The lists that only Core knows, as it shows them.
pub(crate) type Lists = [(SettingAt, Vec<Choice>)];

/// What `control` has to choose from, of Core's `lists` where it is one of them:
/// nothing where it is no list.
pub(crate) fn options<'a>(control: &'a Control, lists: &'a Lists) -> &'a [Choice] {
    match &control.kind {
        Kind::Choice(options) => options,
        Kind::ListOfCore | Kind::Named { .. } => {
            let mut lists = lists.iter();
            let of = lists.find(|(setting, _)| *setting == control.setting);
            if of.is_none() {
                log::defect!(
                    Category::Gui,
                    setting = ?control.setting,
                    "Core shows no list for a control that has one of Core's"
                );
            }
            of.map_or(&[], |(_, options)| options)
        }
        Kind::Check | Kind::AudioDevices { .. } | Kind::Number { .. } | Kind::Typed { .. } => &[],
    }
}

/// `value` as a widget of `kind` holds it: 1 or 0 for a check box, its place among
/// the `options` of a list, or the number; none where the control cannot show it. An
/// audio device that is not among them is shown as the first.
fn position(kind: &Kind, options: &[Choice], value: &ConfigValue) -> Option<i32> {
    match (kind, value) {
        (Kind::Check, ConfigValue::Flag(on)) => Some(i32::from(*on)),
        (Kind::Choice(_) | Kind::ListOfCore | Kind::Named { .. }, ConfigValue::Text(chosen)) => {
            options
                .iter()
                .position(|option| option.value == *chosen)
                .and_then(|place| i32::try_from(place).ok())
        }
        (Kind::AudioDevices { .. }, ConfigValue::Text(chosen)) => {
            (!options.is_empty()).then(|| {
                let mut options = options.iter();
                let place = options.position(|option| option.value == *chosen);
                place
                    .and_then(|place| i32::try_from(place).ok())
                    .unwrap_or(0)
            })
        }
        (
            Kind::Number { least, most, .. } | Kind::Typed { least, most },
            ConfigValue::Integer(number),
        ) => i32::try_from(*number)
            .ok()
            .filter(|number| (*least..=*most).contains(number)),
        (
            Kind::Check
            | Kind::Choice(_)
            | Kind::ListOfCore
            | Kind::AudioDevices { .. }
            | Kind::Named { .. }
            | Kind::Number { .. }
            | Kind::Typed { .. },
            ConfigValue::Flag(_) | ConfigValue::Text(_) | ConfigValue::Integer(_),
        ) => None,
    }
}

/// The value a widget of `kind` at `position` has: [`position`] the other way. The
/// user cannot move one that only names what is chosen.
fn value(kind: &Kind, options: &[Choice], position: i32) -> Option<ConfigValue> {
    match kind {
        Kind::Check => match position {
            0 => Some(ConfigValue::Flag(false)),
            1 => Some(ConfigValue::Flag(true)),
            _ => None,
        },
        Kind::Choice(_) | Kind::ListOfCore | Kind::AudioDevices { .. } => options
            .get(usize::try_from(position).ok()?)
            .map(|option| ConfigValue::Text(option.value.clone())),
        Kind::Named { .. } => None,
        Kind::Number { least, most, .. } | Kind::Typed { least, most } => (*least..=*most)
            .contains(&position)
            .then(|| ConfigValue::Integer(position.into())),
    }
}

/// The value of `setting` among those Core has `shown`.
fn value_among<'s>(shown: &'s Shown, setting: &SettingAt) -> Option<&'s ConfigValue> {
    let found = shown.values.iter().find(|(of, _)| of == setting);
    found.map(|(_, value)| value)
}

impl<C> Held<C> {
    /// `control`, whose list is among `lists` where Core has it, at `value`.
    fn new(control: &Control, lists: &Lists, value: Option<&ConfigValue>) -> Self {
        let mut held = Self {
            control: control.clone(),
            options: options(control, lists).to_vec(),
            core: None,
            change: None,
        };
        held.show(value);
        held
    }

    /// `control` with what Core has `shown` of it.
    fn shown(control: &Control, shown: &Shown) -> Self {
        Self::new(
            control,
            &shown.choices,
            value_among(shown, &control.setting),
        )
    }

    /// The place its widget is to be at, to show `value`.
    fn position(&self, value: Option<&ConfigValue>) -> Option<i32> {
        position(&self.control.kind, &self.options, value?)
    }

    /// The value its widget has at `position`.
    fn value_at(&self, position: i32) -> Option<ConfigValue> {
        let value = value(&self.control.kind, &self.options, position);
        if value.is_none() {
            log::defect!(
                Category::Gui,
                setting = ?self.control.setting,
                position,
                "a window told of a value its control does not have"
            );
        }
        value
    }

    /// The user moved its widget to `position`, whose value is its change as `made`
    /// has it.
    fn edit(&mut self, position: i32, made: impl FnOnce(ConfigValue) -> C) {
        if let Some(value) = self.value_at(position) {
            self.change = Some(made(value));
        }
    }

    /// Takes `value` as Core's.
    fn show(&mut self, value: Option<&ConfigValue>) {
        let Self {
            control, options, ..
        } = self;
        // An audio device is one before the list of them is there, too.
        let shows = |value: &ConfigValue| match (&control.kind, value) {
            (Kind::AudioDevices { .. }, ConfigValue::Text(_)) => true,
            (kind, value) => position(kind, options, value).is_some(),
        };
        self.core = match value {
            Some(value) if shows(value) => Some(value.clone()),
            other => {
                log::warning!(
                    Category::Gui,
                    setting = ?control.setting, value = ?other,
                    "a control of the settings dialog has no value it can show"
                );
                None
            }
        };
    }
}

impl Held {
    /// The value the control shows.
    const fn value(&self) -> Option<&ConfigValue> {
        match &self.change {
            Some(
                Waiting::Edited(value, _) | Waiting::Fallback(value) | Waiting::Sent(_, value),
            ) => Some(value),
            None => self.core.as_ref(),
        }
    }

    /// What is to be asked before its change is sent.
    fn question(&self) -> Option<&Question> {
        let Some(Waiting::Edited(value, Said::Nothing)) = &self.change else {
            return None;
        };
        let asks = self.control.asks.as_ref();
        asks.filter(|asks| asks.before.contains(value) && self.core.as_ref() != Some(value))
    }

    /// Whether its change is yet to be sent, which a no keeps it from.
    const fn to_send(&self) -> bool {
        matches!(
            self.change,
            Some(Waiting::Edited(_, Said::Nothing | Said::Yes) | Waiting::Fallback(_))
        )
    }
}

impl Window {
    /// The user moved the control at `place` among the synthesizer's own settings.
    fn tries(&mut self, place: usize, position: i32, sent: &mut u64) -> Option<FromDialog> {
        let Some(held) = self.own.get_mut(place) else {
            log::defect!(
                Category::Gui,
                place,
                position,
                "the settings dialog's window told of a setting the synthesizer does not have"
            );
            return None;
        };
        let (number, change) = held.tries(position, || next(sent))?;
        if let Stage::Keeping { tried_since, .. } = &mut self.stage {
            *tried_since = true;
        }
        Some(FromDialog::Change {
            number,
            changes: vec![change],
            how: How::Try,
        })
    }

    fn held(&self, setting: &SettingAt) -> Option<&Held> {
        self.controls
            .iter()
            .find(|held| held.control.setting == *setting)
    }

    fn view(&self, held: &Held) -> View {
        let off = held.control.off_while.as_ref().is_some_and(|check| {
            self.held(check).and_then(|held| held.value()) == Some(&ConfigValue::Flag(true))
        });
        let position = held.position(held.value());
        View {
            position,
            available: position.is_some() && !off,
        }
    }

    /// The first question that is still to be asked, for `then`.
    fn to_ask(&self, then: Then) -> Option<ToAsk> {
        let mut held = self.controls.iter().enumerate();
        held.find_map(|(place, held)| {
            Some(ToAsk {
                question: held.question()?.clone(),
                control: ControlAt(place),
                then,
            })
        })
    }

    /// Sends every waiting change the user did not say no to as the keep `number`,
    /// which may be none: Core saves its file at each.
    fn keep(&mut self, number: ChangeNumber, then: Then) -> FromDialog {
        let mut changes = Vec::new();
        for held in &mut self.controls {
            if let Some(
                Waiting::Edited(value, Said::Nothing | Said::Yes) | Waiting::Fallback(value),
            ) = &held.change
            {
                changes.push(Change {
                    setting: held.control.setting.clone(),
                    value: value.clone(),
                });
                held.change = Some(Waiting::Sent(number, value.clone()));
            }
        }
        self.stage = Stage::Keeping {
            number,
            then,
            tried_since: false,
        };
        FromDialog::Change {
            number,
            changes,
            how: How::Keep,
        }
    }

    /// Takes the `problems` its keep of `number` ended with: what to tell the user of.
    /// Core judges the audio device by itself, so with a problem of that, or of the
    /// save, the changes were taken. With any other nothing was, and they wait again,
    /// but for one of a setting that is no more.
    fn refused(&mut self, number: ChangeNumber, problems: &[Problem]) -> Vec<Failure> {
        let mut named = Vec::new();
        let mut failures = Vec::new();
        let mut broken = Vec::new();
        for problem in problems {
            if let Some(rule) = self.rule_broken(problem) {
                if !broken.contains(&rule) {
                    broken.push(rule);
                }
                continue;
            }
            match problem {
                Problem::NotRunning(setting) if *setting == SettingAt::output_device() => {
                    failures.push(Failure::DeviceStillChanging);
                }
                Problem::CouldNotUse(change) if change.setting == SettingAt::output_device() => {
                    failures.push(Failure::DeviceNotOpened(Asker::Settings));
                }
                Problem::NoSuchSetting(setting)
                | Problem::NotAllowed(setting)
                | Problem::NotRunning(setting) => named.push(
                    self.held(setting)
                        .map_or(Words::Text(setting.name.clone()), |held| {
                            held.control.label.clone()
                        }),
                ),
                Problem::CouldNotUse(change) => log::defect!(
                    Category::Gui,
                    ?change,
                    "the settings dialog was refused what no control of it asks for"
                ),
                Problem::NotSaved => failures.push(Failure::NotSaved(Asker::Settings)),
            }
        }
        if named.is_empty() && broken.is_empty() {
            return failures;
        }
        for held in &mut self.controls {
            if problems.contains(&Problem::NoSuchSetting(held.control.setting.clone())) {
                held.core = None;
                held.change = None;
            } else if let Some(Waiting::Sent(sent, value)) = &held.change
                && *sent == number
            {
                held.change = Some(Waiting::Edited(value.clone(), Said::Nothing));
            }
        }
        failures.extend(broken);
        if !named.is_empty() {
            failures.push(Failure::NotTaken(named, Asker::Settings));
        }
        failures
    }

    /// Takes what Core shows, once it has `answered` every change up to a number:
    /// whether the controls of the synthesizer's own settings were made anew.
    fn show(&mut self, shown: &Shown, answered: Option<ChangeNumber>) -> bool {
        // A try or another window's keep may be answered before the window's own, which
        // may wait for an audio device: until then its controls stay as they are.
        let out = match self.stage {
            Stage::Keeping { number, .. } => Some(number),
            Stage::Open => None,
        };
        for held in &mut self.controls {
            if let Some(Waiting::Sent(number, value)) = &held.change
                && out != Some(*number)
            {
                held.core = Some(value.clone());
                held.change = None;
            }
            let setting = &held.control.setting;
            match &shown.synthesizer {
                // In a switch Core shows the settings of the one on its way, and these
                // stay until one runs.
                None if setting.is_of_each_synthesizer() => continue,
                None => {}
                Some(running) => {
                    let now = setting.moved_to(&running.synthesizer);
                    if let Some(now) = now.filter(|now| now != setting) {
                        let control = Control {
                            setting: now,
                            ..held.control.clone()
                        };
                        *held = Held::shown(&control, shown);
                    }
                }
            }
            held.show(value_among(shown, &held.control.setting));
            if matches!(held.change, Some(Waiting::Fallback(_))) && held.has_listed() {
                held.change = None;
            }
        }
        if let Some(running) = &shown.synthesizer {
            return own::show(&mut self.own, running, answered);
        }
        for held in &mut self.own {
            held.settle(answered);
        }
        false
    }
}

/// The synthesizer that `change` names did not start, or the audio device did not
/// open, told over `asker`'s window. A synthesizer is called as the list calls it.
fn could_not_use(change: &Change, asker: Asker) -> Failure {
    if change.setting == SettingAt::output_device() {
        return Failure::DeviceNotOpened(asker);
    }
    let name = match &change.value {
        ConfigValue::Text(id) => ids::message(id).map_or_else(
            || Words::Text(id.clone()),
            |message| Words::Message(message.into()),
        ),
        ConfigValue::Flag(_) | ConfigValue::Integer(_) => {
            log::defect!(Category::Gui, ?change, "no synthesizer has such a name");
            Words::Text(change.setting.name.clone())
        }
    };
    Failure::CouldNotStart(name, asker)
}

impl Dialog {
    /// The dialog, not yet opened.
    pub(crate) const fn new() -> Self {
        Self {
            sent: 0,
            window: None,
            select: None,
            behind: Vec::new(),
        }
    }

    /// A window of `pages` opens with what Core has `shown`.
    pub(crate) fn open(&mut self, pages: &[Page], shown: &Shown) {
        let controls = pages.iter().flat_map(Page::controls);
        self.window = Some(Window {
            controls: controls
                .map(|control| Held::shown(control, shown))
                .collect(),
            lists: check_list::of(pages),
            own: shown.synthesizer.as_ref().map_or_else(Vec::new, own::of),
            stage: Stage::Open,
        });
    }

    /// The GUI shuts down: both windows' states end.
    pub(crate) fn shut_down(&mut self) {
        self.window = None;
        self.select = None;
        self.behind.clear();
    }

    /// Whether a page waits for a box to be up.
    pub(crate) const fn has_behind(&self) -> bool {
        !self.behind.is_empty()
    }

    /// What waited for a box to be up.
    pub(crate) fn behind_a_box(&mut self) -> Vec<ToDialog> {
        std::mem::take(&mut self.behind)
    }

    /// What each control's widget is to show, in their order; none where no
    /// window is open.
    pub(crate) fn views(&self) -> Vec<View> {
        self.window.as_ref().map_or_else(Vec::new, |window| {
            let views = window.controls.iter().map(|held| window.view(held));
            views.collect()
        })
    }

    /// The controls of the synthesizer's own settings; none where no window is open.
    pub(crate) fn own_controls(&self) -> impl Iterator<Item = &Control> {
        let own = self.window.iter().flat_map(|window| &window.own);
        own.map(|held| &held.control)
    }

    /// What the widget of each of them is to show, in their order.
    pub(crate) fn own_views(&self) -> Vec<View> {
        let own = self.window.iter().flat_map(|window| &window.own);
        let views = own.map(|held| {
            let value = held.value();
            View {
                position: held.position(value),
                available: value.is_some(),
            }
        });
        views.collect()
    }

    /// The user moved the widget at `place` among the synthesizer's own settings to
    /// `position`: the try to send.
    pub(crate) fn tried(&mut self, place: usize, position: i32) -> Option<FromDialog> {
        self.window.as_mut()?.tries(place, position, &mut self.sent)
    }

    /// The user asks for the page that `control` opens.
    pub(crate) fn enters(&self, ControlAt(control): ControlAt) -> Option<FromDialog> {
        let held = self.window.as_ref()?.controls.get(control)?;
        match &held.control.kind {
            Kind::Named { enter, .. } => Some(FromDialog::Open {
                page: enter.clone(),
            }),
            Kind::Check
            | Kind::Choice(_)
            | Kind::ListOfCore
            | Kind::AudioDevices { .. }
            | Kind::Number { .. }
            | Kind::Typed { .. } => None,
        }
    }

    /// The user moved the widget of `control` to `position`. A widget that tells of
    /// it once its window's state has ended is not heard.
    pub(crate) fn edited(&mut self, ControlAt(control): ControlAt, position: i32) {
        let Some(window) = &mut self.window else {
            return;
        };
        if let Some(held) = window.controls.get_mut(control) {
            held.edit(position, |value| Waiting::Edited(value, Said::Nothing));
            window.wait_together(control);
        } else {
            log::defect!(
                Category::Gui,
                control,
                position,
                "the settings dialog's window told of a control it does not have"
            );
        }
    }

    /// OK: what to send or to ask, if anything. The window closes once all is kept.
    pub(crate) fn ok(&mut self) -> Option<Asked> {
        self.asked(Then::Close)
    }

    /// Apply: what to send or to ask, if anything.
    pub(crate) fn apply(&mut self) -> Option<Asked> {
        self.asked(Then::Stay)
    }

    /// A button is pressed: what was said no to before is asked again.
    fn asked(&mut self, asked: Then) -> Option<Asked> {
        let window = self.window.as_mut()?;
        match &mut window.stage {
            Stage::Open => {}
            Stage::Keeping { then, .. } if *then == Then::Stay && asked == Then::Close => {
                *then = Then::Close;
            }
            // It is under way, and what was changed since waits.
            Stage::Keeping { .. } => return None,
        }
        for held in &mut window.controls {
            if let Some(Waiting::Edited(_, said @ Said::No)) = &mut held.change {
                *said = Said::Nothing;
            }
        }
        self.go_on(asked)
    }

    /// Asks what is still to be asked, or sends the keep, unless one is out.
    fn go_on(&mut self, then: Then) -> Option<Asked> {
        let window = self.window.as_mut()?;
        if window.stage != Stage::Open {
            return None;
        }
        if let Some(first) = window.to_ask(then) {
            return Some(Asked::First(first));
        }
        Some(Asked::Keep(window.keep(next(&mut self.sent), then)))
    }

    /// The user said yes to what was `asked`, or no: what to send or to ask next. A
    /// window that has ended meanwhile sends nothing.
    pub(crate) fn said(&mut self, asked: &ToAsk, yes: bool) -> Option<Asked> {
        let window = self.window.as_mut()?;
        let ControlAt(control) = asked.control;
        let held = window.controls.get_mut(control)?;
        if let Some(Waiting::Edited(_, said)) = &mut held.change {
            *said = if yes { Said::Yes } else { Said::No };
        }
        self.go_on(asked.then)
    }

    /// Cancel, Escape or the window's close button: the window's state ends, and
    /// this is the last it sends.
    pub(crate) fn cancel(&mut self) -> Option<FromDialog> {
        self.window.take().map(|_| FromDialog::Cancel)
    }

    /// Takes all Core has `told`, in order, and the newest of what it shows.
    pub(crate) fn take(&mut self, told: &[ToDialog]) -> Taken {
        let mut taken = Taken {
            next: Next::Stay,
            own_anew: false,
            select_closes: false,
            shows: None,
            shows_select: false,
            failures: Vec::new(),
        };
        let mut newest = None;
        let mut answered = None;
        for told in told {
            match told {
                ToDialog::Show { page, shown } => {
                    newest = Some(shown);
                    if !taken.failures.is_empty() {
                        self.behind.push(told.clone());
                    } else if *page == PageId::synthesizer() {
                        taken.shows_select = true;
                    } else {
                        taken.shows = Some(page.clone());
                    }
                }
                ToDialog::Answer {
                    number,
                    shown,
                    problems,
                } => {
                    newest = Some(shown);
                    answered = answered.max(Some(*number));
                    self.answered(*number, problems, &mut taken);
                }
                ToDialog::Notice(Notice::SettingsFileFailed) => {
                    taken.failures.push(Failure::SettingsFileFailed);
                }
                ToDialog::Notice(Notice::NotSaved(why)) => {
                    taken.failures.push(Failure::ConfigurationNotSaved(*why));
                }
            }
        }
        if let (Some(window), Some(shown)) = (&mut self.window, newest) {
            taken.own_anew = window.show(shown, answered);
        }
        if let (Some(select), Some(shown)) = (&mut self.select, newest) {
            select.show(shown);
        }
        taken
    }

    /// Takes the answer of the change `number` into `taken`.
    fn answered(&mut self, number: ChangeNumber, problems: &[Problem], taken: &mut Taken) {
        if let Some(select) = &mut self.select
            && select.switch == Switch::Asked(number)
        {
            if problems.is_empty() {
                self.select = None;
                taken.select_closes = true;
            } else {
                taken.failures.extend(select.refused(problems));
            }
            return;
        }
        let waiting = self.window.as_mut().and_then(|window| match window.stage {
            Stage::Keeping {
                number: out,
                then,
                tried_since,
            } if out == number => Some((window, then, tried_since)),
            Stage::Keeping { .. } | Stage::Open => None,
        });
        let Some((window, then, tried_since)) = waiting else {
            // Of a window that has closed, only a synthesizer or an audio device that
            // could not be used and a failed save are still news.
            let failures = problems.iter().filter_map(|problem| match problem {
                Problem::CouldNotUse(change) => Some(could_not_use(change, Asker::Closed)),
                Problem::NotSaved => Some(Failure::NotSaved(Asker::Closed)),
                Problem::NoSuchSetting(_) | Problem::NotAllowed(_) | Problem::NotRunning(_) => None,
            });
            taken.failures.extend(failures);
            return;
        };
        window.stage = Stage::Open;
        if !problems.is_empty() {
            taken.failures.extend(window.refused(number, problems));
            return;
        }
        taken.next = match then {
            Then::Stay => Next::Applied,
            Then::Close if window.to_ask(then).is_some() => Next::PressOk,
            Then::Close if tried_since || window.controls.iter().any(Held::to_send) => {
                Next::Post(window.keep(next(&mut self.sent), Then::Close))
            }
            Then::Close => {
                self.window = None;
                Next::Close
            }
        };
    }
}

/// The number of the next change, after the `sent` newest.
fn next(sent: &mut u64) -> ChangeNumber {
    *sent = sent.saturating_add(1);
    ChangeNumber(NonZeroU64::new(*sent).unwrap_or(NonZeroU64::MIN))
}

mod check_list;
mod devices;
mod own;
mod select;
pub(crate) mod window;

#[cfg(test)]
mod check_list_tests;
#[cfg(test)]
mod device_tests;
#[cfg(test)]
mod own_tests;
#[cfg(test)]
mod select_tests;
#[cfg(test)]
mod tests;
