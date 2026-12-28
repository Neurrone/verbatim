//! The drop-down list of a classic .NET Framework Windows Forms combo box.

use super::{OfCache, Reads};
use crate::platform::{Call, CallbackApis};
use crate::values::{Cached, uia};
use verbatim_model::WindowHandle;
use verbatim_model::property::props;
use verbatim_windows_calls::api::Witnessed;

/// NVDA's test for one: a combo box's control type, framework `WinForm`, its
/// window's class normalized to `COMBOBOX`, a provider description naming
/// `System.Windows.Forms, Version=4.0.0.0`, the `Value` pattern and no `Selection`
/// pattern; then its window's `GetComboBoxInfo` list.
impl OfCache for props::ComboBoxList {
    const READS: Reads = Reads {
        ids: &[
            uia::CONTROL_TYPE,
            uia::FRAMEWORK_ID,
            uia::NATIVE_WINDOW,
            uia::PROVIDER_DESCRIPTION,
            uia::IS_VALUE_PATTERN_AVAILABLE,
            uia::IS_SELECTION_PATTERN_AVAILABLE,
        ],
        also: &[],
    };

    fn read<A: CallbackApis + Witnessed>(from: &mut Cached<'_, A>) -> Call<Option<WindowHandle>> {
        // TODO(port): the drop-down list of a Windows Forms combo box.
        let _ = from;
        Ok(None)
    }
}
