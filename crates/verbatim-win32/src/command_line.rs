//! A command line's quoting, by which a process started with it reads each argument
//! whole.

#![forbid(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};

/// `argument` quoted by Windows' command-line rules, the inverse of `CommandLineToArgvW`: one
/// that is empty or holds a space, a tab, a newline or a quote is enclosed
/// in quotes; a quote inside it is preceded by a backslash; backslashes
/// before a quote, or before the closing quote, are doubled. Any other is
/// given as it is.
#[must_use]
pub fn quote(argument: &OsStr) -> OsString {
    /// `"`.
    const QUOTE: u16 = 0x22;
    /// `\`.
    const BACKSLASH: u16 = 0x5C;
    let wide: Vec<u16> = argument.encode_wide().collect();
    let plain = !wide.is_empty()
        && !wide.iter().any(|&unit| {
            [u16::from(b' '), u16::from(b'\t'), u16::from(b'\n'), QUOTE].contains(&unit)
        });
    if plain {
        return argument.to_owned();
    }
    let mut quoted = vec![QUOTE];
    let mut backslashes = 0_usize;
    for unit in wide {
        if unit == BACKSLASH {
            backslashes = backslashes.saturating_add(1);
            continue;
        }
        let doubled = if unit == QUOTE {
            backslashes.saturating_mul(2).saturating_add(1)
        } else {
            backslashes
        };
        quoted.extend(std::iter::repeat_n(BACKSLASH, doubled));
        quoted.push(unit);
        backslashes = 0;
    }
    quoted.extend(std::iter::repeat_n(
        BACKSLASH,
        backslashes.saturating_mul(2),
    ));
    quoted.push(QUOTE);
    OsString::from_wide(&quoted)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each argument quoted by `quote` reaches a real child's `args_os`
    /// whole: a space, a trailing backslash, a quote, backslashes before a
    /// quote, and an empty one. (The test harness reads its arguments as
    /// Unicode, so a name that is not is checked by the next test.)
    #[test]
    fn quoted_arguments_reach_a_real_child_whole() {
        use std::os::windows::process::CommandExt as _;
        if std::env::var_os(QUOTE_CHILD).is_some() {
            let given: Vec<OsString> = std::env::args_os().skip(4).collect();
            let expected: Vec<OsString> = expected_arguments();
            assert_eq!(given, expected, "{expected:?}");
            return;
        }
        let mut line = OsString::new();
        for argument in expected_arguments() {
            line.push(" ");
            line.push(quote(&argument));
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "command_line::tests::quoted_arguments_reach_a_real_child_whole",
                "--",
            ])
            .raw_arg(&line)
            .env(QUOTE_CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success(), "{line:?}");
    }

    /// The variable that makes the test above its own child.
    const QUOTE_CHILD: &str = "VERBATIM_QUOTE_CHILD";

    fn expected_arguments() -> Vec<OsString> {
        vec![
            OsString::from(r"C:\my rec"),
            OsString::from(r"C:\my rec\"),
            OsString::from(r#"say "hi""#),
            OsString::from(r#"a\\"b"#),
            OsString::new(),
            OsString::from("plain"),
        ]
    }

    /// A name that is not valid Unicode keeps its code units through
    /// `quote`, and a trailing backslash is doubled before the closing
    /// quote.
    #[test]
    fn quote_keeps_code_units_and_doubles_a_closing_backslash() {
        use std::os::windows::ffi::OsStringExt as _;
        let name = OsString::from_wide(&[0x43, 0xD800, 0x20, 0x5C]);
        let quoted: Vec<u16> = quote(&name).encode_wide().collect();
        assert_eq!(quoted, [0x22, 0x43, 0xD800, 0x20, 0x5C, 0x5C, 0x22]);
    }
}
