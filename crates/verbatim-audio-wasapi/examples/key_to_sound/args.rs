//! The command line. An option that a command does not have is refused, since it
//! would otherwise measure by the default in its place and not say so.

use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

/// How the program is run.
pub(super) const USAGE: &str = "usage: key_to_sound known [--count 20] | overlap [--count 20] | keys --window <text of its title> --keys down[,tab...] [--count 20] [--quiet-ms 1000] [--cut-after-ms <ms>] [--limit-ms 3000] [--each] [--stretches]; the top of examples/key_to_sound/main.rs says more";

/// What is measured.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Asked {
    Known { count: usize },
    Overlap { count: usize },
    Keys(Keys),
}

/// How `keys` measures, each time in milliseconds.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Keys {
    /// Text that the title of the window in front holds.
    pub(super) window: String,
    /// The keys pressed in turn.
    pub(super) keys: Vec<String>,
    pub(super) count: usize,
    pub(super) quiet_ms: u64,
    /// How long after an answer began the next key cuts it, if any does.
    pub(super) cut_after_ms: Option<u64>,
    pub(super) limit_ms: u64,
    /// Whether every key is printed.
    pub(super) each: bool,
    /// Whether what sounded after each key is.
    pub(super) stretches: bool,
}

impl Asked {
    /// Reads the arguments after the program's own name.
    ///
    /// # Errors
    ///
    /// What is missing, unknown or not a number.
    pub(super) fn parse(args: Vec<String>) -> Result<Self, String> {
        let mut args = args.into_iter().peekable();
        let command = args.next().ok_or("no command was given")?;
        let mut options = Options(HashMap::new());
        while let Some(arg) = args.next() {
            let name = arg
                .strip_prefix("--")
                .ok_or_else(|| format!("{arg} is no option"))?;
            let value = args.next_if(|value| !value.starts_with("--"));
            if options.0.insert(name.to_owned(), value).is_some() {
                return Err(format!("{arg} is given twice"));
            }
        }
        let count = options.number("count")?.unwrap_or(20);
        let asked = match command.as_str() {
            "known" => Self::Known { count },
            "overlap" => Self::Overlap { count },
            "keys" => Self::Keys(Keys {
                window: options.text("window")?.ok_or("keys needs --window")?,
                keys: options
                    .text("keys")?
                    .ok_or("keys needs --keys")?
                    .split(',')
                    .map(str::to_owned)
                    .collect(),
                count,
                quiet_ms: options.number("quiet-ms")?.unwrap_or(1_000),
                cut_after_ms: options.number("cut-after-ms")?,
                limit_ms: options.number("limit-ms")?.unwrap_or(3_000),
                each: options.flag("each")?,
                stretches: options.flag("stretches")?,
            }),
            unknown => return Err(format!("there is no command {unknown}")),
        };
        match options.0.keys().min() {
            Some(unread) => Err(format!("{command} has no option --{unread}")),
            None => Ok(asked),
        }
    }
}

/// The options given and not read yet, each with its value if it has one.
struct Options(HashMap<String, Option<String>>);

impl Options {
    /// Takes the value of the option `name`, if it is given.
    fn text(&mut self, name: &str) -> Result<Option<String>, String> {
        match self.0.remove(name) {
            None => Ok(None),
            Some(Some(value)) => Ok(Some(value)),
            Some(None) => Err(format!("--{name} needs a value")),
        }
    }

    fn number<N>(&mut self, name: &str) -> Result<Option<N>, String>
    where
        N: FromStr<Err: fmt::Display>,
    {
        self.text(name)?
            .map(|text| {
                text.parse()
                    .map_err(|error| format!("--{name} {text}: {error}"))
            })
            .transpose()
    }

    /// Takes the option `name`, which has no value, and says whether it is given.
    fn flag(&mut self, name: &str) -> Result<bool, String> {
        match self.0.remove(name) {
            None => Ok(false),
            Some(None) => Ok(true),
            Some(Some(value)) => Err(format!("--{name} has no value, and {value} was given")),
        }
    }
}

/// The settings that the figures were measured with.
impl fmt::Display for Asked {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Known { count } => write!(out, "measured with: known, --count {count}"),
            Self::Overlap { count } => write!(out, "measured with: overlap, --count {count}"),
            Self::Keys(keys) => {
                write!(
                    out,
                    "measured with: keys, --window {:?}, --keys {}, --count {}, --quiet-ms {}, ",
                    keys.window,
                    keys.keys.join(","),
                    keys.count,
                    keys.quiet_ms,
                )?;
                match keys.cut_after_ms {
                    Some(ms) => write!(out, "--cut-after-ms {ms}")?,
                    None => write!(out, "no --cut-after-ms")?,
                }
                write!(out, ", --limit-ms {}", keys.limit_ms)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(line: &str) -> Result<Asked, String> {
        Asked::parse(line.split_whitespace().map(str::to_owned).collect())
    }

    /// An option of no command or of another one, one without its value and one
    /// with a value it does not take are refused, never measured without.
    #[test]
    fn a_command_line_that_would_measure_something_else_is_refused() {
        for (line, why) in [
            ("", "no command was given"),
            ("key", "there is no command key"),
            (
                "keys --window a --keys down --quiet 16500",
                "keys has no option --quiet",
            ),
            (
                "keys --window a --keys down --cut-after 300",
                "keys has no option --cut-after",
            ),
            ("known --limit-ms 5", "known has no option --limit-ms"),
            ("overlap --each", "overlap has no option --each"),
            ("known 40", "40 is no option"),
            ("known --count", "--count needs a value"),
            (
                "known --count some",
                "--count some: invalid digit found in string",
            ),
            ("known --count 1 --count 2", "--count is given twice"),
            ("keys --keys down", "keys needs --window"),
            ("keys --window a", "keys needs --keys"),
            (
                "keys --window a --keys down --each 5",
                "--each has no value, and 5 was given",
            ),
        ] {
            assert_eq!(asked(line), Err(why.to_owned()), "{line}");
        }
    }

    /// The settings are said as they were read, a default as the value it is.
    #[test]
    fn the_settings_used_are_said() {
        for (line, said) in [
            ("known", "measured with: known, --count 20"),
            ("overlap --count 3", "measured with: overlap, --count 3"),
            (
                "keys --window a --keys down,tab",
                "measured with: keys, --window \"a\", --keys down,tab, --count 20, --quiet-ms 1000, no --cut-after-ms, --limit-ms 3000",
            ),
            (
                "keys --each --window a --keys up --count 5 --quiet-ms 16500 --cut-after-ms 300 --limit-ms 9 --stretches",
                "measured with: keys, --window \"a\", --keys up, --count 5, --quiet-ms 16500, --cut-after-ms 300, --limit-ms 9",
            ),
        ] {
            assert_eq!(
                asked(line).map(|asked| asked.to_string()).as_deref(),
                Ok(said)
            );
        }
    }
}
