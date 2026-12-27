//! The settings dialog's state, with no window: what each control shows and
//! whether its change was sent, and whether the window waits for a keep.
//!
//! - A control's change waits here until OK or Apply sends it in a keep, and goes
//!   back to waiting where Core took nothing of that keep. A value Core shows is
//!   taken by a control whose change does not wait, once its keep is answered.
//! - A value its control asks about first ([`Question`]) is sent only once the user
//!   has said yes to it. A no leaves it in the control, neither sent nor in the way
//!   of closing, and the next OK or Apply asks again.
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
//! dialog's ([`Select`]).

use std::num::NonZeroU64;

use verbatim_config::ConfigValue;
use verbatim_config::dialog::{
    Change, ChangeNumber, Choice, FromDialog, How, PageId, Problem, SettingAt, Shown, ToDialog,
    Words,
};
use verbatim_config::pages::{Control, Kind, Page, Question};
use verbatim_log::{self as log, Category};
use verbatim_model::synth::ids;

use own::Tried;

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

/// What an open Select Synthesizer holds.
#[derive(Debug)]
struct Select {
    /// The list, whose change is what the user chose last, sent or not, which is
    /// for `switch` to say. It stays where that could not be used, as NVDA's does.
    list: Held<ConfigValue>,
    switch: Switch,
}

/// Whether a synthesizer is being switched to, while Select Synthesizer neither
/// takes a choice nor sends one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Switch {
    /// None is.
    No,
    /// The window asked for it in the keep of this number.
    Asked(ChangeNumber),
    /// One is that a window closed since asked for. It has ended once Core shows a
    /// synthesizer that runs.
    AskedBefore,
}

/// What Select Synthesizer is to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectView {
    /// The place of the synthesizer chosen in the list; none leaves the widget's.
    pub(crate) position: Option<i32>,
    /// Whether it says that a synthesizer is being switched to.
    pub(crate) switching: bool,
}

/// What an open window holds.
#[derive(Debug)]
struct Window {
    controls: Vec<Held>,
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
    /// What there is to choose from, where it is a list.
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
    /// `onApply` of both dialogs and `postInit`).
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
    /// The synthesizer called this did not start.
    CouldNotStart(Words, Asker),
    /// The settings file was not written.
    NotSaved(Asker),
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
        Kind::Check | Kind::Number { .. } | Kind::Typed { .. } => &[],
    }
}

/// `value` as a widget of `kind` holds it: 1 or 0 for a check box, its place among
/// the `options` of a list, or the number; none where the control cannot show it.
fn position(kind: &Kind, options: &[Choice], value: &ConfigValue) -> Option<i32> {
    match (kind, value) {
        (Kind::Check, ConfigValue::Flag(on)) => Some(i32::from(*on)),
        (Kind::Choice(_) | Kind::ListOfCore | Kind::Named { .. }, ConfigValue::Text(chosen)) => {
            options
                .iter()
                .position(|option| option.value == *chosen)
                .and_then(|place| i32::try_from(place).ok())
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
        Kind::Choice(_) | Kind::ListOfCore => options
            .get(usize::try_from(position).ok()?)
            .map(|option| ConfigValue::Text(option.value.clone())),
        Kind::Named { .. } => None,
        Kind::Number { least, most, .. } | Kind::Typed { least, most } => (*least..=*most)
            .contains(&position)
            .then(|| ConfigValue::Integer(position.into())),
    }
}

impl<C> Held<C> {
    /// `control`, whose list is among `lists` where Core has it, with its value among
    /// `values`.
    fn new(control: &Control, lists: &Lists, values: &[(SettingAt, ConfigValue)]) -> Self {
        let mut held = Self {
            control: control.clone(),
            options: options(control, lists).to_vec(),
            core: None,
            change: None,
        };
        held.show(values);
        held
    }

    /// `control` with what Core has `shown` of it.
    fn shown(control: &Control, shown: &Shown) -> Self {
        Self::new(control, &shown.choices, &shown.values)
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

    /// Takes the value it has among `values` as Core's.
    fn show(&mut self, values: &[(SettingAt, ConfigValue)]) {
        let Self {
            control, options, ..
        } = self;
        let value = values
            .iter()
            .find(|(setting, _)| *setting == control.setting)
            .map(|(_, value)| value);
        self.core = match value {
            Some(value) if position(&control.kind, options, value).is_some() => Some(value.clone()),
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
            Some(Waiting::Edited(value, _) | Waiting::Sent(_, value)) => Some(value),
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
            Some(Waiting::Edited(_, Said::Nothing | Said::Yes))
        )
    }
}

impl Held<ConfigValue> {
    /// The value the control shows.
    fn value(&self) -> Option<&ConfigValue> {
        self.change.as_ref().or(self.core.as_ref())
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
        View {
            position: held.position(held.value()),
            available: held.value().is_some() && !off,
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
            if let Some(Waiting::Edited(value, Said::Nothing | Said::Yes)) = &held.change {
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

    /// Takes the refusal of the keep that is out: its changes wait again, but for
    /// one of a setting that is no more. The answer is what `problems` come to.
    fn refused(&mut self, number: ChangeNumber, problems: &[Problem]) -> Option<Failure> {
        let mut named = Vec::new();
        let mut saved = true;
        for problem in problems {
            match problem {
                Problem::NoSuchSetting(setting)
                | Problem::NotAllowed(setting)
                | Problem::NotRunning(setting) => named.push(
                    self.held(setting)
                        .map_or(Words::Text(setting.name.clone()), |held| {
                            held.control.label.clone()
                        }),
                ),
                // TODO(port): with the control that asks for a device
                // (docs/roadmap/gui.md). No control of it sends one today.
                Problem::CouldNotUse(change) => log::defect!(
                    Category::Gui,
                    ?change,
                    "the settings dialog was refused what no control of it asks for"
                ),
                Problem::NotSaved => saved = false,
            }
        }
        if named.is_empty() {
            return (!saved).then_some(Failure::NotSaved(Asker::Settings));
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
        Some(Failure::NotTaken(named, Asker::Settings))
    }

    /// Takes what Core shows, once it has `answered` every change up to a number:
    /// whether the controls of the synthesizer's own settings were made anew.
    fn show(&mut self, shown: &Shown, answered: Option<ChangeNumber>) -> bool {
        for held in &mut self.controls {
            if let Some(Waiting::Sent(number, value)) = &held.change
                && answered >= Some(*number)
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
            held.show(&shown.values);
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

impl Select {
    /// The window opens with what Core has `shown`: at the synthesizer that runs, or
    /// at the one on its way.
    fn new(page: &Page, shown: &Shown) -> Option<Self> {
        let list = page.controls().next()?;
        let switch = match shown.synthesizer {
            Some(_) => Switch::No,
            None => Switch::AskedBefore,
        };
        Some(Self {
            list: Held::shown(list, shown),
            switch,
        })
    }

    /// Takes what Core shows.
    fn show(&mut self, shown: &Shown) {
        self.list.show(&shown.values);
        if self.switch == Switch::AskedBefore && shown.synthesizer.is_some() {
            self.switch = Switch::No;
        }
    }

    /// Takes the `problems` its keep ended with: what to tell the user of.
    fn refused(&mut self, problems: &[Problem]) -> Vec<Failure> {
        self.switch = Switch::No;
        let list = &self.list;
        let failure = |problem: &Problem| match problem {
            Problem::CouldNotUse(change) => not_started(change, Asker::Select),
            Problem::NotSaved => Failure::NotSaved(Asker::Select),
            Problem::NoSuchSetting(_) | Problem::NotAllowed(_) | Problem::NotRunning(_) => {
                Failure::NotTaken(vec![list.control.label.clone()], Asker::Select)
            }
        };
        problems.iter().map(failure).collect()
    }
}

/// The synthesizer that `change` names did not start, told over `asker`'s window.
/// It is called as the list calls it.
fn not_started(change: &Change, asker: Asker) -> Failure {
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
            own: shown.synthesizer.as_ref().map_or_else(Vec::new, own::of),
            stage: Stage::Open,
        });
    }

    /// Select Synthesizer opens as `page` describes it, with what Core has `shown`.
    pub(crate) fn open_select(&mut self, page: &Page, shown: &Shown) {
        self.select = Select::new(page, shown);
    }

    /// What Select Synthesizer is to show; none where it is not open.
    pub(crate) fn select_view(&self) -> Option<SelectView> {
        self.select.as_ref().map(|select| SelectView {
            position: select.list.position(select.list.value()),
            switching: select.switch != Switch::No,
        })
    }

    /// The user moved Select Synthesizer's list to `position`. In a switch it goes
    /// back to the one chosen, as the view says.
    pub(crate) fn select_edited(&mut self, position: i32) {
        if let Some(select) = &mut self.select
            && select.switch == Switch::No
        {
            select.list.edit(position, |value| value);
        }
    }

    /// Select Synthesizer's OK: what to send, though the one that runs is chosen,
    /// since that may be a fallback. Nothing is sent in a switch.
    pub(crate) fn select_ok(&mut self) -> Option<FromDialog> {
        let select = self.select.as_mut()?;
        if select.switch != Switch::No {
            return None;
        }
        let value = select.list.value()?.clone();
        let number = next(&mut self.sent);
        select.list.change = Some(value.clone());
        select.switch = Switch::Asked(number);
        let setting = select.list.control.setting.clone();
        Some(FromDialog::Change {
            number,
            changes: vec![Change { setting, value }],
            how: How::Keep,
        })
    }

    /// Select Synthesizer's Cancel, Escape or close button: whether it was open.
    /// Core is told nothing, so that the settings dialog's tries stay, and a switch
    /// goes on.
    pub(crate) fn select_cancel(&mut self) -> bool {
        self.select.take().is_some()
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
            // Of a window that has closed, only a synthesizer that did not start and a
            // failed save are still news.
            let failures = problems.iter().filter_map(|problem| match problem {
                Problem::CouldNotUse(change) => Some(not_started(change, Asker::Closed)),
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

mod own;
pub(crate) mod window;

#[cfg(test)]
mod own_tests;
#[cfg(test)]
mod select_tests;
#[cfg(test)]
mod tests;
