//! Holds the numbers that our code names UI Automation's things by to Windows' own.

use windows::Win32::UI::Accessibility;

macro_rules! are_windows_own {
    ($($group:ident { $($name:ident = $windows:ident($id:literal),)+ })+) => {
        $($(const _: () = assert!(
            Accessibility::$windows.0 == $id,
            concat!("`", stringify!($name), "` has not the number of `", stringify!($windows), "`")
        );)+)+
    };
}

verbatim_windows_calls::uia_numbers!(are_windows_own);
