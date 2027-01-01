//! The accessible description of a text field that is no window of wxWidgets' own.
//!
//! A `wxSpinCtrl` is two native windows: an arrow pair, which is all that its
//! `wxAccessible` answers for, and a text field, which has the focus and so is what a
//! reader reads. The field keeps Windows' own accessible object, with its name, role and
//! value, and is given a description by annotation (`IAccPropServices`).

use verbatim_log::{self as log, Category};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CLSID_AccPropServices, IAccPropServices, PROPID_ACC_DESCRIPTION,
};
use windows::Win32::UI::WindowsAndMessaging::{CHILDID_SELF, OBJID_CLIENT};
use windows::core::HSTRING;

use crate::foreground::hwnd_of;
use crate::gui_thread::GuiThread;

/// The description of a field, which it has while this lives. Windows asks that it is
/// taken away before the field goes, so what holds this owns the field.
pub(crate) struct FieldDescription {
    gui: GuiThread,
    window: usize,
}

impl FieldDescription {
    /// Gives the native text field `window` the description `text`.
    pub(crate) fn new(gui: GuiThread, window: usize, text: &str) -> Self {
        gui.describe_field(window, text);
        Self { gui, window }
    }
}

impl Drop for FieldDescription {
    fn drop(&mut self) {
        self.gui.clear_field_description(self.window);
    }
}

fn services() -> windows::core::Result<IAccPropServices> {
    // SAFETY: an in-process COM object on this thread, on which wxWidgets has
    // initialized COM.
    unsafe { CoCreateInstance(&CLSID_AccPropServices, None, CLSCTX_INPROC_SERVER) }
}

/// Gives the field `window` the description `text`. Where Windows refuses, the text is
/// only seen.
pub(crate) fn describe_now(window: usize, text: &str) {
    let Some(field) = hwnd_of(window) else {
        log::defect!(Category::Gui, "a text field to describe has no window");
        return;
    };
    let described = services().and_then(|services| {
        // SAFETY: a window of this thread's, and a string that outlives the call.
        unsafe {
            services.SetHwndPropStr(
                field,
                OBJID_CLIENT.0.cast_unsigned(),
                CHILDID_SELF,
                PROPID_ACC_DESCRIPTION,
                &HSTRING::from(text),
            )
        }
    });
    if let Err(error) = described {
        log::warning!(
            Category::Gui,
            %error,
            "a text field was not given its description"
        );
    }
}

/// Takes the description of the field `window` away.
pub(crate) fn clear_now(window: usize) {
    let Some(field) = hwnd_of(window) else {
        return;
    };
    let cleared = services().and_then(|services| {
        // SAFETY: a window of this thread's, and a list that outlives the call.
        unsafe {
            services.ClearHwndProps(
                field,
                OBJID_CLIENT.0.cast_unsigned(),
                CHILDID_SELF,
                &[PROPID_ACC_DESCRIPTION],
            )
        }
    });
    if let Err(error) = cleared {
        log::warning!(
            Category::Gui,
            %error,
            "a text field's description was not taken away"
        );
    }
}
