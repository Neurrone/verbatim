//! Holds the numbers that the reads ask UI Automation's properties by to Windows' own.

use windows::Win32::UI::Accessibility;

macro_rules! are_windows_own {
    ($($name:ident = $windows:ident($id:literal),)+) => {
        $(const _: () = assert!(
            Accessibility::$windows.0 == $id,
            concat!("`", stringify!($name), "` has not the number of `", stringify!($windows), "`")
        );)+
    };
}

verbatim_model::uia_properties!(are_windows_own);
