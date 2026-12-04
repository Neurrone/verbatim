//! NVDA in a recording run: its pinned configuration, and the capture loaded
//! into it (`nvda/verbatimCapture.py`), which tells what NVDA says and does
//! as it happens. Everything is decided from that log ([`Log`]): when NVDA
//! has handled a step, and what it said.

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use verbatim_scenario::scenario::{Action, Evidence, Setting};
use verbatim_scenario::speech::Line;
use verbatim_world::format::{Key, Line as WorldLine};

use crate::recorder::Clock;
use crate::timeline::Timeline;

const PLUGIN: &str = include_str!("../nvda/verbatimCapture.py");
const SETTINGS: &str = include_str!("../nvda/nvda.ini");

/// How long NVDA may take to start, and to do what was queued.
const LIMIT: Duration = Duration::from_secs(60);

/// What NVDA did, as the capture tells it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Did {
    /// It started: its version and its process's id.
    Ready(String, u32),
    /// It requested speech: its number and its text.
    Say(u32, String),
    /// That speech was heard to its end.
    Said(u32),
    /// It cancelled its speech.
    Cancel,
    /// It played a sound.
    Sound(String),
    /// It played a tone: its hertz and milliseconds.
    Tone(u32, u32),
    /// A key reached its hook: the code, the scan code, the hook's flags, the
    /// characters, the lock's state, and when it was passed on.
    Key(u16, u16, u32, String, Option<bool>, Option<i64>),
    /// It passed on a key it had kept: the code and the flags.
    Resent(u16, u32),
    /// Its helper registered in a process.
    Helper(u32),
    /// It executed an event: its name, and its object's for a focus.
    Event(String, Option<String>),
    /// It did everything queued before this number came.
    Answer(u64),
}

/// The hook's flag of a key's release.
const RELEASED: u32 = 0x80;

/// One line of the log: the performance counter, and what NVDA did then.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    pub(crate) at: i64,
    pub(crate) did: Did,
}

impl Entry {
    fn parse(line: &str) -> io::Result<Self> {
        let (at, kind, value): (i64, String, serde_json::Value) = serde_json::from_str(line)?;
        let did = if value.is_null() {
            serde_json::from_value(kind.into())?
        } else {
            serde_json::from_value(serde_json::json!({ kind: value }))?
        };
        Ok(Self { at, did })
    }

    /// Whether NVDA makes a sound or stops one.
    fn is_speech(&self) -> bool {
        matches!(
            self.did,
            Did::Say(..) | Did::Said(_) | Did::Cancel | Did::Sound(_) | Did::Tone(..)
        )
    }
}

/// Everything NVDA has done in the run so far.
#[derive(Debug, Default)]
pub(crate) struct Log(pub(crate) Vec<Entry>);

impl Log {
    /// Whether NVDA has been given all that a step caused: its keys, and the
    /// event that carries its evidence. What it then does with them is done
    /// once it answers.
    fn received(&self, from: usize, action: &Action, until: Option<&Evidence>) -> bool {
        let since = &self.0[from..];
        let keys = since
            .iter()
            .filter(|entry| matches!(entry.did, Did::Key(_, _, flags, ..) if flags & RELEASED == 0))
            .count();
        let executed = |wanted: &str, named: &str| {
            since.iter().any(|entry| match &entry.did {
                Did::Event(event, name) => event == wanted && name.as_deref() == Some(named),
                _ => false,
            })
        };
        let input = match action {
            Action::Press(pressed) => keys >= pressed.pressed().split('+').count(),
            Action::PressTwice(pressed) => keys >= 2 * pressed.pressed().split('+').count(),
            Action::Type(typed) => {
                let typing = |entry: &&Entry| matches!(&entry.did, Did::Event(event, _) if event == "typedCharacter");
                since.iter().filter(typing).count() >= typed.chars().count()
            }
            Action::Focus(_) | Action::Front(_) | Action::Close(_) => true,
        };
        input
            && match until {
                Some(Evidence::Focus(name)) => executed("gainFocus", name),
                Some(Evidence::Front(window)) => executed(
                    "foreground",
                    &crate::scenario_file::with_token(&window.title),
                ),
                _ => true,
            }
    }

    /// Whether all the speech requested since the last cancel was heard.
    fn is_silent(&self) -> bool {
        let last = self.0.iter().rposition(|entry| entry.did == Did::Cancel);
        let since = &self.0[last.map_or(0, |at| at + 1)..];
        since.iter().all(|entry| match entry.did {
            Did::Say(number, _) => since.iter().any(|other| other.did == Did::Said(number)),
            _ => true,
        })
    }

    /// What NVDA said in `range`, each utterance cut off unless it was heard
    /// to its end, then or later.
    pub(crate) fn speech(&self, range: std::ops::Range<usize>) -> Vec<Line> {
        self.0[range]
            .iter()
            .filter_map(|entry| match &entry.did {
                Did::Say(number, text) => {
                    let heard = self.0.iter().any(|other| other.did == Did::Said(*number));
                    let text = crate::scenario_file::without_token(text);
                    Some(if heard {
                        Line::Say(text)
                    } else {
                        Line::Cut(text)
                    })
                }
                Did::Sound(name) => Some(Line::Sound(name.clone())),
                Did::Tone(hertz, ms) => Some(Line::Tone {
                    hertz: *hertz,
                    ms: *ms,
                }),
                _ => None,
            })
            .collect()
    }

    /// The world's lines for the keys in `range`, each passed on when NVDA
    /// passed it, at once or after keeping it.
    pub(crate) fn keys(&self, range: std::ops::Range<usize>, clock: Clock) -> Vec<WorldLine> {
        let mut keys: Vec<Key> = Vec::new();
        for entry in &self.0[range] {
            match &entry.did {
                Did::Key(vk, scan, flags, chars, toggled, passed) => keys.push(Key {
                    t: clock.at(entry.at),
                    vk: *vk,
                    scan: *scan,
                    flags: *flags,
                    injected: flags & 0x10 != 0,
                    chars: chars.clone(),
                    toggled: *toggled,
                    passed: passed.map(|passed| clock.at(passed)),
                }),
                Did::Resent(vk, flags) => {
                    let same = |key: &&mut Key| {
                        key.vk == *vk && (key.flags ^ flags) & RELEASED == 0 && key.passed.is_none()
                    };
                    if let Some(key) = keys.iter_mut().find(same) {
                        key.passed = Some(clock.at(entry.at));
                    }
                }
                _ => {}
            }
        }
        keys.into_iter().map(WorldLine::Key).collect()
    }
}

/// The NVDA of a recording run, exited when this is dropped.
pub(crate) struct Capture {
    stream: TcpStream,
    lines: mpsc::Receiver<io::Result<Entry>>,
    asked: u64,
    /// What it has done.
    pub(crate) log: Log,
    /// Its version.
    pub(crate) version: String,
}

/// When NVDA had handled a step.
pub(crate) struct Settled {
    /// When it said so.
    pub(crate) handled: i64,
    /// When it last spoke, or `handled` when it said nothing.
    pub(crate) spoke: i64,
}

/// The folder NVDA is installed in.
fn installed() -> PathBuf {
    let files = std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into());
    Path::new(&files).join("NVDA")
}

/// The settings a run's NVDA has, `settings` changed from the pinned ones.
fn configuration(settings: &[Setting]) -> String {
    use std::fmt::Write as _;
    let mut text = SETTINGS.to_owned();
    for setting in settings {
        let (path, value) = setting.nvda();
        for (depth, name) in path.iter().enumerate() {
            let last = depth + 1 == path.len();
            let (open, close) = ("[".repeat(depth + 1), "]".repeat(depth + 1));
            let _ = if last {
                writeln!(text, "{name} = {value}")
            } else {
                writeln!(text, "{open}{name}{close}")
            };
        }
    }
    text
}

impl Capture {
    /// Starts the installed NVDA on a new configuration in `folder`, and
    /// waits until it has reported the focus. `heard` is given each entry of
    /// its log as it comes.
    ///
    /// # Errors
    ///
    /// Returns an error when an NVDA runs already, which this one would end,
    /// or when it does not start.
    pub(crate) fn start(
        folder: &Path,
        settings: &[Setting],
        timeline: Timeline,
        heard: impl Fn(&Entry) -> io::Result<()> + Send + 'static,
    ) -> io::Result<Self> {
        let program = |name: &str| {
            let mut command = Command::new(installed().join(name));
            command.creation_flags(crate::CREATE_NO_WINDOW);
            command
        };
        if program("nvda_noUIAccess.exe")
            .arg("--check-running")
            .status()?
            .success()
        {
            return Err(io::Error::other(
                "an NVDA is running, which the recording's would end: exit it first",
            ));
        }
        let plugins = folder.join(r"scratchpad\globalPlugins");
        fs::create_dir_all(&plugins)?;
        fs::write(folder.join("nvda.ini"), configuration(settings))?;
        fs::write(plugins.join("verbatimCapture.py"), PLUGIN)?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        fs::write(plugins.join("port"), port.to_string())?;
        // NVDA has UI access, so only the shell can start it, as its own
        // slave asks it to.
        program("nvda_slave.exe")
            .args(["launchNVDA", "--config-path"])
            .arg(folder)
            .arg("--log-file")
            .arg(folder.join("nvda.log"))
            .spawn()?;
        let (connected, connection) = mpsc::channel();
        thread::spawn(move || connected.send(listener.accept()));
        let (stream, _) = connection.recv_timeout(LIMIT).map_err(|_| {
            io::Error::other(format!("NVDA's capture did not connect within {LIMIT:?}"))
        })??;
        let (read, lines) = mpsc::channel();
        let reader = BufReader::new(stream.try_clone()?);
        thread::spawn(move || {
            for line in reader.lines() {
                let entry = line
                    .and_then(|line| Entry::parse(&line))
                    .and_then(|entry| heard(&entry).map(|()| entry));
                if let Ok(entry) = &entry
                    && entry.is_speech()
                {
                    timeline.push_nvda_event(&format!("{:?}", entry.did));
                }
                if read.send(entry).is_err() {
                    return;
                }
            }
        });
        let mut capture = Self {
            stream,
            lines,
            asked: 0,
            log: Log::default(),
            version: String::new(),
        };
        let deadline = Instant::now() + LIMIT;
        loop {
            if let Did::Ready(version, _) = &capture.next(deadline)?.did {
                capture.version = version.clone();
                return Ok(capture);
            }
        }
    }

    /// Takes what NVDA did next.
    fn next(&mut self, deadline: Instant) -> io::Result<&Entry> {
        if self.next_within(deadline)? {
            return Ok(&self.log.0[self.log.0.len() - 1]);
        }
        Err(io::Error::other(format!(
            "NVDA did not do what was waited for; it did last: {:?}",
            self.log.0.iter().rev().take(10).collect::<Vec<_>>()
        )))
    }

    /// Takes what NVDA did next, unless it does nothing until `deadline`.
    fn next_within(&mut self, deadline: Instant) -> io::Result<bool> {
        let left = deadline.saturating_duration_since(Instant::now());
        match self.lines.recv_timeout(left) {
            Ok(entry) => {
                self.log.0.push(entry?);
                Ok(true)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(false),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(io::Error::other("NVDA's capture ended"))
            }
        }
    }

    /// Takes everything it has done that has not been taken.
    pub(crate) fn take_arrived(&mut self) -> io::Result<()> {
        while self.next_within(Instant::now())? {}
        Ok(())
    }

    /// Waits until NVDA has handled the step that started at `from` in the
    /// log, and has then said all it says and nothing more for `quiet`.
    pub(crate) fn settle(
        &mut self,
        from: usize,
        step: Option<(&Action, Option<&Evidence>)>,
        quiet: Duration,
    ) -> io::Result<Settled> {
        let deadline = Instant::now() + LIMIT;
        while let Some((action, until)) = step
            && !self.log.received(from, action, until)
        {
            self.next(deadline)?;
        }
        self.asked += 1;
        writeln!(self.stream, "{}", self.asked)?;
        let handled = loop {
            let asked = self.asked;
            let entry = self.next(deadline)?;
            if entry.did == Did::Answer(asked) {
                break entry.at;
            }
        };
        let mut quiet_since = Instant::now();
        loop {
            if !self.log.is_silent() {
                self.next(deadline)?;
                quiet_since = Instant::now();
            } else if !self.next_within(quiet_since + quiet)? {
                break;
            } else if self.log.0.last().is_some_and(Entry::is_speech) {
                quiet_since = Instant::now();
            }
        }
        let spoke = self.log.0[from..]
            .iter()
            .rev()
            .find(|entry| matches!(entry.did, Did::Say(..) | Did::Sound(_) | Did::Tone(..)))
            .map_or(handled, |entry| entry.at);
        Ok(Settled { handled, spoke })
    }

    /// Waits until NVDA has said something that starts with `text` since
    /// `from` in the log.
    pub(crate) fn hear(&mut self, from: usize, text: &str) -> io::Result<()> {
        let deadline = Instant::now() + LIMIT;
        let said = |entry: &Entry| matches!(&entry.did, Did::Say(_, said) if crate::scenario_file::says(said, text));
        while !self.log.0[from..].iter().any(said) {
            self.next(deadline)?;
        }
        Ok(())
    }

    /// Exits NVDA, which exits when its capture's connection ends, and takes
    /// what it did as it exited.
    pub(crate) fn exit(&mut self) -> io::Result<()> {
        self.stream.shutdown(Shutdown::Write)?;
        let deadline = Instant::now() + LIMIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(Ok(entry)) => self.log.0.push(entry),
                // Its process has gone, with its end of the connection.
                Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    return Err(io::Error::other(format!("NVDA did not exit in {LIMIT:?}")));
                }
            }
        }
    }
}

impl Drop for Capture {
    /// A run that failed leaves no NVDA behind.
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(lines: &[&str]) -> Log {
        Log(lines
            .iter()
            .map(|line| Entry::parse(line).expect("the capture's line"))
            .collect())
    }

    fn step(action: &str, until: &str) -> (Action, Evidence) {
        let text = format!("body\n{action}\n  until {until}");
        let scenario = verbatim_scenario::scenario::Scenario::parse("x", &text).expect("parses");
        let unit = &scenario.body[0];
        (unit.action.clone(), unit.until.clone())
    }

    #[test]
    fn a_step_is_received_with_its_keys_and_its_event() {
        let (action, until) = step("press shift+tab", "focus alpha");
        let mut lines = vec![
            r#"[1,"key",[160,42,16,"",null,2]]"#,
            r#"[3,"key",[9,15,16,"\t",null,4]]"#,
            r#"[5,"event",["gainFocus","beta"]]"#,
        ];
        let received = |lines: &[&str]| log(lines).received(0, &action, Some(&until));
        assert!(!received(&lines));
        lines.push(r#"[6,"event",["gainFocus","alpha"]]"#);
        assert!(received(&lines));
        assert!(!received(&lines[1..]));

        let (action, until) = step("type ab", "caret 2");
        let mut lines = vec![r#"[1,"event",["typedCharacter",null]]"#];
        assert!(!log(&lines).received(0, &action, Some(&until)));
        lines.push(r#"[2,"event",["typedCharacter",null]]"#);
        assert!(log(&lines).received(0, &action, Some(&until)));
    }

    #[test]
    fn speech_is_heard_to_its_end_or_cut_off() {
        let mut log = log(&[
            r#"[1,"say",[1,"one"]]"#,
            r#"[2,"cancel",null]"#,
            r#"[3,"say",[2,"two"]]"#,
            r#"[4,"tone",[440,40]]"#,
        ]);
        assert!(!log.is_silent());
        log.0.push(Entry::parse(r#"[5,"said",2]"#).expect("parses"));
        assert!(log.is_silent());
        let tone = Line::Tone { hertz: 440, ms: 40 };
        let expected = [
            Line::Cut("one".to_owned()),
            Line::Say("two".to_owned()),
            tone,
        ];
        assert_eq!(log.speech(0..4), expected);
    }

    #[test]
    fn a_key_nvda_kept_is_passed_when_it_sends_it_again() {
        let clock: Clock =
            serde_json::from_str(r#"{"origin":0,"frequency":1000000}"#).expect("a clock");
        let log = log(&[
            r#"[10,"key",[45,82,17,"",null,null]]"#,
            r#"[20,"key",[40,80,17,"",null,null]]"#,
            r#"[25,"key",[40,80,145,"",null,null]]"#,
            r#"[30,"resent",[40,17]]"#,
            r#"[31,"resent",[40,145]]"#,
        ]);
        let passed: Vec<_> = log
            .keys(0..5, clock)
            .into_iter()
            .map(|line| match line {
                WorldLine::Key(key) => (key.vk, key.passed.map(|t| t.0)),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(passed, [(45, None), (40, Some(30)), (40, Some(31))]);
    }

    #[test]
    fn a_setting_is_written_in_its_section() {
        let text = configuration(&[Setting::ReportBackgroundProgressBars(true)]);
        assert!(text.ends_with(
            "[presentation]\n[[progressBarUpdates]]\nreportBackgroundProgressBars = True\n"
        ));
    }
}
