//! Holds the numbers that our code names MSAA's things, the `WinEvent`s and Core's by to
//! Windows' own.

#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "each number of the lists is one of these modules'"
    )
)]
use windows::Win32::UI::{
    Accessibility::*, Controls::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*,
};

macro_rules! are_windows_own {
    ($($group:ident {
        $($name:ident = $windows:ident $(.$field:tt)?($number:literal),)+
    })+) => {
        $($(const _: () = assert!(
            $windows $(.$field)? == $number,
            concat!("`", stringify!($name), "` has not the number of `", stringify!($windows), "`")
        );)+)+
    };
}

verbatim_windows_calls::msaa_numbers!(are_windows_own);
verbatim_model::core_windows_numbers!(are_windows_own);
