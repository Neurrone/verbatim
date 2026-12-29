//! What the GUI does for Core: the menu's choices and the settings dialog, whose
//! every ask is posted and whose every answer comes back as a message.

use std::cell::RefCell;
use std::collections::VecDeque;

use verbatim_audio::{AudioError, ListedOutput};
use verbatim_config::dialog::{FromDialog, PageId, Shown, ToDialog};
use verbatim_config::pages::{pages, select_synthesizer};
use verbatim_log::{self as log, Category};

use crate::bridge::ffi;
use crate::dialog::{Asked, ControlAt, Dialog, Failure, Next, SelectView, window};
use crate::foreground;
use crate::gui_core::{Act, GuiCore, refuse};
use crate::lifecycle::OpenSettings;

/// What the GUI's thread tells Core.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromGui {
    /// The user chose the menu's Exit.
    Quit,
    /// What the settings dialog says, or its menu item.
    Dialog(FromDialog),
    /// The settings dialog or Exit was refused, since a message box is up.
    Blocked,
}

/// Takes what the GUI tells Core, on the GUI's thread: it only posts it.
pub type TellCore = Box<dyn Fn(FromGui) + Send>;

/// Asks Windows for the audio output devices, on the GUI's thread, which waits for the
/// answer.
pub type ListOutputs = Box<dyn Fn() -> Result<Vec<ListedOutput>, AudioError> + Send>;

/// All that the GUI calls outside itself, each on its own thread.
pub struct GuiOutside {
    /// Told what the user asks of Core.
    pub tell: TellCore,
    /// Asked for the audio devices as their page is first shown.
    pub list_outputs: ListOutputs,
}

impl GuiOutside {
    /// For a test that uses none of it: no audio device.
    ///
    /// # Panics
    ///
    /// Never itself: what it makes does, on the GUI's thread, at anything told to
    /// Core.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    #[expect(clippy::panic, reason = "for tests alone")]
    pub fn unasked() -> Self {
        Self {
            tell: Box::new(|told| panic!("nothing asks Core for anything: {told:?}")),
            list_outputs: Box::new(|| Ok(Vec::new())),
        }
    }
}

/// What only the GUI that runs for Core holds.
pub(super) struct OfCore {
    outside: GuiOutside,
    /// No borrow is held across a call into C++ ([`GuiCore`]).
    dialog: RefCell<Dialog>,
    /// What Core has told the settings dialog and that has not taken, in order
    /// ([`GuiCore::take_told`]).
    told: RefCell<Vec<ToDialog>>,
    /// What shows a box and is still to be done, in order ([`GuiCore::do_waiting`]).
    later: RefCell<VecDeque<Later>>,
}

impl OfCore {
    pub(super) const fn new(outside: GuiOutside) -> Self {
        Self {
            outside,
            dialog: RefCell::new(Dialog::new()),
            told: RefCell::new(Vec::new()),
            later: RefCell::new(VecDeque::new()),
        }
    }

    /// Core has told the settings dialog `one`.
    pub(super) fn told(&self, one: ToDialog) {
        self.told.borrow_mut().push(one);
    }

    fn say(&self, said: Option<FromDialog>) {
        if let Some(said) = said {
            (self.outside.tell)(FromGui::Dialog(said));
        }
    }

    /// The menu's Settings item.
    pub(super) fn ask_for_settings(&self) {
        let page = PageId::settings();
        self.say(Some(FromDialog::Open { page }));
    }

    /// Whether something waits until the menu or a box has closed.
    pub(super) fn has_waiting(&self) -> bool {
        !self.told.borrow().is_empty() || !self.later.borrow().is_empty()
    }

    /// The GUI shuts down, and its windows with it. Core, which asked for that, is
    /// told nothing.
    pub(super) fn shut_down(&self) {
        self.dialog.borrow_mut().shut_down();
        self.told.borrow_mut().clear();
        self.later.borrow_mut().clear();
    }
}

/// What shows a box, and so waits until that may open
/// ([`Lifecycle::box_may_open`](crate::lifecycle::Lifecycle::box_may_open)) and nothing
/// else is to be acted on, which its loop would keep.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Later {
    /// The user is told of this.
    Tell(Failure),
    /// The settings dialog's OK is pressed for the user ([`Next::PressOk`]).
    PressOk,
}

/// Refusals and Exit, as the GUI carries them out.
pub(super) struct Acting<'a>(pub(super) &'a GuiCore);

impl Act for Acting<'_> {
    fn focus_message_boxes(&self) {
        self.0.focus_message_boxes();
    }

    fn quit(&self) {
        (self.0.of_core.outside.tell)(FromGui::Quit);
    }

    fn blocked(&self) {
        (self.0.of_core.outside.tell)(FromGui::Blocked);
    }
}

impl GuiCore {
    /// Takes all that waits to be taken, unless the menu is up: a window that opens,
    /// closes or takes the focus would end the menu, and take its keys.
    pub(super) fn take_told(&self) {
        if !self.lifecycle.borrow().menu_up() {
            let told = self.of_core.told.take();
            self.dialog_told(&told);
        }
    }

    /// Takes all Core has `told` the settings dialog, in order. What shows a box is
    /// left for [`Self::do_waiting`].
    ///
    /// Each window opens as its own message shows, and then takes what Core said after
    /// it.
    fn dialog_told(&self, told: &[ToDialog]) {
        let shows = |one: &ToDialog| matches!(one, ToDialog::Show { .. });
        for told in told.split_inclusive(shows) {
            self.taken(told);
            if let Some(ToDialog::Show { page, shown }) = told.last() {
                if *page == PageId::synthesizer() {
                    self.show_select(shown);
                } else {
                    self.show_settings(page, shown);
                }
            }
        }
    }

    /// Has the windows that are open take what Core has `told`.
    fn taken(&self, told: &[ToDialog]) {
        let of_core = &self.of_core;
        let taken = of_core.dialog.borrow_mut().take(told);
        let failures = taken.failures.into_iter().map(Later::Tell);
        of_core.later.borrow_mut().extend(failures);
        // First, so that the focus goes to no control of the old synthesizer's, and
        // none of them is heard as one of the new one's.
        if taken.own_anew {
            self.gui.rebuild_own_controls();
        }
        match taken.next {
            Next::Stay => {}
            Next::Applied => self.gui.focus_categories(),
            Next::Post(said) => of_core.say(Some(said)),
            Next::PressOk => of_core.later.borrow_mut().push_back(Later::PressOk),
            Next::Close => self.gui.close_settings(),
        }
        if taken.select_closes {
            self.gui.close_select();
        }
        self.gui.refresh_dialog();
    }

    /// Opens Select Synthesizer over the settings dialog with what Core has `shown`,
    /// or focuses it. Nothing opens once that dialog has closed, as it has as the GUI
    /// shuts down.
    fn show_select(&self, shown: &Shown) {
        let of_core = &self.of_core;
        if !of_core.dialog.borrow().is_open() {
            return;
        }
        if self.lifecycle.borrow().box_up() {
            refuse(&Acting(self));
            return;
        }
        let page = select_synthesizer();
        let opens = of_core.dialog.borrow_mut().open_select(&page, shown);
        if opens {
            self.pre_popup();
            self.gui.open_select_dialog(&window::select(&page, shown));
        }
        self.focus_foreground();
    }

    /// Opens the settings dialog at `page`, with what Core has `shown`.
    /// One that is open is focused and keeps its page, as NVDA's is
    /// (`nvda/source/gui/__init__.py`, `popupSettingsDialog`), or Select Synthesizer is
    /// while it is over it.
    fn show_settings(&self, page: &PageId, shown: &Shown) {
        let Some(running) = &shown.synthesizer else {
            log::defect!(
                Category::Gui,
                "Core shows the settings dialog while no synthesizer runs"
            );
            return;
        };
        let action = self.lifecycle.borrow_mut().request_settings();
        match action {
            OpenSettings::Ignore => {}
            OpenSettings::Blocked => refuse(&Acting(self)),
            OpenSettings::FocusExisting => self.focus_foreground(),
            OpenSettings::Create => {
                let pages = pages(&running.synthesizer);
                self.of_core.dialog.borrow_mut().open(&pages, shown);
                // Take the foreground before the dialog exists, so the
                // process already owns it when the dialog asks for it.
                self.pre_popup();
                self.gui
                    .open_pages_dialog(&window::dialog(&pages, page, shown));
                self.focus_foreground();
            }
        }
    }

    /// Does what shows a box, in order, each after the last one's has closed. Nothing
    /// is done while a box is up, a question's among them: two boxes over one window
    /// would leave the focus on that window, still disabled by the first, as the second
    /// closes.
    pub(super) fn do_waiting(&self) {
        while self.lifecycle.borrow().box_may_open() {
            let Some(later) = self.of_core.later.borrow_mut().pop_front() else {
                return;
            };
            match later {
                Later::Tell(failure) => {
                    self.pre_popup();
                    self.gui.show_failure(&window::failure_box(&failure));
                }
                Later::PressOk => {
                    self.dialog_button(ffi::DialogButton::Ok);
                }
            }
        }
    }

    /// Posts what OK or Apply came to, once the user has been asked all that is
    /// asked first: whether there was a keep to post.
    fn keep(&self, of_core: &OfCore, mut asked: Option<Asked>) -> bool {
        while let Some(Asked::First(first)) = &asked {
            let (title, text) = window::question_box(&first.question);
            self.pre_popup();
            let yes = self.gui.ask_question(&title, &text);
            let next = of_core.dialog.borrow_mut().said(first, yes);
            asked = next;
        }
        let Some(Asked::Keep(said)) = asked else {
            return false;
        };
        of_core.say(Some(said));
        true
    }

    /// What each control of the settings dialog is to show.
    pub(super) fn dialog_views(&self) -> Vec<ffi::ControlView> {
        let views = self.of_core.dialog.borrow().views();
        views.into_iter().map(window::view).collect()
    }

    /// The page of the audio devices is being built, which it is once in the window's
    /// life: what it shows of those Windows has now.
    pub(super) fn list_audio_devices(&self) -> ffi::DevicesShown {
        let listed = (self.of_core.outside.list_outputs)().inspect_err(|error| {
            log::warning!(
                Category::Gui,
                %error, "Windows could not list the audio output devices"
            );
        });
        let mut dialog = self.of_core.dialog.borrow_mut();
        let shown = dialog.devices_listed(listed.ok().as_deref());
        window::devices(shown)
    }

    /// The user moved the widget of `control` to `position`.
    pub(super) fn dialog_edited(&self, control: usize, position: i32) {
        let of_core = &self.of_core;
        of_core
            .dialog
            .borrow_mut()
            .edited(ControlAt(control), position);
    }

    /// The controls of the synthesizer's own settings, for a page that is built or
    /// whose synthesizer changed.
    pub(super) fn own_controls(&self) -> Vec<ffi::DialogControl> {
        let of_core = &self.of_core;
        let dialog = of_core.dialog.borrow();
        let controls = dialog.own_controls();
        controls.map(|one| window::control(one, &[])).collect()
    }

    /// What each of them is to show.
    pub(super) fn own_views(&self) -> Vec<ffi::ControlView> {
        let views = self.of_core.dialog.borrow().own_views();
        views.into_iter().map(window::view).collect()
    }

    /// The user moved the widget at `place` among them to `position`.
    pub(super) fn own_edited(&self, place: usize, position: i32) {
        let of_core = &self.of_core;
        let said = of_core.dialog.borrow_mut().tried(place, position);
        of_core.say(said);
    }

    /// The user asks for the page that `control` opens.
    pub(super) fn dialog_entered(&self, control: usize) {
        let of_core = &self.of_core;
        let said = of_core.dialog.borrow().enters(ControlAt(control));
        of_core.say(said);
    }

    /// The user pressed one of the settings dialog's buttons, or did what stands
    /// for it: whether that sent a keep. Nothing is
    /// done under Select Synthesizer: the user cannot press one there, but
    /// [`Later::PressOk`] and another program's close can come.
    pub(super) fn dialog_button(&self, button: ffi::DialogButton) -> bool {
        let of_core = &self.of_core;
        if of_core.dialog.borrow().select_view().is_some() {
            return false;
        }
        // No borrow is held while a question is up, whose loop comes back here.
        match button {
            ffi::DialogButton::Ok => {
                let asked = of_core.dialog.borrow_mut().ok();
                self.keep(of_core, asked)
            }
            ffi::DialogButton::Apply => {
                let asked = of_core.dialog.borrow_mut().apply();
                self.keep(of_core, asked)
            }
            ffi::DialogButton::Cancel => {
                let said = of_core.dialog.borrow_mut().cancel();
                let closes = said.is_some();
                of_core.say(said);
                if closes {
                    self.gui.close_settings();
                }
                false
            }
            // `cxx` requires the arm.
            other => {
                log::defect!(
                    Category::Gui,
                    ?other,
                    "a button the settings dialog has not"
                );
                false
            }
        }
    }

    /// What Select Synthesizer is to show. One that is not open is not asked for.
    pub(super) fn select_view(&self) -> ffi::SelectView {
        let view = self.of_core.dialog.borrow().select_view();
        window::select_view(view.unwrap_or(SelectView {
            position: None,
            switching: false,
        }))
    }

    /// The user moved Select Synthesizer's list to `position`.
    pub(super) fn select_edited(&self, position: i32) {
        let of_core = &self.of_core;
        of_core.dialog.borrow_mut().select_edited(position);
    }

    /// The user pressed OK or Cancel in Select Synthesizer, or did what stands for
    /// it. It stays open until Core answers an OK.
    pub(super) fn select_button(&self, button: ffi::DialogButton) {
        let of_core = &self.of_core;
        match button {
            ffi::DialogButton::Ok => {
                let said = of_core.dialog.borrow_mut().select_ok();
                of_core.say(said);
                self.gui.refresh_dialog();
            }
            ffi::DialogButton::Cancel => {
                let open = of_core.dialog.borrow_mut().select_cancel();
                if open {
                    self.gui.close_select();
                }
            }
            // It has no Apply, and `cxx` requires the arm.
            other => log::defect!(Category::Gui, ?other, "a button Select Synthesizer has not"),
        }
    }

    /// Raises every message box up and focuses the newest.
    pub(super) fn focus_message_boxes(&self) {
        if let Some(newest) = foreground::hwnd_of(self.gui.raise_message_boxes()) {
            foreground::force_foreground(self.gui, newest);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};

    use verbatim_config::Settings;

    use std::num::NonZeroU64;

    use verbatim_config::ConfigValue;
    use verbatim_config::dialog::{
        Change, ChangeNumber, Choice, Notice, Problem, SettingAt, Words,
    };
    use verbatim_config::gui::{MenuAt, MenuEnded, MenuPosted, ToGui};

    use verbatim_model::synth::{RunningSynth, SynthId};

    use super::*;
    use crate::gui_thread::GuiThread;
    use crate::lifecycle::Lifecycle;
    use crate::menu_loop::{MenuHandle, menu};

    /// The GUI with no window, and what it tells Core.
    fn gui() -> (GuiCore, Receiver<FromGui>) {
        listing(Box::new(|| Ok(Vec::new())))
    }

    /// The same, whose audio devices `list` gives.
    fn listing(list: ListOutputs) -> (GuiCore, Receiver<FromGui>) {
        let (gui, heard, _core) = held(list);
        (gui, heard)
    }

    /// The same, with Core's handle on it.
    fn driven() -> (GuiCore, Receiver<FromGui>, MenuHandle) {
        held(Box::new(|| Ok(Vec::new())))
    }

    fn held(list: ListOutputs) -> (GuiCore, Receiver<FromGui>, MenuHandle) {
        let (said, heard) = channel();
        let outside = GuiOutside {
            tell: Box::new(move |told| said.send(told).expect("heard")),
            list_outputs: list,
        };
        let (core, menu) = menu();
        let gui = GuiCore {
            // SAFETY: no window exists in this process's tests, and each call these
            // make into the C++ layer returns at once where there is none.
            gui: unsafe { GuiThread::new() },
            receiver: menu.receiver,
            of_core: OfCore::new(outside),
            lifecycle: RefCell::new(Lifecycle::new()),
        };
        (gui, heard, core)
    }

    /// Has `gui` take what Core `says`: what that leaves to be done.
    fn told(gui: &GuiCore, says: &[ToDialog]) -> Vec<Later> {
        gui.dialog_told(says);
        gui.of_core.later.take().into()
    }

    /// A synthesizer that runs and has no settings.
    fn espeak() -> RunningSynth {
        RunningSynth {
            synthesizer: SynthId::new("espeak"),
            settings: Vec::new(),
        }
    }

    /// Core is sent a keep only once the question before it is answered, which with
    /// no window is No, and OK is pressed again for a level chosen while a keep was
    /// out.
    #[test]
    fn a_keep_goes_to_core_once_its_question_is_answered() {
        let (gui, heard) = gui();
        let shown = Shown {
            values: Settings::default().shown("espeak"),
            choices: Vec::new(),
            synthesizer: None,
        };
        let of_core = &gui.of_core;
        of_core
            .dialog
            .borrow_mut()
            .open(&pages(&SynthId::new("espeak")), &shown);
        // The General page's sounds and its log level, at debug.
        let (sounds, level) = (0, 1);
        let kept = || match heard.try_recv() {
            Ok(FromGui::Dialog(FromDialog::Change {
                number, changes, ..
            })) => (number, changes.len()),
            other => panic!("not a keep: {other:?}"),
        };
        gui.dialog_edited(sounds, 0);
        gui.dialog_edited(level, 4);
        assert!(gui.dialog_button(ffi::DialogButton::Ok), "it is sent");
        let (number, changes) = kept();
        assert_eq!(changes, 1, "the sounds alone");
        gui.dialog_edited(level, 4);
        let answer = ToDialog::Answer {
            number,
            shown,
            problems: Vec::new(),
        };
        gui.dialog_told(&[answer]);
        assert_eq!(*gui.of_core.later.borrow(), [Later::PressOk]);
        let up = gui.lifecycle.borrow().message_box_shown();
        gui.drain();
        assert!(heard.try_recv().is_err(), "no question opens under a box");
        drop(up);
        gui.drain();
        assert_eq!(kept().1, 0);
    }

    /// What there is to tell while a box is up waits, and is told once that has
    /// closed, by the drain its return asks for.
    #[test]
    fn a_failure_under_a_box_waits_until_that_has_closed() {
        let (gui, _heard) = gui();
        let shown = gui.lifecycle.borrow().message_box_shown();
        gui.dialog_told(&[ToDialog::Notice(Notice::SettingsFileFailed)]);
        gui.drain();
        assert!(gui.of_core.has_waiting(), "it waits under the box");
        drop(shown);
        gui.drain();
        assert!(!gui.of_core.has_waiting(), "it was told");
    }

    /// What Core says while the menu is up waits until that has closed, a box and the
    /// end of a switch alike, since a window that opens or closes ends the menu.
    #[test]
    fn what_core_says_under_the_menu_waits_until_that_has_closed() {
        let (gui, heard, core) = driven();
        let shown = window_open(&gui);
        assert_eq!(told(&gui, &[select(&shown)]), []);
        gui.select_button(ffi::DialogButton::Ok);
        let Ok(FromGui::Dialog(FromDialog::Change { number, .. })) = heard.try_recv() else {
            panic!("OK sends the switch");
        };
        let selecting = || gui.of_core.dialog.borrow().select_view().is_some();
        let problems = Vec::new();
        assert!(gui.lifecycle.borrow_mut().request_menu());
        for told in [
            ToDialog::Answer {
                number,
                shown,
                problems,
            },
            ToDialog::Notice(Notice::SettingsFileFailed),
        ] {
            assert_eq!(core.tell(told.into()), MenuPosted::Taken);
            // The menu's own loop drains too, and one asked for under it is no other.
            assert_eq!(core.tell(ToGui::Menu(MenuAt::Pointer)), MenuPosted::Taken);
            gui.drain();
        }
        assert!(selecting(), "the window stays under the menu");
        assert_eq!(gui.of_core.told.borrow().len(), 2);
        let _frame = gui.lifecycle.borrow_mut().menu_closed();
        gui.drain();
        assert!(!selecting(), "the switch closed it");
        assert!(!gui.of_core.has_waiting(), "all was told");
    }

    /// The menu's close does what waited for it, with no drain after it: the tray
    /// icon's click pops it outside any.
    #[test]
    fn what_waited_is_done_as_the_menu_closes() {
        let (gui, _heard) = gui();
        let notice = ToDialog::Notice(Notice::SettingsFileFailed);
        gui.of_core.told(notice);
        gui.tray_clicked();
        assert!(!gui.of_core.has_waiting());
    }

    /// A quit does not wait for the menu, and drops what does.
    #[test]
    fn a_shutdown_under_the_menu_is_carried_out_at_once() {
        let (gui, _heard, core) = driven();
        window_open(&gui);
        assert!(gui.lifecycle.borrow_mut().request_menu());
        let notice = ToDialog::Notice(Notice::SettingsFileFailed);
        assert_eq!(core.tell(notice.into()), MenuPosted::Taken);
        let ending = core.end();
        gui.drain();
        assert_eq!(ending.wait(std::time::Instant::now()), MenuEnded::Gone);
        assert!(!gui.of_core.has_waiting());
    }

    /// An Apply sends a keep, and one pressed while that is under way sends none, by
    /// which the window knows whose focus the answer is to find.
    #[test]
    fn an_apply_under_way_drops_the_next() {
        let (gui, heard) = gui();
        let shown = Shown {
            values: Settings::default().shown("espeak"),
            choices: Vec::new(),
            synthesizer: None,
        };
        let of_core = &gui.of_core;
        let pages = pages(&SynthId::new("espeak"));
        of_core.dialog.borrow_mut().open(&pages, &shown);
        for sends in [true, false] {
            gui.dialog_edited(0, 0);
            assert_eq!(gui.dialog_button(ffi::DialogButton::Apply), sends);
            assert_eq!(heard.try_recv().is_ok(), sends);
        }
    }

    /// Windows' error becomes the line beside the page's paragraph and one in the log,
    /// and its list the names, the default one first.
    #[test]
    fn the_audio_page_shows_the_devices_or_that_there_is_no_list() {
        let shown = Shown {
            values: Settings::default().shown("espeak"),
            choices: Vec::new(),
            synthesizer: None,
        };
        let listed = |list: ListOutputs| {
            let (gui, _heard) = listing(list);
            let of_core = &gui.of_core;
            let pages = pages(&SynthId::new("espeak"));
            of_core.dialog.borrow_mut().open(&pages, &shown);
            verbatim_test_log::logged(|| gui.list_audio_devices())
        };
        let (devices, lines) = listed(Box::new(|| {
            Ok(vec![ListedOutput {
                id: "id".to_owned(),
                name: Some("Speakers".to_owned()),
            }])
        }));
        assert_eq!(devices.names, ["Default output device", "Speakers"]);
        assert_eq!((devices.not_listed.as_str(), lines.len()), ("", 0));
        let (devices, lines) = listed(Box::new(|| {
            Err(AudioError::Device("no enumerator".to_owned()))
        }));
        assert_eq!(devices.names, [""; 0]);
        let line = "The audio output devices could not be listed. Open this dialog again to \
                    choose one.";
        assert_eq!((devices.not_listed.as_str(), lines.len()), (line, 1));
    }

    /// Core says why Exit and the settings dialog are refused under a message box,
    /// so each refusal reaches it, and the menu's Settings item asks it meanwhile.
    #[test]
    fn core_is_told_of_each_refusal_under_a_message_box() {
        let (gui, heard) = gui();
        let shown = gui.lifecycle.borrow().message_box_shown();
        gui.menu_chosen(ffi::MenuChoice::Exit);
        assert_eq!(heard.try_recv(), Ok(FromGui::Blocked));
        gui.menu_chosen(ffi::MenuChoice::Settings);
        let page = PageId::settings();
        let open = FromGui::Dialog(FromDialog::Open { page: page.clone() });
        assert_eq!(heard.try_recv(), Ok(open));
        let shows = ToDialog::Show {
            page,
            shown: Shown {
                values: Vec::new(),
                choices: Vec::new(),
                synthesizer: Some(espeak()),
            },
        };
        assert_eq!(told(&gui, &[shows]), []);
        assert_eq!(heard.try_recv(), Ok(FromGui::Blocked));
        assert!(heard.try_recv().is_err(), "nothing more is told");
        drop(shown);
    }

    /// Core's failure is on its way as the user chooses the menu's Settings item: its
    /// box waits for the page, which it would refuse, and comes over it.
    #[test]
    fn a_failure_waits_for_the_page_the_menu_asked_for() {
        let (gui, heard, core) = driven();
        assert!(gui.lifecycle.borrow_mut().request_menu());
        let notice = ToDialog::Notice(Notice::SettingsFileFailed);
        assert_eq!(core.tell(notice.into()), MenuPosted::Taken);
        gui.drain();
        gui.menu_chosen(ffi::MenuChoice::Settings);
        assert!(heard.try_recv().is_ok(), "the page is asked for");
        let _frame = gui.lifecycle.borrow_mut().menu_closed();
        gui.drain();
        let tells = [Later::Tell(Failure::SettingsFileFailed)];
        assert_eq!(*gui.of_core.later.borrow(), tells, "no box yet");
        let show = ToDialog::Show {
            page: PageId::settings(),
            shown: Shown {
                values: Settings::default().shown("espeak"),
                choices: Vec::new(),
                synthesizer: Some(espeak()),
            },
        };
        assert_eq!(core.tell(show.into()), MenuPosted::Taken);
        gui.drain();
        assert!(gui.of_core.dialog.borrow().is_open());
        assert!(!gui.of_core.has_waiting(), "the box was shown");
        assert!(heard.try_recv().is_err(), "the page is not refused");
    }

    /// The page that waited for a switch and the switch's failure, taken together: the
    /// page opens, and the box comes over it.
    #[test]
    fn a_page_shown_with_a_failure_opens_under_its_box() {
        let (gui, heard) = gui();
        let shown = Shown {
            values: Settings::default().shown("espeak"),
            choices: vec![(SettingAt::synthesizer(), Vec::new())],
            synthesizer: Some(espeak()),
        };
        let failed = ToDialog::Answer {
            number: ChangeNumber(NonZeroU64::MIN),
            shown: shown.clone(),
            problems: vec![Problem::CouldNotUse(Change {
                setting: SettingAt::synthesizer(),
                value: ConfigValue::Text("onecore".to_owned()),
            })],
        };
        let page = PageId::settings();
        let later = told(&gui, &[ToDialog::Show { page, shown }, failed]);
        assert!(matches!(
            later[..],
            [Later::Tell(Failure::CouldNotStart(_))]
        ));
        assert!(gui.of_core.dialog.borrow().is_open());
        assert!(heard.try_recv().is_err(), "it is not refused");
    }

    /// The GUI was busy while Core showed the settings dialog, began a switch and
    /// answered a change of the window before: the dialog opens as its own message
    /// shows, and takes what came after it.
    #[test]
    fn a_page_opens_with_what_its_own_message_shows() {
        let (gui, _heard) = gui();
        let shows = |volume, synthesizer| {
            let volume = Change {
                setting: SettingAt::own("audio.sound_volume"),
                value: ConfigValue::Integer(volume),
            };
            let settings = Settings::default().with(&[volume]).expect("allowed");
            Shown {
                values: settings.shown("espeak"),
                choices: vec![(SettingAt::synthesizer(), Vec::new())],
                synthesizer,
            }
        };
        let told = [
            ToDialog::Show {
                page: PageId::settings(),
                shown: shows(40, Some(espeak())),
            },
            ToDialog::Answer {
                number: ChangeNumber(NonZeroU64::MIN),
                shown: shows(70, None),
                problems: Vec::new(),
            },
        ];
        let ((), lines) = verbatim_test_log::logged(|| gui.dialog_told(&told));
        let defect = verbatim_log::LineKind::Defect;
        assert!(
            !verbatim_test_log::kinds(&lines).contains(&defect),
            "{lines:?}"
        );
        let views = gui.dialog_views();
        assert!(
            views
                .iter()
                .any(|view| view.has_position && view.position == 70),
            "the newest volume"
        );
    }

    /// A window of Verbatim's pages, open over eSpeak NG, with a synthesizer to choose.
    fn window_open(gui: &GuiCore) -> Shown {
        let listed = Choice {
            value: "espeak".to_owned(),
            label: Words::Message("synth-name-espeak".into()),
        };
        let shown = Shown {
            values: Settings::default().shown("espeak"),
            choices: vec![(SettingAt::synthesizer(), vec![listed])],
            synthesizer: Some(espeak()),
        };
        let show = ToDialog::Show {
            page: PageId::settings(),
            shown: shown.clone(),
        };
        assert_eq!(told(gui, &[show]), []);
        shown
    }

    /// Select Synthesizer is asked for.
    fn select(shown: &Shown) -> ToDialog {
        ToDialog::Show {
            page: PageId::synthesizer(),
            shown: shown.clone(),
        }
    }

    /// NVDA's is modal over the settings dialog (`nvda/source/gui/settingsDialogs.py`,
    /// `SpeechSettingsPanel.onChangeSynth`): no button of that is pressed under it, by
    /// Verbatim or another program, until it has closed.
    #[test]
    fn the_settings_dialog_cannot_be_used_under_select_synthesizer() {
        let (gui, heard) = gui();
        let shown = window_open(&gui);
        gui.dialog_edited(0, 0);
        assert_eq!(told(&gui, &[select(&shown)]), []);
        for button in [
            ffi::DialogButton::Ok,
            ffi::DialogButton::Apply,
            ffi::DialogButton::Cancel,
        ] {
            assert!(!gui.dialog_button(button));
        }
        assert!(heard.try_recv().is_err(), "nothing is told");
        gui.select_button(ffi::DialogButton::Cancel);
        assert!(gui.dialog_button(ffi::DialogButton::Ok));
    }

    /// The menu's Settings item under Select Synthesizer opens nothing and refuses
    /// nothing, as NVDA's, whose rule is for message boxes alone
    /// (`nvda/source/gui/__init__.py`, `onNVDASettingsCommand`).
    #[test]
    fn settings_asked_for_under_select_synthesizer_leaves_both_windows() {
        let (gui, heard) = gui();
        let shown = window_open(&gui);
        assert_eq!(told(&gui, &[select(&shown)]), []);
        window_open(&gui);
        assert!(heard.try_recv().is_err(), "it is not refused");
        assert!(gui.of_core.dialog.borrow().select_view().is_some());
    }

    /// Change... was pressed, and a box came up or the dialog closed before Core showed
    /// the page: nothing opens, and Verbatim says why if a box is all that is in the way.
    #[test]
    fn select_synthesizer_opens_only_over_an_open_dialog_with_no_box_up() {
        let (gui, heard) = gui();
        let shown = window_open(&gui);
        let up = gui.lifecycle.borrow().message_box_shown();
        assert_eq!(told(&gui, &[select(&shown)]), []);
        assert_eq!(heard.try_recv(), Ok(FromGui::Blocked));
        assert!(gui.of_core.dialog.borrow().select_view().is_none());
        assert!(!gui.dialog_button(ffi::DialogButton::Cancel));
        assert_eq!(heard.try_recv(), Ok(FromGui::Dialog(FromDialog::Cancel)));
        assert_eq!(told(&gui, &[select(&shown)]), []);
        assert!(heard.try_recv().is_err(), "it is not refused");
        drop(up);
        assert_eq!(told(&gui, &[select(&shown)]), []);
        assert!(gui.of_core.dialog.borrow().select_view().is_none());
    }

    /// Core's own boxes are told of with no window open and over one that is, whose
    /// state they leave. What comes while one is up has a box of its own, and a page is
    /// refused then.
    #[test]
    fn a_notice_is_a_box_that_leaves_the_windows_as_they_are() {
        use verbatim_config::dialog::SaveFailure;
        let (gui, heard) = gui();
        let file = ToDialog::Notice(Notice::SettingsFileFailed);
        let later = told(&gui, &[file]);
        assert_eq!(later, [Later::Tell(Failure::SettingsFileFailed)]);
        let up = gui.lifecycle.borrow().message_box_shown();
        window_open(&gui);
        assert_eq!(heard.try_recv(), Ok(FromGui::Blocked));
        assert!(!gui.of_core.dialog.borrow().is_open());
        let not_saved = [ToDialog::Notice(Notice::NotSaved(SaveFailure::Other))];
        let tells = [Later::Tell(Failure::ConfigurationNotSaved(
            SaveFailure::Other,
        ))];
        assert_eq!(told(&gui, &not_saved), tells);
        let _frame = gui.lifecycle.borrow().message_box_closed(up);
        window_open(&gui);
        gui.dialog_edited(0, 0);
        assert_eq!(told(&gui, &not_saved), tells);
        assert!(heard.try_recv().is_err(), "nothing is sent");
        assert!(gui.dialog_button(ffi::DialogButton::Ok), "it is sent");
        let kept = heard.try_recv();
        assert!(
            matches!(&kept, Ok(FromGui::Dialog(FromDialog::Change { changes, .. })) if changes.len() == 1),
            "{kept:?}"
        );
    }
}
