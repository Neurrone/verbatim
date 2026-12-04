//! The speech files (`docs/design/rewrite/scenarios.md`, "The speech
//! files"): `nvda.txt`, what NVDA said in its two runs, and `snapshot.txt`,
//! what Verbatim says on each of their worlds, in one layout.

use std::fmt::Write as _;

use crate::text;

/// One utterance, sound or tone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// Heard in full.
    Say(String),
    /// Not heard in full: cancelled, whether or not its audio had started.
    Cut(String),
    /// A sound on its own, by name.
    Sound(String),
    /// A tone on its own.
    Tone {
        /// Its frequency.
        hertz: u32,
        /// Its length in milliseconds.
        ms: u32,
    },
}

impl Line {
    fn parse(line: &str) -> Result<Self, String> {
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        match kind {
            "say" => text::read(rest).map(Self::Say),
            "cut" => text::read(rest).map(Self::Cut),
            "sound" => text::read(rest).map(Self::Sound),
            "tone" => rest
                .split_once(' ')
                .and_then(|(hertz, ms)| {
                    Some(Self::Tone {
                        hertz: hertz.parse().ok()?,
                        ms: ms.parse().ok()?,
                    })
                })
                .ok_or_else(|| format!("{rest:?} is not a tone's hertz and milliseconds")),
            _ => Err(format!("{line:?} is no speech line")),
        }
    }
}

impl std::fmt::Display for Line {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Say(said) => write!(formatter, "say {}", text::write(said)),
            Self::Cut(said) => write!(formatter, "cut {}", text::write(said)),
            Self::Sound(name) => write!(formatter, "sound {}", text::write(name)),
            Self::Tone { hertz, ms } => write!(formatter, "tone {hertz} {ms}"),
        }
    }
}

/// One unit's speech in NVDA's two runs, or on their two worlds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Both(pub [Vec<Line>; 2]);

impl Both {
    /// Whether nothing was said in either.
    #[must_use]
    pub fn is_silent(&self) -> bool {
        self.0.iter().all(Vec::is_empty)
    }

    fn write(&self, label: &str, out: &mut String) {
        let [first, second] = &self.0;
        if first == second {
            write_lines(first, out);
            return;
        }
        for (number, lines) in [(1, first), (2, second)] {
            let _ = writeln!(out, "{label} {number}");
            write_lines(lines, out);
        }
    }

    fn parse(label: &str, lines: &[&str]) -> Result<Self, String> {
        let first = format!("{label} 1");
        let second = format!("{label} 2");
        let Some(rest) = lines
            .split_first()
            .and_then(|(line, rest)| (*line == first).then_some(rest))
        else {
            let both = parse_lines(lines)?;
            return Ok(Self([both.clone(), both]));
        };
        let at = rest
            .iter()
            .position(|line| *line == second)
            .ok_or_else(|| format!("{first:?} has no {second:?}"))?;
        let [first, second] = [parse_lines(&rest[..at])?, parse_lines(&rest[at + 1..])?];
        if first == second {
            return Err(format!("the two {label}s agree, so they are written once"));
        }
        Ok(Self([first, second]))
    }
}

fn write_lines(lines: &[Line], out: &mut String) {
    if lines.is_empty() {
        out.push_str("nothing\n");
    }
    for line in lines {
        let _ = writeln!(out, "{line}");
    }
}

fn parse_lines(lines: &[&str]) -> Result<Vec<Line>, String> {
    match lines {
        [] => Err("silence is written \"nothing\"".to_owned()),
        ["nothing"] => Ok(Vec::new()),
        lines => lines.iter().map(|line| Line::parse(line)).collect(),
    }
}

/// What a speech file holds for each unit of the body: its headings and its
/// speech.
pub type Units<T> = Vec<(Vec<String>, T)>;

/// The headings of `units`.
#[must_use]
pub fn headings<T>(units: &Units<T>) -> Vec<Vec<String>> {
    units.iter().map(|(headings, _)| headings.clone()).collect()
}

/// What Verbatim is expected to say in one unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expected {
    /// On each of NVDA's worlds.
    Nvda {
        /// The speech.
        speech: Both,
        /// The parity entry that says why it differs from NVDA's.
        differs: Option<String>,
    },
    /// On Verbatim's own world alone.
    Verbatim(Vec<Line>),
}

impl Expected {
    /// What a live run may say.
    #[must_use]
    pub fn worlds(&self) -> [&[Line]; 2] {
        match self {
            Self::Nvda { speech, .. } => [&speech.0[0], &speech.0[1]],
            Self::Verbatim(lines) => [lines, lines],
        }
    }
}

/// `nvda.txt`'s text.
#[must_use]
pub fn write_nvda(name: &str, units: &Units<Both>) -> String {
    write_units(
        &format!("# NVDA's speech for {name}, from the body's first step."),
        units,
        |speech, out| speech.write("run", out),
    )
}

/// The units of `nvda.txt`.
///
/// # Errors
///
/// Returns an error naming the unit that is not as [`write_nvda`] writes it.
pub fn parse_nvda(text: &str) -> Result<Units<Both>, String> {
    parse_units(text, |lines| Both::parse("run", lines))
}

/// `snapshot.txt`'s text.
#[must_use]
pub fn write_snapshot(name: &str, units: &Units<Expected>) -> String {
    write_units(
        &format!("# Verbatim's expected speech for {name}, from the body's first step."),
        units,
        |expected, out| match expected {
            Expected::Nvda { speech, differs } => {
                if let Some(entry) = differs {
                    let _ = writeln!(out, "differs {entry}");
                }
                speech.write("world", out);
            }
            Expected::Verbatim(lines) => {
                out.push_str("world verbatim\n");
                write_lines(lines, out);
            }
        },
    )
}

/// The units of `snapshot.txt`.
///
/// # Errors
///
/// Returns an error naming the unit that is not as [`write_snapshot`]
/// writes it.
pub fn parse_snapshot(text: &str) -> Result<Units<Expected>, String> {
    parse_units(text, |lines| match lines {
        ["world verbatim", lines @ ..] => parse_lines(lines).map(Expected::Verbatim),
        [first, lines @ ..] if first.starts_with("differs ") => Ok(Expected::Nvda {
            speech: Both::parse("world", lines)?,
            differs: Some(first["differs ".len()..].to_owned()),
        }),
        lines => Ok(Expected::Nvda {
            speech: Both::parse("world", lines)?,
            differs: None,
        }),
    })
}

fn write_units<T>(title: &str, units: &Units<T>, write: impl Fn(&T, &mut String)) -> String {
    let mut out = format!("{title}\n");
    for (headings, unit) in units {
        out.push('\n');
        for heading in headings {
            let _ = writeln!(out, "{heading}");
        }
        write(unit, &mut out);
    }
    out
}

/// The units of a speech file, each unit's lines read by `parse`.
pub(crate) fn parse_units<T>(
    text: &str,
    parse: impl Fn(&[&str]) -> Result<T, String>,
) -> Result<Units<T>, String> {
    let is_heading = |line: &&str| line.starts_with("step ");
    let mut lines = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .peekable();
    let mut units = Vec::new();
    while lines.peek().is_some() {
        let mut headings = Vec::new();
        while let Some(heading) = lines.next_if(is_heading) {
            headings.push(heading.to_owned());
        }
        let mut unit = Vec::new();
        while let Some(line) = lines.next_if(|line| !is_heading(line)) {
            unit.push(line);
        }
        let Some(last) = headings.last() else {
            return Err(format!("{:?} comes before any step", unit[0]));
        };
        let unit = parse(&unit).map_err(|error| format!("{last}: {error}"))?;
        units.push((headings, unit));
    }
    Ok(units)
}

/// `said` with this run's `token` written [`crate::scenario::RUN`], found
/// as written and as a reader speaks it, with white space inside it where
/// letters and digits meet.
#[must_use]
pub fn without_token(said: &str, token: &str) -> String {
    let said: Vec<char> = said.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    while at < said.len() {
        let mut end = at;
        let found = token.chars().enumerate().all(|(index, wanted)| {
            while index > 0 && said.get(end) == Some(&' ') {
                end += 1;
            }
            let matched = said.get(end) == Some(&wanted);
            end += 1;
            matched
        });
        if found {
            out.push_str(crate::scenario::RUN);
            at = end;
        } else {
            out.push(said[at]);
            at += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(said: &str) -> Line {
        Line::Say(said.to_owned())
    }

    #[test]
    fn nvdas_speech_reads_back_as_written() {
        let text = "# NVDA's speech for x, from the body's first step.

step 1: press escape
step 2: press downarrow
say alpha  2 of 4
tone 440 40

step 3: press a
run 1
nothing
run 2
cut \"\"
sound error
";
        let units = parse_nvda(text).expect("parses");
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].0.len(), 2);
        let tone = Line::Tone { hertz: 440, ms: 40 };
        assert_eq!(units[0].1.0[1], [say("alpha  2 of 4"), tone]);
        assert_eq!(units[1].1.0[0], []);
        assert_eq!(write_nvda("x", &units), text);
    }

    #[test]
    fn a_snapshot_reads_back_as_written() {
        let text = "# Verbatim's expected speech for x, from the body's first step.

step 1: press a
differs docs/parity/text.md#caret
world 1
say a
world 2
say b

step 2: press b
world verbatim
say c

step 3: press c
nothing
";
        let units = parse_snapshot(text).expect("parses");
        assert_eq!(units[0].1.worlds(), [&[say("a")], &[say("b")]]);
        assert_eq!(units[1].1, Expected::Verbatim(vec![say("c")]));
        assert_eq!(write_snapshot("x", &units), text);
    }

    #[test]
    fn a_speech_file_written_otherwise_is_refused() {
        for (text, error) in [
            ("say a", "\"say a\" comes before any step"),
            ("step 1: x", "step 1: x: silence is written \"nothing\""),
            (
                "step 1: x\nhear a",
                "step 1: x: \"hear a\" is no speech line",
            ),
            (
                "step 1: x\nrun 1\nsay a",
                "step 1: x: \"run 1\" has no \"run 2\"",
            ),
            (
                "step 1: x\nrun 1\nsay a\nrun 2\nsay a",
                "step 1: x: the two runs agree, so they are written once",
            ),
            (
                "step 1: x\ntone 4",
                "step 1: x: \"4\" is not a tone's hertz and milliseconds",
            ),
        ] {
            assert_eq!(parse_nvda(text), Err(error.to_owned()), "{text}");
        }
    }

    #[test]
    fn the_runs_token_is_found_as_written_and_as_spoken() {
        for said in ["verbatim-x-mwp1l - Notepad", "verbatim-x-mwp 1 l - Notepad"] {
            assert_eq!(without_token(said, "mwp1l"), "verbatim-x-{run} - Notepad");
        }
        assert_eq!(without_token("mwp 2", "mwp1l"), "mwp 2");
    }
}
