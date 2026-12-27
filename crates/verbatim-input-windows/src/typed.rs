//! The text a key types: the source of a typed key's press.
//!
//! For ports that take typing, the hook translates each key it passes to the
//! application with `ToUnicodeEx`, using the foreground thread's keyboard
//! layout, before the application sees the key. Core's ports take none until
//! typed echo is built (`docs/roadmap/keys.md`), so today nothing is
//! translated. These things make a translation correct:
//!
//! - It never changes the keyboard state. Windows keeps a pending dead key
//!   (the accent of a US-International key, waiting for the letter it
//!   modifies) in state that every translation with that layout shares,
//!   measured on 2026-10-06 with one process translating a dead key and
//!   another process then translating a letter, which came back accented.
//!   A translation without `ToUnicodeEx`'s "do not change keyboard state"
//!   flag would consume the application's dead key, the classic fault of
//!   keyboard hooks. With the flag, the dead key's own press translates to
//!   nothing (and is not echoed), and the letter after it translates to the
//!   composed character, read from the pending state the application's own
//!   translation of the dead key left, without clearing it.
//! - It uses the layout of the thread the key goes to, not the hook
//!   thread's: each thread has its own layout. A console host window is
//!   the exception Windows makes: asked which thread owns it, Windows names
//!   the first process attached to the console (a shell), whose layout is
//!   not the one the console host translates keys with. The console host's
//!   own thread is to be learned by the focus listener from the console
//!   window's `WinEvents`, which always carry the thread that raised them, as
//!   NVDA does for its issue 10113 (`IAccessibleHandler/internalWinEventHandler.py`
//!   151 to 153 and 266 to 273, `NVDAObjects/UIA/winConsoleUIA.py` 378 to
//!   388), and published by Core in the hook's view of the foreground
//!   ([`HookForeground::keyboard_thread`]); the hook hooks no event. That is
//!   not built yet (`docs/roadmap/terminals.md`): Core always publishes
//!   `None`, so a console's keys use the layout of the thread Windows names.
//! - An input method composes keys into text the hook cannot know (Chinese,
//!   Japanese, and Korean input), so with an input method's layout active
//!   nothing is translated. Its committed text is not echoed; announcing
//!   compositions is the input composition piece's,
//!   and NVDA reads them from
//!   inside the application, which Verbatim's injection helper (decision
//!   D2) will do.
//! - A keyboard text service outside those languages (Vietnamese Telex and
//!   VNI, the Indic Phonetic keyboards) composes characters from several
//!   keys under the language's ordinary layout, whose handle cannot tell
//!   it apart. The active keyboard profile can: when it is a text service
//!   for the foreground layout's language, nothing is translated, so
//!   Verbatim stays silent rather than echoing the raw keys (decided
//!   2026-10-08). Echoing the composed text needs the injection helper and
//!   is planned in the input composition piece.
//!
//! Keys typed with `KEYEVENTF_UNICODE` (an on-screen keyboard, the
//! end-to-end harness) arrive as `VK_PACKET` carrying the UTF-16 unit
//! itself, a surrogate pair as two keys.

use verbatim_model::{HookForeground, WindowHandle};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, HKL, ToUnicodeEx, VK_CAPITAL, VK_CONTROL,
    VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_PACKET, VK_RCONTROL, VK_RMENU,
    VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr,
    TF_INPUTPROCESSORPROFILE, TF_PROFILETYPE_INPUTPROCESSOR,
};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

/// `ToUnicodeEx`'s flag that leaves the keyboard state, a pending dead key
/// above all, unchanged (Windows 10 version 1607 and later).
const DO_NOT_CHANGE_STATE: u32 = 0x4;

/// The primary language ids whose layouts are input methods: Chinese,
/// Japanese, and Korean.
const INPUT_METHOD_LANGUAGES: [u16; 3] = [0x04, 0x11, 0x12];

/// Translates passed keys into the text they type, remembering the first
/// half of a surrogate pair typed as two `VK_PACKET` keys.
#[derive(Default)]
pub(crate) struct Typing {
    high_surrogate: Option<u16>,
    /// The text services' profile manager, which says whether the active
    /// keyboard profile is a text service; `None` when it could not be
    /// made, and then no layout is taken for a text service.
    profiles: Option<ITfInputProcessorProfileMgr>,
}

impl Typing {
    /// A translator that also asks the text services which keyboard
    /// profile is active, and the error that kept the profile manager from
    /// being made, for the caller to log: then no layout is taken for a
    /// text service. COM must be initialized on the calling thread, the
    /// thread that translates.
    pub(crate) fn with_text_services() -> (Self, Option<windows::core::Error>) {
        // SAFETY: the class id and interface are the text services' own,
        // and the caller initialized COM on this thread.
        let profiles = unsafe {
            CoCreateInstance::<_, ITfInputProcessorProfileMgr>(
                &CLSID_TF_InputProcessorProfiles,
                None,
                CLSCTX_INPROC_SERVER,
            )
        };
        let (profiles, error) = match profiles {
            Ok(profiles) => (Some(profiles), None),
            Err(error) => (None, Some(error)),
        };
        (
            Self {
                high_surrogate: None,
                profiles,
            },
            error,
        )
    }

    /// The active keyboard profile's type and language. Windows switches
    /// input methods for every application together unless the user chose
    /// otherwise, so this thread's active profile is the foreground
    /// application's; [`is_text_service`] requires its language to be the
    /// foreground layout's as well.
    fn active_keyboard_profile(&self) -> ProfileRead {
        let Some(profiles) = self.profiles.as_ref() else {
            return ProfileRead::Unread;
        };
        let mut profile = TF_INPUTPROCESSORPROFILE::default();
        // SAFETY: the category is a constant and the profile a local the
        // call fills.
        match unsafe { profiles.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &raw mut profile) } {
            Ok(()) => ProfileRead::Read {
                kind: profile.dwProfileType,
                language: profile.langid,
            },
            // The hook's thread logs nothing (the hook rule): an unread
            // profile is judged as a plain keyboard's where it is read.
            Err(windows::core::Error { .. }) => ProfileRead::Unread,
        }
    }

    /// What a key-down passed to the application types, or `None`: text,
    /// or a control character that ends the word being typed
    /// ([`Typed::Control`]). With Control down and neither Alt nor the
    /// Windows key, a key types no text, only a control character, as
    /// Control+C types U+0003 into an application that translates it.
    /// `deferred` are the key transitions held back behind a held key and
    /// not yet passed on, in order, which the key follows: the modifiers
    /// among them are taken as made, since the key reaches the application
    /// after them.
    /// `front` gives the window in front, called only for a key that may
    /// type, and `view` is Core's view of the foreground, from which a
    /// console host window's own thread is taken.
    pub(crate) fn translate(
        &mut self,
        (vk, scan_code): (u16, u32),
        deferred: &[(u16, bool)],
        (front, view): (impl FnOnce() -> HWND, Option<HookForeground>),
    ) -> Option<Typed> {
        if vk == VK_PACKET.0 {
            return self.packet(u16::try_from(scan_code).ok()?);
        }
        self.high_surrogate = None;
        let modifiers = Modifiers::now().after(deferred);
        let control_only = modifiers.types_control_only();
        if !modifiers.allow_typing() && !control_only {
            return None;
        }
        let window = front();
        if self.composes(window, view) {
            return None;
        }
        // With no thread to read a layout from, the key types nothing.
        let layout = foreground_layout(window, view)?;
        let state = modifiers.key_state();
        let mut buffer = [0u16; 8];
        // SAFETY: the key state and the output buffer are locals of the
        // sizes the call takes; the flag keeps the shared keyboard state,
        // dead keys included, unchanged, so nothing the application relies
        // on is touched.
        let length = unsafe {
            ToUnicodeEx(
                u32::from(vk),
                scan_code,
                &state,
                &mut buffer,
                DO_NOT_CHANGE_STATE,
                Some(layout),
            )
        };
        // Negative for a dead key, which types nothing yet.
        let length = usize::try_from(length).ok()?;
        let units = buffer.get(..length).unwrap_or(&buffer);
        if control_only {
            // A shortcut types no text: only a control character counts,
            // Control+M's carriage return and Control+I's tab among them.
            return ends_word(units).then_some(Typed::Control);
        }
        typed(units)
    }

    /// Whether an input method's layout, or a keyboard text service for its
    /// language, composes the keys typed into the foreground window
    /// `window` (Core's `view` naming a console host's own thread): the
    /// hook then translates nothing and holds no Enter.
    pub(crate) fn composes(&self, window: HWND, view: Option<HookForeground>) -> bool {
        foreground_layout(window, view).is_some_and(|layout| {
            is_input_method(layout) || is_text_service(self.active_keyboard_profile(), layout)
        })
    }

    /// What one `VK_PACKET` key's UTF-16 unit types.
    fn packet(&mut self, unit: u16) -> Option<Typed> {
        if (0xD800..0xDC00).contains(&unit) {
            self.high_surrogate = Some(unit);
            return None;
        }
        let units: Vec<u16> = self
            .high_surrogate
            .take()
            .into_iter()
            .chain([unit])
            .collect();
        typed(&units)
    }
}

/// What a key passed to the application types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Typed {
    /// Text, a tab and a carriage return (Enter) included.
    Text(String),
    /// A control character other than a tab, a carriage return,
    /// Backspace's (U+0008), Control+Backspace's (U+007F) and Escape's
    /// (U+001B): Control+C's or Control+Enter's, which ends the word being typed and
    /// is never spelled, as NVDA's typed-character rule takes it
    /// (`nvda/source/speech/speech.py` 1449 to 1472).
    Control,
}

/// What a key's UTF-16 output types: text, alone or with a tab or a
/// carriage return; control characters that end a word ([`ends_word`]);
/// `None` for nothing, an unpaired surrogate, Backspace's or
/// Control+Backspace's character, whose effect on the word Core takes at
/// the key's end, or control characters mixed with text.
pub(crate) fn typed(units: &[u16]) -> Option<Typed> {
    let text = String::from_utf16(units).ok()?;
    let is_text = !text.is_empty()
        && text
            .chars()
            .all(|character| !character.is_control() || matches!(character, '\t' | '\r'));
    if is_text {
        Some(Typed::Text(text))
    } else {
        ends_word(units).then_some(Typed::Control)
    }
}

/// Whether a key's UTF-16 output is control characters alone, none of them
/// Backspace's, Control+Backspace's or Escape's: NVDA ends the word on any
/// other control character the application receives
/// (`nvda/source/speech/speech.py` 1457 to 1463). Escape never ends it:
/// a dialog's manager takes Escape before the field
/// receives its character, so NVDA's word goes on there, and the hook
/// cannot tell a dialog from a field that receives it.
fn ends_word(units: &[u16]) -> bool {
    String::from_utf16(units).is_ok_and(|text| {
        !text.is_empty()
            && text.chars().all(|character| {
                character.is_control() && !matches!(character, '\u{8}' | '\u{7f}' | '\u{1b}')
            })
    })
}

/// The modifier keys held as a key goes down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent keys, each down or not"
)]
pub(crate) struct Modifiers {
    pub(crate) shift: bool,
    pub(crate) control: bool,
    pub(crate) alt: bool,
    pub(crate) windows: bool,
    pub(crate) caps_lock: bool,
}

impl Modifiers {
    /// The modifiers as they are now: the keys already down, read from the
    /// asynchronous key state, which a low-level hook sees updated for every
    /// key before the one it is deciding; Caps Lock's toggle from the key
    /// state.
    fn now() -> Self {
        let down = |vk: u16| {
            // SAFETY: GetAsyncKeyState takes any virtual-key code.
            let state = unsafe { GetAsyncKeyState(i32::from(vk)) };
            state < 0
        };
        Self {
            shift: down(VK_SHIFT.0),
            control: down(VK_CONTROL.0),
            alt: down(VK_MENU.0),
            windows: down(VK_LWIN.0) || down(VK_RWIN.0),
            // SAFETY: GetKeyState takes any virtual-key code.
            caps_lock: unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1 != 0,
        }
    }

    /// These modifiers once `transitions` are made, in order: a modifier's
    /// press or release, and Caps Lock's press, which toggles it.
    pub(crate) fn after(mut self, transitions: &[(u16, bool)]) -> Self {
        for &(vk, pressed) in transitions {
            match vk {
                0x10 | 0xA0 | 0xA1 => self.shift = pressed,
                0x11 | 0xA2 | 0xA3 => self.control = pressed,
                0x12 | 0xA4 | 0xA5 => self.alt = pressed,
                0x5B | 0x5C => self.windows = pressed,
                0x14 if pressed => self.caps_lock = !self.caps_lock,
                _ => {}
            }
        }
        self
    }

    /// Whether a key pressed with these modifiers types: not with Control or
    /// Alt alone (shortcuts and menu keys), nor with the Windows key; with
    /// both together it is `AltGr`, which types.
    pub(crate) fn allow_typing(self) -> bool {
        !self.windows && self.control == self.alt
    }

    /// Whether a key pressed with these modifiers types only a control
    /// character, if anything: Control without Alt or the Windows key, as
    /// Control+C types U+0003.
    pub(crate) fn types_control_only(self) -> bool {
        !self.windows && self.control && !self.alt
    }

    /// The key state array `ToUnicodeEx` reads the modifiers from.
    fn key_state(self) -> [u8; 256] {
        let held: [(&[u16], bool); 3] = [
            (&[VK_SHIFT.0, VK_LSHIFT.0, VK_RSHIFT.0], self.shift),
            (&[VK_CONTROL.0, VK_LCONTROL.0, VK_RCONTROL.0], self.control),
            (&[VK_MENU.0, VK_LMENU.0, VK_RMENU.0], self.alt),
        ];
        let mut state = [0u8; 256];
        // Each slot is named by its own virtual-key code.
        for (vk, slot) in (0u16..).zip(&mut state) {
            if held.iter().any(|&(vks, down)| down && vks.contains(&vk)) {
                *slot = 0x80;
            } else if vk == VK_CAPITAL.0 && self.caps_lock {
                *slot = 0x01;
            }
        }
        state
    }
}

/// The keyboard layout of the thread that owns the foreground window
/// `foreground`, the thread a key goes to: for a console host window, the
/// console host's own thread, as Core's view of the foreground names it
/// ([`keyboard_thread`]). `None` for no window, or one whose thread
/// cannot be read: thread 0 would read the hook thread's own layout.
fn foreground_layout(foreground: HWND, view: Option<HookForeground>) -> Option<HKL> {
    let thread = window_handle(foreground)
        .and_then(|window| keyboard_thread(window, view))
        // SAFETY: tolerates any handle, answering 0 for a null one.
        .unwrap_or_else(|| unsafe { GetWindowThreadProcessId(foreground, None) });
    // SAFETY: a local read of a thread's layout.
    (thread != 0).then(|| unsafe { GetKeyboardLayout(thread) })
}

/// The thread whose layout translates the keys typed into `foreground`
/// when it is not the one Windows names as the window's owner: the one
/// Core's `view` names, while `view` is about that window. A view about
/// another window is one Core has not yet brought up to date, and names
/// nothing.
pub(crate) fn keyboard_thread(
    foreground: WindowHandle,
    view: Option<HookForeground>,
) -> Option<u32> {
    view.filter(|view| view.window == foreground)
        .and_then(|view| view.keyboard_thread)
}

/// `window` as the model names windows, `None` for a null handle.
pub(crate) fn window_handle(window: HWND) -> Option<WindowHandle> {
    WindowHandle::new(window.0.addr().cast_signed())
}

/// Whether `layout` is an input method's, whose keys compose text the hook
/// cannot know: one for Chinese, Japanese, or Korean, whose input methods
/// are text services under the language's own layout, or an older input
/// method's layout, whose handle's high word starts with hexadecimal E.
/// `ImmIsIME` cannot tell: with text services it answers true for every
/// layout, the US one included (found 2026-10-06).
fn is_input_method(layout: HKL) -> bool {
    let handle = layout.0.addr();
    // The low word of a layout handle is its language id, whose low ten bits
    // are the primary language.
    let language = u16::try_from(handle & 0x3FF).unwrap_or(0);
    let device = (handle >> 16) & 0xFFFF;
    INPUT_METHOD_LANGUAGES.contains(&language) || device & 0xF000 == 0xE000
}

/// Whether the active keyboard `profile` (its type and language) is a
/// keyboard text service for `layout`'s language, which composes text the
/// hook cannot know: Vietnamese Telex and VNI, or an Indic Phonetic
/// keyboard, each under its language's ordinary layout.
/// A profile that cannot be read is taken as a plain keyboard, so the hook
/// still translates (Claude, 2026-12-10): a profile manager that cannot be
/// made would otherwise silence every user's typed echo, where reading it
/// wrong costs only a text service's users the letters it composes.
fn is_text_service(profile: ProfileRead, layout: HKL) -> bool {
    let language = u16::try_from(layout.0.addr() & 0xFFFF).unwrap_or(0);
    match profile {
        ProfileRead::Read { kind, language: of } => {
            kind == TF_PROFILETYPE_INPUTPROCESSOR && of == language
        }
        ProfileRead::Unread => false,
    }
}

/// The active keyboard profile, as Text Services answer it.
#[derive(Clone, Copy, Debug)]
enum ProfileRead {
    /// Its type and language id.
    Read { kind: u32, language: u16 },
    /// No profile manager was made, or it could not say.
    Unread,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn text(text: &str) -> Typed {
        Typed::Text(text.to_owned())
    }

    #[test]
    fn printable_text_a_tab_and_enter_are_typed() {
        assert_eq!(typed(&units("a")), Some(text("a")));
        assert_eq!(typed(&units("é")), Some(text("é")));
        assert_eq!(typed(&units("\t")), Some(text("\t")));
        assert_eq!(typed(&units("\r")), Some(text("\r")));
        assert_eq!(
            typed(&units("´x")),
            Some(text("´x")),
            "a dead key that does not compose types both"
        );
    }

    /// A control character other than a tab, a carriage return,
    /// Backspace's and Control+Backspace's ends the word; those two and
    /// nothing type nothing.
    #[test]
    fn control_characters_end_the_word_but_backspaces_and_nothing_are_not_typed() {
        assert_eq!(typed(&units("\u{1b}")), None, "Escape");
        assert_eq!(typed(&units("\u{3}")), Some(Typed::Control), "Control+C");
        assert_eq!(typed(&units("\n")), Some(Typed::Control), "Control+Enter");
        assert_eq!(typed(&units("\u{8}")), None, "Backspace");
        assert_eq!(typed(&units("\u{7f}")), None, "Control+Backspace");
        assert_eq!(
            typed(&units("a\u{3}")),
            None,
            "text and a control character"
        );
        assert_eq!(typed(&[]), None);
        assert_eq!(typed(&[0xD800]), None, "an unpaired surrogate");
        // Under Control alone a carriage return or a tab ends the word too.
        assert!(ends_word(&units("\r")), "Control+M");
        assert!(ends_word(&units("\t")), "Control+I");
        assert!(!ends_word(&units("\u{8}")), "Control+H");
    }

    #[test]
    fn input_method_layouts_are_known_by_language_or_handle() {
        let layout = |handle: usize| HKL(handle as *mut core::ffi::c_void);
        assert!(!is_input_method(layout(0x0409_0409)), "US English");
        assert!(!is_input_method(layout(0xF020_0409)), "US Dvorak");
        assert!(is_input_method(layout(0x0411_0411)), "Japanese");
        assert!(is_input_method(layout(0x0804_0804)), "Chinese");
        assert!(is_input_method(layout(0x0412_0412)), "Korean");
        assert!(
            is_input_method(layout(0xE001_0409)),
            "an older input method"
        );
    }

    #[test]
    fn a_text_service_for_the_layouts_language_is_known() {
        let vietnamese = HKL(0x042A_042A as *mut core::ffi::c_void);
        // Vietnamese Telex: a text service under the Vietnamese layout.
        let read = |kind, language| ProfileRead::Read { kind, language };
        assert!(is_text_service(
            read(TF_PROFILETYPE_INPUTPROCESSOR, 0x042A),
            vietnamese
        ));
        // The Vietnamese keyboard layout itself.
        assert!(!is_text_service(read(2, 0x042A), vietnamese));
        // A text service for another language than the foreground's.
        assert!(!is_text_service(
            read(TF_PROFILETYPE_INPUTPROCESSOR, 0x0439),
            vietnamese
        ));
        // A profile that cannot be read is taken as a plain keyboard.
        assert!(!is_text_service(ProfileRead::Unread, vietnamese));
    }

    #[test]
    fn a_surrogate_pair_typed_as_two_packets_is_one_character() {
        let mut typing = Typing::default();
        let pair = units("😀");
        assert_eq!(typing.packet(pair[0]), None);
        assert_eq!(typing.packet(pair[1]), Some(text("😀")));
        assert_eq!(typing.packet(u16::from(b'a')), Some(text("a")));
    }

    #[test]
    fn shortcuts_do_not_type_but_altgr_does() {
        let plain = Modifiers::default();
        assert!(plain.allow_typing());
        assert!(
            Modifiers {
                shift: true,
                ..plain
            }
            .allow_typing()
        );
        assert!(
            !Modifiers {
                control: true,
                ..plain
            }
            .allow_typing()
        );
        assert!(!Modifiers { alt: true, ..plain }.allow_typing());
        // Control alone, with Shift or not, types only a control character.
        assert!(
            Modifiers {
                control: true,
                shift: true,
                ..plain
            }
            .types_control_only()
        );
        assert!(!plain.types_control_only());
        assert!(
            !Modifiers {
                control: true,
                alt: true,
                ..plain
            }
            .types_control_only(),
            "AltGr"
        );
        assert!(
            Modifiers {
                control: true,
                alt: true,
                ..plain
            }
            .allow_typing(),
            "AltGr"
        );
        assert!(
            !Modifiers {
                windows: true,
                ..plain
            }
            .allow_typing()
        );
    }

    #[test]
    fn a_console_window_takes_the_thread_core_names_while_it_is_in_front() {
        let console = HookForeground {
            window: WindowHandle::of::<10>(),
            holds_keys: true,
            focus_text: verbatim_model::FocusTextKind::None,
            keyboard_thread: Some(100),
            desktop_switches: 0,
        };
        assert_eq!(
            keyboard_thread(WindowHandle::of::<10>(), Some(console)),
            Some(100)
        );
        assert_eq!(
            keyboard_thread(WindowHandle::of::<20>(), Some(console)),
            None,
            "a view Core has not yet brought up to date"
        );
        assert_eq!(
            keyboard_thread(
                WindowHandle::of::<10>(),
                Some(HookForeground {
                    keyboard_thread: None,
                    desktop_switches: 0,
                    ..console
                })
            ),
            None,
            "a window whose owner Windows names rightly"
        );
        assert_eq!(keyboard_thread(WindowHandle::of::<10>(), None), None);
    }
}
