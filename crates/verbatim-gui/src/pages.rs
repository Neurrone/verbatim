//! The old app's settings pages and list dialog: their state, their hosts
//! and the callbacks their C++ dialogs make, which only the old app's GUI,
//! [`run_gui`](crate::run_gui)'s, holds, so the exit-only menu of the
//! rewrite's Core has no settings page by construction. It goes when the
//! old app is deleted (`docs/design/shell-tray-and-sounds.md`, section 4.3).

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};
use verbatim_log::{self as log, Category};
use verbatim_speech::{SettingId, SettingValue, SpeechSettingsHost};

use crate::bridge::{GuiThread, ffi};
use crate::list_dialog::{ButtonVerdict, ListDialogButtons};
use crate::settings::{self, ControlChange, SpeechControls};
use crate::terminal_panel::TerminalPanel;
use crate::theme_panel::ThemePanel;
use crate::{
    GuiEvent, GuiHandle, ShellItemKind, ShellItemsHost, TerminalHost, ThemeHost, shell_items,
};

/// One of the old app's own commands, which only its GUI takes.
pub(crate) enum PageCommand {
    /// Show an OK-only warning box with this title and text.
    ShowMessage {
        /// The box's title.
        title: String,
        /// Its text.
        text: String,
    },
    /// Open the settings dialog, or focus it.
    OpenSettings,
    /// Open the system tray or taskbar items list dialog, or focus it.
    OpenShellItemList(ShellItemKind),
}

/// A message for the old app's GUI on its pages' channel: one of the old
/// app's own commands, or the outcome of work its pages started on another
/// thread.
pub(crate) enum PageMessage {
    /// One of the old app's own commands.
    Command(PageCommand),
    /// A shell item enumeration finished: `None` when it failed or ran out
    /// of time (already logged).
    ShellItems(ShellItemKind, Option<Vec<shell_items::ShellItem>>),
    /// The switch to the synthesizer with this display name, started from
    /// the Select Synthesizer dialog, has ended.
    SynthesizerSwitched(String, Result<(), verbatim_speech::SynthError>),
    /// The synth thread answered a setting change or a revert with the
    /// driver's values.
    SettingsAnswered(verbatim_speech::SettingsAnswer),
}

/// The callback `run_gui` hands the GUI handle to once the GUI is up.
pub(crate) type OnReady = Box<dyn FnOnce(GuiHandle) + Send>;

/// The hosts the settings pages and list dialogs are built on.
pub(crate) struct Hosts {
    /// What the Speech page reads and changes.
    pub(crate) settings: Arc<dyn SpeechSettingsHost>,
    /// What the Theme page reads and changes.
    pub(crate) theme: Arc<dyn ThemeHost>,
    /// What the Terminal page reads and changes.
    pub(crate) terminal: Arc<dyn TerminalHost>,
    /// What enumerates the shell's items for the list dialogs.
    pub(crate) shell: Arc<dyn ShellItemsHost>,
}

/// The settings pages' and list dialog's state. Every method takes `&self`,
/// as `GuiCore`'s do, since a call into C++ can run a nested event loop that
/// calls back in.
pub(crate) struct Pages {
    /// The GUI thread's token.
    gui: GuiThread,
    host: Arc<dyn SpeechSettingsHost>,
    /// What the Theme page reads and changes.
    theme_host: Arc<dyn ThemeHost>,
    /// The Theme page's state while the settings dialog is open and the
    /// page has been shown.
    pub(crate) theme: RefCell<Option<ThemePanel>>,
    /// What the Terminal page reads and changes.
    terminal_host: Arc<dyn TerminalHost>,
    /// The Terminal page's state while the settings dialog is open and the
    /// page has been shown.
    pub(crate) terminal: RefCell<Option<TerminalPanel>>,
    /// What enumerates the shell's items for the list dialogs.
    pub(crate) shell_host: Arc<dyn ShellItemsHost>,
    /// Where the GUI's events go out to the old app.
    pub(crate) events: Sender<GuiEvent>,
    /// The GUI's own handle, for work it hands to other threads.
    pub(crate) handle: GuiHandle,
    /// The GUI's end of its pages' channel.
    receiver: Receiver<PageMessage>,
    on_ready: RefCell<Option<OnReady>>,
    /// The Speech page's current controls.
    speech: RefCell<SpeechControls>,
    /// Whether a synthesizer switch is under way.
    switching: Cell<bool>,
    /// The open list dialog's button callbacks.
    pub(crate) list_buttons: RefCell<Option<ListDialogButtons>>,
}

impl Pages {
    /// The pages over `hosts`, raising events on `events`, with the GUI's
    /// own `handle`, the GUI's end of the pages' channel, and the callback
    /// the handle is given to at the GUI's ready.
    pub(crate) fn new(
        gui: GuiThread,
        hosts: Hosts,
        events: Sender<GuiEvent>,
        (handle, receiver): (GuiHandle, Receiver<PageMessage>),
        on_ready: OnReady,
    ) -> Self {
        Self {
            gui,
            host: hosts.settings,
            theme_host: hosts.theme,
            theme: RefCell::new(None),
            terminal_host: hosts.terminal,
            terminal: RefCell::new(None),
            shell_host: hosts.shell,
            events,
            handle,
            receiver,
            on_ready: RefCell::new(Some(on_ready)),
            speech: RefCell::new(SpeechControls::default()),
            switching: Cell::new(false),
            list_buttons: RefCell::new(None),
        }
    }

    /// The next message on the pages' channel, if one waits.
    pub(crate) fn next(&self) -> Option<PageMessage> {
        self.receiver.try_recv().ok()
    }

    /// Hands the old app its handle, once, at the GUI's ready.
    pub(crate) fn ready(&self) {
        let on_ready = self.on_ready.borrow_mut().take();
        if let Some(on_ready) = on_ready {
            on_ready(self.handle.clone());
        }
    }

    /// Raises `event` for the old app.
    pub(crate) fn raise(&self, event: GuiEvent) {
        let _ = self.events.send(event);
    }

    pub(crate) fn speech_page(&self) -> ffi::SpeechPage {
        self.speech.borrow_mut().rebuild(self.host.as_ref())
    }

    /// Applies a change to one of the Speech page's controls live.
    pub(crate) fn apply_change(&self, generation: u32, control: usize, change: ControlChange) {
        let setting = self
            .speech
            .borrow()
            .setting_for(generation, control, change);
        if let Some((id, value)) = setting {
            self.set_setting(&id, value);
        }
    }

    /// Sends a change, numbered, and keeps it as outstanding until the
    /// synth thread answers it.
    pub(crate) fn set_setting(&self, id: &SettingId, value: SettingValue) {
        let change = self.speech.borrow_mut().sent(id, &value);
        if let Err(error) = self.host.set_setting(id, value, change) {
            self.speech.borrow_mut().unsent(change);
            log::warning!(Category::Gui, %error, setting = %id, "could not apply a setting");
        }
    }

    /// The synth thread answered: each control whose change it answered
    /// and whose value the driver refused or clamped snaps back to the
    /// driver's value (`books/dev/src/explanation/design/ownership.md`).
    pub(crate) fn settings_answered(&self, answer: &verbatim_speech::SettingsAnswer) {
        let snaps = self.speech.borrow_mut().answered(answer);
        for snap in snaps {
            self.gui
                .set_speech_control(snap.generation, snap.control, snap.value);
        }
    }

    pub(crate) fn slider_changed(&self, generation: u32, control: usize, value: i32) {
        self.apply_change(generation, control, ControlChange::Number(value));
    }

    pub(crate) fn choice_changed(&self, generation: u32, control: usize, option: usize) {
        self.apply_change(generation, control, ControlChange::Option(option));
    }

    pub(crate) fn toggle_changed(&self, generation: u32, control: usize, checked: bool) {
        self.apply_change(generation, control, ControlChange::Toggle(checked));
    }

    /// OK or Apply. A theme that could not be saved is reported in a
    /// message box over the dialog, which stays open with its changes.
    pub(crate) fn commit_settings(&self) -> ffi::SettingsCommit {
        if let Err(error) = self.host.commit() {
            log::warning!(Category::Gui, %error, "could not save the settings");
        }
        let mut commit = ffi::SettingsCommit {
            error: String::new(),
            error_title: String::new(),
        };
        if let Some(theme) = self.theme.borrow_mut().as_mut()
            && let Err(failures) = theme.apply()
        {
            log::warning!(Category::Gui, failures, "could not save the theme settings");
            commit = ffi::SettingsCommit {
                error: failures,
                error_title: theme.error_title(),
            };
        }
        if let Some(terminal) = self.terminal.borrow().as_ref() {
            terminal.apply();
        }
        commit
    }

    pub(crate) fn revert_settings(&self) {
        self.host.revert();
        if let Some(theme) = self.theme.borrow_mut().as_mut() {
            theme.cancel();
        }
    }

    /// Runs `act` on the Theme page's state, opening it from the
    /// configuration the first time the page is used.
    pub(crate) fn with_theme<R>(&self, act: impl FnOnce(&mut ThemePanel) -> R) -> R {
        let mut theme = self.theme.borrow_mut();
        let panel = theme.get_or_insert_with(|| ThemePanel::open(Arc::clone(&self.theme_host)));
        act(panel)
    }

    pub(crate) fn theme_page(&self) -> ffi::ThemePage {
        self.with_theme(|theme| theme.page())
    }

    pub(crate) fn theme_tree(&self) -> Vec<ffi::ThemeTreeCategory> {
        self.with_theme(|theme| theme.tree())
    }

    pub(crate) fn indication_controls(&self) -> ffi::IndicationControls {
        self.with_theme(ThemePanel::controls)
    }

    pub(crate) fn theme_chosen(&self, index: usize) {
        self.with_theme(|theme| theme.choose(index));
    }

    pub(crate) fn theme_filter_changed(&self, text: &str) {
        self.with_theme(|theme| theme.set_filter(text));
    }

    pub(crate) fn indication_selected(&self, indication: i64) {
        let index = usize::try_from(indication).ok();
        self.with_theme(|theme| theme.select(index));
    }

    pub(crate) fn report_changed(&self, option: usize) -> ffi::ThemeEdit {
        self.with_theme(|theme| theme.set_report(option))
    }

    pub(crate) fn sound_changed(&self, option: usize) -> ffi::ThemeEdit {
        self.with_theme(|theme| theme.set_sound(option))
    }

    pub(crate) fn sound_browsed(&self, path: &str) -> ffi::ThemeEdit {
        self.with_theme(|theme| theme.add_sound(std::path::Path::new(path)))
    }

    pub(crate) fn words_changed(&self, text: &str) -> ffi::ThemeEdit {
        self.with_theme(|theme| theme.set_words(text))
    }

    pub(crate) fn voice_changed(&self, option: usize) -> ffi::ThemeEdit {
        self.with_theme(|theme| theme.set_voice(option))
    }

    pub(crate) fn reset_indication(&self) -> ffi::ThemeEdit {
        self.with_theme(ThemePanel::reset)
    }

    pub(crate) fn theme_named(&self, name: &str, accepted: bool) -> ffi::ThemeEdit {
        self.with_theme(|theme| theme.named(name, accepted))
    }

    pub(crate) fn preview_indication(&self) {
        self.with_theme(|theme| theme.preview());
    }

    pub(crate) fn play_indication_sound(&self) {
        self.with_theme(|theme| theme.play_sound());
    }

    pub(crate) fn volume_changed(&self, volume: i32) {
        self.with_theme(|theme| theme.set_volume(volume));
    }

    pub(crate) fn say_all_changed(&self, checked: bool) {
        self.with_theme(|theme| theme.set_say_all(checked));
    }

    pub(crate) fn speak_sounded_changed(&self, checked: bool) {
        self.with_theme(|theme| theme.set_speak_sounded(checked));
    }

    pub(crate) fn new_theme(&self, name: &str) -> String {
        self.with_theme(|theme| theme.new_theme(name))
    }

    pub(crate) fn rename_theme(&self, name: &str) -> String {
        self.with_theme(|theme| theme.rename(name))
    }

    pub(crate) fn import_theme(&self, path: &str) -> String {
        self.with_theme(|theme| theme.import(std::path::Path::new(path)))
    }

    pub(crate) fn export_theme(&self, path: &str) -> String {
        self.with_theme(|theme| theme.export(std::path::Path::new(path)))
    }

    pub(crate) fn remove_theme(&self) -> String {
        self.with_theme(ThemePanel::remove)
    }

    /// Runs `act` on the Terminal page's state, opening it from the reader
    /// settings as they are now the first time the page is used.
    pub(crate) fn with_terminal<R>(&self, act: impl FnOnce(&mut TerminalPanel) -> R) -> R {
        let mut terminal = self.terminal.borrow_mut();
        let panel =
            terminal.get_or_insert_with(|| TerminalPanel::open(Arc::clone(&self.terminal_host)));
        act(panel)
    }

    pub(crate) fn terminal_page(&self) -> ffi::TerminalPage {
        self.with_terminal(|terminal| terminal.page())
    }

    pub(crate) fn terminal_report_output_changed(&self, checked: bool) {
        self.with_terminal(|terminal| terminal.set_report_output(checked));
    }

    pub(crate) fn terminal_full_lines_changed(&self, value: i32) {
        self.with_terminal(|terminal| terminal.set_full_lines(value));
    }

    pub(crate) fn terminal_last_lines_changed(&self, value: i32) {
        self.with_terminal(|terminal| terminal.set_last_lines(value));
    }

    pub(crate) fn terminal_speak_passwords_changed(&self, checked: bool) {
        self.with_terminal(|terminal| terminal.set_speak_passwords(checked));
    }

    pub(crate) fn synthesizer_picker(&self) -> ffi::SynthesizerPicker {
        settings::synthesizer_picker(self.host.as_ref())
    }

    /// Starts the switch to the synthesizer at `index`, without waiting
    /// for it: the GUI thread never waits on a synthesizer. Its outcome
    /// comes back through the channel ([`PageMessage::SynthesizerSwitched`]).
    pub(crate) fn choose_synthesizer(&self, index: usize) -> ffi::SynthesizerChoice {
        if self.switching.get() {
            return ffi::SynthesizerChoice::Busy;
        }
        let synthesizers = self.host.synthesizers();
        let active = self.host.active_synthesizer().id;
        let Some(chosen) = settings::synthesizer_to_switch_to(&synthesizers, &active, index) else {
            return ffi::SynthesizerChoice::Unchanged;
        };
        let name = synthesizers
            .iter()
            .find(|synthesizer| synthesizer.id == chosen)
            .map_or_else(
                || chosen.0.clone(),
                |synthesizer| synthesizer.display_name.clone(),
            );
        self.switching.set(true);
        let handle = self.handle.clone();
        self.host.switch_synthesizer(
            &chosen,
            verbatim_speech::switch_done(move |outcome| {
                handle.post_page(PageMessage::SynthesizerSwitched(name, outcome));
            }),
        );
        ffi::SynthesizerChoice::Switching
    }

    /// A synthesizer switch has ended: the C++ layer rebuilds the Speech
    /// page and closes the Select Synthesizer dialog, or shows why it
    /// failed.
    pub(crate) fn synthesizer_switched(
        &self,
        name: &str,
        outcome: &Result<(), verbatim_speech::SynthError>,
    ) {
        self.switching.set(false);
        if let Err(error) = outcome {
            log::warning!(
                Category::Gui,
                %error, synthesizer = name, "failed to switch synthesizer; keeping the current one"
            );
        }
        let outcome = settings::switch_outcome(name, outcome);
        self.gui.synthesizer_switched(&outcome);
    }

    pub(crate) fn list_button(&self, button: usize, item: usize) -> bool {
        // The callback is taken out of the borrow before it runs.
        let callback = self
            .list_buttons
            .borrow()
            .as_ref()
            .and_then(|buttons| buttons.callback(button));
        callback.is_some_and(|callback| callback(item) == ButtonVerdict::Close)
    }
}
