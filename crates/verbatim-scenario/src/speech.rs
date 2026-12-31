//! The speech files: `nvda.txt`, what NVDA said in its two runs, and `snapshot.txt`,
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

    /// Whether the two are the same speech, however each ended.
    #[must_use]
    pub fn says_as(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Say(one) | Self::Cut(one), Self::Say(two) | Self::Cut(two)) => one == two,
            _ => self == other,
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

/// `lines` as a person reads them, each indented.
#[must_use]
pub fn listed(lines: &[Line]) -> String {
    let mut out = String::new();
    write_lines(lines, "  ", &mut out);
    out
}

/// One step's speech in NVDA's two runs, or on their two worlds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Both(pub [Vec<Line>; 2]);

impl Both {
    fn write(&self, label: &str, out: &mut String) {
        let [first, second] = &self.0;
        if first == second {
            write_lines(first, "", out);
            return;
        }
        for (number, lines) in [(1, first), (2, second)] {
            let _ = writeln!(out, "{label} {number}");
            write_lines(lines, "", out);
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
        let split = (0..rest.len()).find_map(|at| match rest.split_at(at) {
            (before, [line, after @ ..]) if *line == second => Some((before, after)),
            _ => None,
        });
        let (before, after) = split.ok_or_else(|| format!("{first:?} has no {second:?}"))?;
        let [first, second] = [parse_lines(before)?, parse_lines(after)?];
        if first == second {
            return Err(format!("the two {label}s agree, so they are written once"));
        }
        Ok(Self([first, second]))
    }
}

fn write_lines(lines: &[Line], indent: &str, out: &mut String) {
    if lines.is_empty() {
        let _ = writeln!(out, "{indent}nothing");
    }
    for line in lines {
        let _ = writeln!(out, "{indent}{line}");
    }
}

fn parse_lines(lines: &[&str]) -> Result<Vec<Line>, String> {
    match lines {
        [] => Err("silence is written \"nothing\"".to_owned()),
        ["nothing"] => Ok(Vec::new()),
        lines => lines.iter().map(|line| Line::parse(line)).collect(),
    }
}

/// What a speech file holds for each step: its heading and its speech.
pub type Steps<T> = Vec<(String, T)>;

/// What Verbatim is expected to say in one step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    /// The speech on each of NVDA's worlds.
    pub speech: Both,
    /// The parity entry that says why it differs from NVDA's.
    pub differs: Option<String>,
}

/// `nvda.txt`'s text.
#[must_use]
pub fn write_nvda(name: &str, steps: &Steps<Both>) -> String {
    write_steps(
        &format!("# NVDA's speech for {name}."),
        steps,
        |speech, out| speech.write("run", out),
    )
}

/// The steps of `nvda.txt`.
///
/// # Errors
///
/// Returns an error naming the step that is not as [`write_nvda`] writes it.
pub fn parse_nvda(text: &str) -> Result<Steps<Both>, String> {
    parse_steps(text, |lines| Both::parse("run", lines))
}

/// `snapshot.txt`'s text.
#[must_use]
pub fn write_snapshot(name: &str, steps: &Steps<Expected>) -> String {
    write_steps(
        &format!("# Verbatim's expected speech for {name}."),
        steps,
        |expected, out| {
            if let Some(entry) = &expected.differs {
                let _ = writeln!(out, "differs {entry}");
            }
            expected.speech.write("world", out);
        },
    )
}

/// The steps of `snapshot.txt`.
///
/// # Errors
///
/// Returns an error naming the step that is not as [`write_snapshot`]
/// writes it.
pub fn parse_snapshot(text: &str) -> Result<Steps<Expected>, String> {
    parse_steps(text, |mut lines| {
        let mut differs = None;
        if let Some((line, rest)) = lines.split_first()
            && let Some(name) = line.strip_prefix("differs ")
        {
            differs = Some(name);
            lines = rest;
        }
        Ok(Expected {
            speech: Both::parse("world", lines)?,
            differs: differs.map(str::to_owned),
        })
    })
}

fn write_steps<T>(title: &str, steps: &Steps<T>, write: impl Fn(&T, &mut String)) -> String {
    let mut out = format!("{title}\n");
    for (heading, step) in steps {
        let _ = writeln!(out, "\n{heading}");
        write(step, &mut out);
    }
    out
}

fn parse_steps<T>(
    text: &str,
    parse: impl Fn(&[&str]) -> Result<T, String>,
) -> Result<Steps<T>, String> {
    let is_heading = |line: &&str| line.starts_with("step ");
    let mut lines = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .peekable();
    let mut steps = Vec::new();
    while let Some(heading) = lines.next() {
        if !is_heading(&heading) {
            return Err(format!("{heading:?} comes before any step"));
        }
        let mut step = Vec::new();
        while let Some(line) = lines.next_if(|line| !is_heading(line)) {
            step.push(line);
        }
        let step = parse(&step).map_err(|error| format!("{heading}: {error}"))?;
        steps.push((heading.to_owned(), step));
    }
    Ok(steps)
}

/// `said` with this run's `token` written [`crate::scenario::RUN`], found
/// as written and as a reader speaks it, with white space inside it where
/// letters and digits meet.
#[must_use]
pub fn without_token(said: &str, token: &str) -> String {
    let said: Vec<char> = said.chars().collect();
    let mut out = String::new();
    let mut rest = said.as_slice();
    while let Some((first, tail)) = rest.split_first() {
        if let Some(after) = after_token(rest, token) {
            out.push_str(crate::scenario::RUN);
            rest = after;
        } else {
            out.push(*first);
            rest = tail;
        }
    }
    out
}

/// `said` with [`crate::scenario::STAGE`] in the address of each file of the
/// harness's, in place of the folder its own folders are in, which is another on
/// each machine.
#[must_use]
pub fn without_stage(said: &str) -> String {
    const FILE: &str = "file:///";
    let folder = format!("/{}", crate::scenario::MARKER);
    let mut addresses = said.split(FILE);
    let mut out = addresses.next().unwrap_or_default().to_owned();
    for address in addresses {
        out.push_str(FILE);
        if let Some((_, own)) = address.split_once(&folder) {
            let _ = write!(out, "{}{folder}{own}", crate::scenario::STAGE);
        } else {
            out.push_str(address);
        }
    }
    out
}

/// What follows `token` at the start of `said`, with white space allowed
/// between its characters, or `None` where it does not start there.
fn after_token<'a>(said: &'a [char], token: &str) -> Option<&'a [char]> {
    let mut rest = said;
    for (index, wanted) in token.chars().enumerate() {
        while index > 0
            && let Some((' ', tail)) = rest.split_first()
        {
            rest = tail;
        }
        let (first, tail) = rest.split_first()?;
        if *first != wanted {
            return None;
        }
        rest = tail;
    }
    Some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(said: &str) -> Line {
        Line::Say(said.to_owned())
    }

    #[test]
    fn nvdas_speech_reads_back_as_written() {
        let text = "# NVDA's speech for x.

step 1: press downarrow
say alpha  2 of 4
tone 440 40

step 2: press a
run 1
nothing
run 2
cut \"\"
sound error
";
        let steps = parse_nvda(text).expect("parses");
        let tone = Line::Tone { hertz: 440, ms: 40 };
        assert_eq!(steps[0].1.0[1], [say("alpha  2 of 4"), tone]);
        assert_eq!(steps[1].1.0[0], []);
        assert_eq!(write_nvda("x", &steps), text);
    }

    #[test]
    fn a_snapshot_reads_back_as_written() {
        let text = "# Verbatim's expected speech for x.

step 1: press a
differs docs/parity/text.md#caret
world 1
say a
world 2
say b

step 2: press b
nothing
";
        let steps = parse_snapshot(text).expect("parses");
        assert_eq!(steps[0].1.speech.0, [[say("a")], [say("b")]]);
        assert_eq!(steps[1].1.differs, None);
        assert_eq!(write_snapshot("x", &steps), text);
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
    fn a_harness_files_address_is_the_same_on_every_machine() {
        let here = "selected file:///F:/a b/e2e-stage/verbatim-e2e-web-x/page.html";
        let there = "selected file:///D:/a/verbatim/verbatim-e2e-web-x/page.html";
        let said = "selected file:///{stage}/verbatim-e2e-web-x/page.html";
        assert_eq!([here, there].map(without_stage), [said, said]);
        let other = "file:///C:/notes.txt and verbatim-e2e-web-x";
        assert_eq!(without_stage(other), other);
    }

    #[test]
    fn the_runs_token_is_found_as_written_and_as_spoken() {
        for said in ["verbatim-x-mwp1l - Notepad", "verbatim-x-mwp 1 l - Notepad"] {
            assert_eq!(without_token(said, "mwp1l"), "verbatim-x-{run} - Notepad");
        }
        assert_eq!(without_token("mwp 2", "mwp1l"), "mwp 2");
    }
}
