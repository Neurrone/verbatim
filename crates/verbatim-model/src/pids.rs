//! A list of process ids, as the end-to-end harness names the processes
//! Verbatim ignores: one parse, shared by
//! Core, the listener and the replay.

use crate::Pid;

/// The environment variable the harness sets, before Verbatim starts, to
/// the pids of the processes to ignore, separated by commas. Real users
/// never set it, so for them nothing is ignored.
pub const IGNORE_PIDS_ENV: &str = "VERBATIM_IGNORE_PIDS";

/// The pids in `list`, separated by commas.
///
/// # Errors
///
/// The first entry that is not a process id other than 0.
pub fn parse_pids(list: &str) -> Result<Vec<Pid>, BadPids> {
    if list.trim().is_empty() {
        return Ok(Vec::new());
    }
    list.split(',')
        .map(|entry| match entry.trim().parse::<u32>().map(Pid::known) {
            Ok(Some(pid)) => Ok(pid),
            Ok(None) | Err(std::num::ParseIntError { .. }) => Err(BadPids(entry.to_owned())),
        })
        .collect()
}

/// An entry of a list of pids to ignore that names no process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadPids(pub String);

impl std::fmt::Display for BadPids {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:?} in a list of pids to ignore names no process",
            self.0
        )
    }
}

impl std::error::Error for BadPids {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_pids_parses_and_refuses_one_that_names_no_process() {
        assert_eq!(
            parse_pids(" 12, 345 "),
            Ok(vec![Pid::of::<12>(), Pid::of::<345>()])
        );
        assert_eq!(parse_pids(""), Ok(Vec::new()));
        assert_eq!(parse_pids("12,x"), Err(BadPids("x".to_owned())));
        assert_eq!(parse_pids("12,,345"), Err(BadPids(String::new())));
        assert_eq!(parse_pids("0"), Err(BadPids("0".to_owned())));
    }
}
