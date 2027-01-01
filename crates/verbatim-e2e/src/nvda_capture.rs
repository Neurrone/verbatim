//! NVDA in a reference run: its pinned configuration, and the capture loaded
//! into it (`nvda/verbatimCapture.py`), which tells what NVDA says and does
//! as it happens. Everything is decided from that log ([`Log`]): when NVDA
//! has handled a step, and what it said.

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::scenario_file::{says, spoken_here};
use crate::timeline::Timeline;
use serde::Deserialize;
use verbatim_scenario::scenario::{Action, Evidence, Step};
use verbatim_scenario::speech::Line;

const PLUGIN: &str = include_str!("../nvda/verbatimCapture.py");

/// How long NVDA may take to start, and to do what was queued.
const LIMIT: Duration = Duration::from_secs(60);

/// How long it may take to exit by itself.
const EXIT: Duration = Duration::from_secs(20);

/// NVDA's image, which joins its slave's job.
pub(crate) const IMAGE: &str = "nvda.exe";

/// How long NVDA's process may take to be in its slave's job once the slave
/// starts: a bound on a hang. It joins as it is created, before it is ready,
/// which [`LIMIT`] bounds.
pub(crate) const JOIN: Duration = Duration::from_secs(30);

/// What NVDA did, as the capture tells it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Did {
    /// It started: its version.
    Ready(String),
    /// It requested speech: its number and its text.
    Say(u32, String),
    /// That speech was heard to its end.
    Said(u32),
    /// It cancelled its speech.
    Cancel,
    /// It paused its speech, or with `false` resumed it.
    Paused(bool),
    /// It played a sound.
    Sound(String),
    /// It played a tone: its hertz and milliseconds.
    Tone(u32, u32),
    /// A key reached its hook: the code, the scan code, the hook's flags, the
    /// characters, the lock's state, and when it was passed on.
    Key(u16, u16, u32, String, Option<bool>, Option<i64>),
    /// It passed on a key it had kept: the code and the flags.
    Resent(u16, u32),
    /// It executed an event: its name, and its object's for a focus.
    Event(String, Option<String>),
    /// It did everything queued before this number came, and whether it then
    /// had speech still to be heard.
    Answer(u64, bool),
}

/// The hook's flag of a key's release.
const RELEASED: u32 = 0x80;

/// Whether NVDA presses the key with one it sends on: a modifier released by
/// then, or `VK_NONE`, for modifiers that would act alone
/// (`keyboardHandler.py`, `executeScript` and `send`).
fn goes_with_a_key(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5 | 0xFF)
}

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
    fn received(&self, from: usize, step: &Step) -> bool {
        let since = &self.0[from..];
        let pressed: Vec<&str> = since
            .iter()
            .filter_map(|entry| match &entry.did {
                Did::Key(_, _, flags, characters, ..) if flags & RELEASED == 0 => {
                    Some(characters.as_str())
                }
                Did::Ready(_)
                | Did::Say(..)
                | Did::Said(_)
                | Did::Cancel
                | Did::Paused(_)
                | Did::Sound(_)
                | Did::Tone(..)
                | Did::Key(..)
                | Did::Resent(..)
                | Did::Event(..)
                | Did::Answer(..) => None,
            })
            .collect();
        let typed = pressed.concat();
        let wanted: usize = step.actions().map(Action::keys).sum();
        // Only for some objects does a typed character come from NVDA's hook;
        // for others its helper in the application sends it
        // (`keyboardHandler.internal_keyDownEvent`, `shouldUseToUnicodeEx`).
        // The keys always pass the hook.
        let input = pressed.len() >= wanted
            && step
                .actions()
                .filter_map(Action::typed)
                .all(|text| typed.contains(text));
        let event = match &step.until {
            // `eventHandler.executeEvent` runs each focus event, and its
            // object's `event_gainFocus` speaks it (`NVDAObjects/__init__.py`).
            // It empties the name of a combo box's edit field
            // (`NVDAObjects/IAccessible/__init__.py`, `_get_name`).
            // Qt's focus comes to a list with no name, which speaks its active
            // item instead (`NVDAObjects/IAccessible/qt.py`, `Container`). One
            // with no name is taken for the step's only as the last focus since
            // its last key. The capture writes an event once it is executed, so
            // the item is said before it, and after any focus before that.
            Evidence::Focus(name) => {
                let is_focus = |entry: &Entry| matches!(&entry.did, Did::Event(event, _) if event == "gainFocus");
                let is_press = |entry: &Entry| matches!(&entry.did, Did::Key(_, _, flags, ..) if flags & RELEASED == 0);
                let is_said =
                    |entry: &Entry| matches!(&entry.did, Did::Say(_, said) if says(said, name));
                let named = since.iter().filter(|entry| is_focus(entry)).any(|entry| {
                    matches!(&entry.did, Did::Event(_, Some(of)) if of == name || of.is_empty())
                });
                let item_said = since.iter().rposition(is_focus).is_some_and(|last| {
                    matches!(since[last].did, Did::Event(_, None))
                        && !since[last..].iter().any(is_press)
                        && since[..last]
                            .iter()
                            .rev()
                            .take_while(|entry| !is_focus(entry) && !is_press(entry))
                            .any(is_said)
                });
                named || item_said
            }
            // A caret key's script waits for the caret itself
            // (`editableText.py`, `_caretMovementScriptHelper`), and a
            // terminal's text is read by a thread whose speech comes later
            // (`NVDAObjects/behaviors.py`, `LiveText._monitor`), which the
            // settle time covers.
            // NVDA runs no `start body` scenario, the only kind that ends
            // `until exit`, nor one with a step `until saved`
            // (`Scenario::parse`).
            Evidence::Caret(_)
            | Evidence::LastLine(_)
            | Evidence::Saved(_)
            | Evidence::Handled
            | Evidence::Exit => true,
        };
        input && event
    }

    /// What NVDA said in `range`, each utterance cut off unless it was heard
    /// to its end, then or later.
    pub(crate) fn speech(&self, range: Range<usize>) -> Vec<Line> {
        self.0[range]
            .iter()
            .filter_map(|entry| match &entry.did {
                Did::Say(number, text) => {
                    let heard = self.0.iter().any(|other| other.did == Did::Said(*number));
                    let text = spoken_here(text);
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
                Did::Ready(_)
                | Did::Said(_)
                | Did::Cancel
                | Did::Paused(_)
                | Did::Key(..)
                | Did::Resent(..)
                | Did::Event(..)
                | Did::Answer(..) => None,
            })
            .collect()
    }

    /// Fails when NVDA took a key of the scenario's for one it was sending
    /// on itself, and so ignored it.
    ///
    /// # Errors
    ///
    /// Names the key NVDA ignored.
    pub(crate) fn check_keys(&self, range: Range<usize>) -> io::Result<()> {
        // The keys NVDA kept and has not passed on: the code and the flags.
        let mut kept: Vec<(u16, u32)> = Vec::new();
        // What NVDA has pressed and not released.
        let mut down: Vec<u16> = Vec::new();
        for entry in &self.0[range] {
            match &entry.did {
                Did::Key(vk, _, flags, _, _, None) => kept.push((*vk, *flags)),
                Did::Resent(vk, flags) => {
                    let same = kept.iter().position(|(key, key_flags)| {
                        key == vk && (key_flags ^ flags) & RELEASED == 0
                    });
                    let was_kept = same.map(|at| kept.remove(at)).is_some();
                    // NVDA releases each key it presses, and a held key was
                    // kept many times but released once.
                    let its_own = if flags & RELEASED == 0 {
                        down.push(*vk);
                        was_kept || goes_with_a_key(*vk)
                    } else {
                        let pressed = down.iter().position(|pressed| pressed == vk);
                        pressed.map(|index| down.remove(index)).is_some()
                    };
                    if !its_own {
                        return Err(io::Error::other(format!(
                            "NVDA ignored a key of the scenario's, which came while NVDA was sending on another: virtual key code {vk}. Run the command again."
                        )));
                    }
                }
                Did::Key(_, _, _, _, _, Some(_))
                | Did::Ready(_)
                | Did::Say(..)
                | Did::Said(_)
                | Did::Cancel
                | Did::Paused(_)
                | Did::Sound(_)
                | Did::Tone(..)
                | Did::Event(..)
                | Did::Answer(..) => {}
            }
        }
        Ok(())
    }
}

/// A reference run's NVDA and its capture's connection, ended when this is
/// dropped.
pub(crate) struct Nvda {
    stream: TcpStream,
    /// What it does, until its process has ended, which ends the connection.
    lines: mpsc::Receiver<io::Result<Entry>>,
    /// How long it is given to exit once its capture is told no more.
    exit_wait: Duration,
    asked: u64,
    /// What it has done.
    pub(crate) log: Log,
    /// Its version.
    pub(crate) version: String,
}

/// The path of `name` in the installed NVDA's folder.
fn installed(name: &str) -> PathBuf {
    let files = std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into());
    PathBuf::from(files).join("NVDA").join(name)
}

/// The installed NVDA's slave, which starts NVDA: it has UI access, so only
/// the shell can start it, as its slave asks it to (`nvda_slave.pyw`,
/// `launchNVDA`). The shell starts it as the slave's child, in the slave's
/// job, which the run checks as it starts NVDA.
fn slave() -> io::Result<String> {
    installed("nvda_slave.exe")
        .into_os_string()
        .into_string()
        .map_err(|path| io::Error::other(format!("{}: not valid UTF-8", path.display())))
}

/// The argument `path` is given to NVDA as.
fn argument(path: &Path) -> io::Result<String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| io::Error::other(format!("{}: not valid UTF-8", path.display())))
}

impl Nvda {
    /// Starts the installed NVDA on a new configuration in `folder`, with the
    /// settings file `settings`, its
    /// slave started by `launch` with its arguments, and waits until it has
    /// reported the focus. `launch` starts the slave in a job the run's
    /// cleanup ends ([`crate::scenario::ScenarioRun::launch_unwindowed`]),
    /// which NVDA joins as the slave's child, so an NVDA that does not
    /// start or does not exit is ended with that job, never found by its
    /// window.
    ///
    /// # Errors
    ///
    /// Returns an error when it does not start.
    pub(crate) fn start(
        folder: &Path,
        settings: &str,
        launch: impl FnOnce(&str, &[String]) -> io::Result<()>,
        timeline: Timeline,
    ) -> io::Result<Self> {
        let plugins = folder.join(r"scratchpad\globalPlugins");
        fs::create_dir_all(&plugins)?;
        fs::write(folder.join("nvda.ini"), settings)?;
        fs::write(plugins.join("verbatimCapture.py"), PLUGIN)?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        fs::write(plugins.join("port"), port.to_string())?;
        launch(
            &slave()?,
            &[
                "launchNVDA".to_owned(),
                "--config-path".to_owned(),
                argument(folder)?,
                "--log-file".to_owned(),
                argument(&folder.join("nvda.log"))?,
            ],
        )?;
        let (connected, connection) = mpsc::channel();
        thread::spawn(move || connected.send(listener.accept()));
        match connection.recv_timeout(LIMIT) {
            Ok(Ok((stream, _))) => Self::connected(stream, EXIT, timeline),
            failed => Err(io::Error::other(format!(
                "NVDA's capture did not connect within {LIMIT:?}, so NVDA is ended with its \
                 launch at the run's cleanup: {failed:?}"
            ))),
        }
    }

    /// The NVDA whose capture has connected on `stream`, once it is ready.
    pub(crate) fn connected(
        stream: TcpStream,
        exit_wait: Duration,
        timeline: Timeline,
    ) -> io::Result<Self> {
        let (read, lines) = mpsc::channel();
        let reader = stream.try_clone();
        let mut nvda = Self {
            stream,
            lines,
            exit_wait,
            asked: 0,
            log: Log::default(),
            version: String::new(),
        };
        let reader = BufReader::new(reader?);
        thread::spawn(move || {
            // A read fails only when the process has ended, as a killed one
            // does, and would fail again.
            for line in reader.lines().map_while(Result::ok) {
                let entry = Entry::parse(&line);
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
        let deadline = Instant::now() + LIMIT;
        // `core.postNvdaStartup`, once the first focus has been reported.
        nvda.version = loop {
            if let Did::Ready(version) = &nvda.next(deadline)?.did {
                break version.clone();
            }
        };
        Ok(nvda)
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
                Err(io::Error::other("NVDA's process ended"))
            }
        }
    }

    /// Takes everything it has done that has not been taken.
    pub(crate) fn take_arrived(&mut self) -> io::Result<()> {
        while self.next_within(Instant::now())? {}
        Ok(())
    }

    /// Waits until NVDA has done everything queued so far. Answers when it
    /// had, and whether it then had speech still to be heard.
    fn answer(&mut self, deadline: Instant) -> io::Result<(i64, bool)> {
        self.asked += 1;
        writeln!(self.stream, "{}", self.asked)?;
        let asked = self.asked;
        loop {
            let entry = self.next(deadline)?;
            if let Did::Answer(number, speaking) = entry.did
                && number == asked
            {
                return Ok((entry.at, speaking));
            }
        }
    }

    /// Waits until NVDA has handled `step`, which started at `from` in the
    /// log, and has then said all it says and nothing more for `quiet`.
    pub(crate) fn settle(
        &mut self,
        from: usize,
        step: Option<&Step>,
        quiet: Duration,
    ) -> io::Result<()> {
        let deadline = Instant::now() + LIMIT;
        while step.is_some_and(|step| !self.log.received(from, step)) {
            self.next(deadline)?;
        }
        self.answer(deadline)?;
        loop {
            let mut until = Instant::now() + quiet;
            while self.next_within(until.min(deadline))? {
                if self.log.0.last().is_some_and(Entry::is_speech) {
                    until = Instant::now() + quiet;
                }
            }
            // NVDA itself says whether it has more to say: it drops a focus's
            // speech that has expired without a `said` or a `cancel`
            // (`speech/manager.py`, `_doRemoveCancelledSpeechCommands`).
            let asked = self.log.0.len();
            let (_, speaking) = self.answer(deadline)?;
            if !speaking && !self.log.0[asked..].iter().any(Entry::is_speech) {
                break;
            }
        }
        Ok(())
    }

    /// Waits until NVDA has said something that holds `text` since `from` in
    /// the log.
    pub(crate) fn hear(&mut self, from: usize, text: &str) -> io::Result<()> {
        let deadline = Instant::now() + LIMIT;
        let said = |entry: &Entry| matches!(&entry.did, Did::Say(_, said) if says(said, text));
        while !self.log.0[from..].iter().any(said) {
            self.next(deadline)?;
        }
        Ok(())
    }

    /// Waits until NVDA has said anything since `from` in the log. Answers
    /// where what it does from now on starts.
    pub(crate) fn speaking(&mut self, from: usize) -> io::Result<usize> {
        self.hear(from, "")?;
        self.take_arrived()?;
        Ok(self.log.0.len())
    }

    /// Waits until NVDA has passed on a key since `from` in the log that is no
    /// modifier, by itself or by letting it through, and has run the command
    /// it sent it from.
    pub(crate) fn passed_on(&mut self, from: usize) -> io::Result<()> {
        let deadline = Instant::now() + LIMIT;
        let passed = |entry: &Entry| match &entry.did {
            Did::Resent(vk, flags) => flags & RELEASED != 0 && !goes_with_a_key(*vk),
            Did::Key(vk, _, _, _, _, Some(_)) => !goes_with_a_key(*vk),
            Did::Key(_, _, _, _, _, None)
            | Did::Ready(_)
            | Did::Say(..)
            | Did::Said(_)
            | Did::Cancel
            | Did::Paused(_)
            | Did::Sound(_)
            | Did::Tone(..)
            | Did::Event(..)
            | Did::Answer(..) => false,
        };
        while !self.log.0[from..].iter().any(passed) {
            self.next(deadline)?;
        }
        self.answer(deadline).map(drop)
    }

    /// Waits until NVDA has paused its speech, or with `paused` false resumed
    /// it, since `from` in the log. Answers as [`Self::speaking`].
    pub(crate) fn paused(&mut self, from: usize, paused: bool) -> io::Result<usize> {
        let deadline = Instant::now() + LIMIT;
        while !self.log.0[from..]
            .iter()
            .any(|entry| entry.did == Did::Paused(paused))
        {
            self.next(deadline)?;
        }
        self.take_arrived()?;
        Ok(self.log.0.len())
    }

    /// Exits NVDA, which exits when its capture is told no more, and takes
    /// what it did as it exited. One that does not, as with a message box
    /// open (`core.triggerNVDAExit`), is an error, and is ended with its
    /// launch's job at the run's cleanup.
    pub(crate) fn exit(&mut self) -> io::Result<()> {
        // It fails only when the connection has ended already.
        let _ = self.stream.shutdown(Shutdown::Write);
        let after = self.exit_wait;
        if self.has_ended(after) {
            return Ok(());
        }
        Err(io::Error::other(format!(
            "NVDA did not exit in {after:?}, so it is ended with its launch at the run's cleanup"
        )))
    }

    /// Whether its process ends within `limit`.
    fn has_ended(&mut self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                // A line that could not be taken is not the end.
                Ok(entry) => self.log.0.extend(entry),
                Err(mpsc::RecvTimeoutError::Disconnected) => return true,
                Err(mpsc::RecvTimeoutError::Timeout) => return false,
            }
        }
    }
}

impl Drop for Nvda {
    fn drop(&mut self) {
        // Asks it to exit, without waiting: the run's cleanup waits for its
        // launch's job and ends it if it still runs. It fails only when the
        // connection has ended already.
        let _ = self.stream.shutdown(Shutdown::Write);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a key cuts off depends on the voice's rate, so NVDA's
    /// reference runs and Verbatim's speak at one.
    #[test]
    fn nvdas_runs_speak_at_verbatims_rate() {
        let rates: Vec<&str> = crate::nvda_settings::SETTINGS
            .lines()
            .filter_map(|line| line.trim().strip_prefix("rate = "))
            .collect();
        let verbatims = verbatim_settings::E2E_RATE.to_string();
        assert_eq!(rates, [verbatims.as_str()]);
    }

    fn log(lines: &[&str]) -> Log {
        Log(lines
            .iter()
            .map(|line| Entry::parse(line).expect("the capture's line"))
            .collect())
    }

    fn step(action: &str, until: &str) -> Step {
        let text = format!("body\n{action}\n  until {until}");
        let scenario = verbatim_scenario::scenario::Scenario::parse("x", &text).expect("parses");
        scenario.steps[0].clone()
    }

    #[test]
    fn a_step_is_received_with_its_keys_and_its_event() {
        let tab = step("press shift+tab", "focus alpha");
        let mut lines = vec![
            r#"[1,"key",[160,42,16,"",null,2]]"#,
            r#"[3,"key",[9,15,16,"\t",null,4]]"#,
            r#"[5,"event",["gainFocus","beta"]]"#,
        ];
        assert!(!log(&lines).received(0, &tab));
        lines.push(r#"[6,"event",["gainFocus","alpha"]]"#);
        assert!(log(&lines).received(0, &tab));
        assert!(!log(&lines).received(1, &tab));

        let twice = step("press a\n  then hold b 2", "handled");
        let mut lines = vec![
            r#"[1,"key",[65,30,16,"a",null,2]]"#,
            r#"[3,"key",[66,48,16,"b",null,4]]"#,
        ];
        assert!(!log(&lines).received(0, &twice));
        lines.push(r#"[5,"key",[66,48,16,"b",null,6]]"#);
        assert!(log(&lines).received(0, &twice));

        let field = step("press alt+n", "focus File name:");
        let lines = [
            r#"[1,"key",[164,56,16,"",null,2]]"#,
            r#"[3,"key",[78,49,16,"n",null,4]]"#,
            r#"[5,"event",["gainFocus",""]]"#,
        ];
        assert!(log(&lines).received(0, &field));

        // A list with no name, whose active item is said in its place, before
        // the capture writes the focus: one before the last key does not count,
        // nor one whose own words lack the item.
        let mut lines = vec![
            r#"[1,"key",[160,42,16,"",null,2]]"#,
            r#"[3,"say",[1,"alpha not selected"]]"#,
            r#"[4,"event",["gainFocus",null]]"#,
            r#"[5,"key",[9,15,16,"\t",null,6]]"#,
        ];
        assert!(!log(&lines).received(0, &tab));
        lines.push(r#"[7,"event",["gainFocus",null]]"#);
        assert!(!log(&lines).received(0, &tab));
        lines.push(r#"[8,"say",[2,"alpha not selected"]]"#);
        assert!(!log(&lines).received(0, &tab));
        lines.push(r#"[9,"event",["gainFocus",null]]"#);
        assert!(log(&lines).received(0, &tab));
        lines.push(r#"[10,"event",["gainFocus","beta"]]"#);
        assert!(!log(&lines).received(0, &tab));

        let typing = step("type aB", "caret 2");
        let mut lines = vec![
            r#"[1,"key",[65,30,16,"a",null,2]]"#,
            r#"[3,"key",[65,30,144,"",null,4]]"#,
            r#"[5,"key",[160,42,16,"",null,6]]"#,
        ];
        assert!(!log(&lines).received(0, &typing));
        lines.push(r#"[7,"key",[66,48,16,"B",null,8]]"#);
        assert!(log(&lines).received(0, &typing));
    }

    #[test]
    fn speech_is_heard_to_its_end_or_cut_off() {
        let log = log(&[
            r#"[1,"say",[1,"one"]]"#,
            r#"[2,"cancel",null]"#,
            r#"[3,"say",[2,"two "]]"#,
            r#"[4,"tone",[440,40]]"#,
            r#"[5,"said",2]"#,
        ]);
        let tone = Line::Tone { hertz: 440, ms: 40 };
        let expected = [
            Line::Cut("one".to_owned()),
            Line::Say("two".to_owned()),
            tone,
        ];
        assert_eq!(log.speech(0..4), expected);
    }

    /// Whether the keys NVDA says it sent on are all its own, after Control
    /// was passed on and Home or Down Arrow, held for two presses, kept.
    fn are_its_own(resent: &[(u16, u32)]) -> bool {
        let mut lines: Vec<String> = [
            r#"[1,"key",[162,29,16,"",null,2]]"#,
            r#"[3,"key",[36,71,17,"",null,null]]"#,
            r#"[4,"key",[36,71,145,"",null,null]]"#,
            r#"[5,"key",[162,29,144,"",null,6]]"#,
            r#"[7,"key",[40,80,17,"",null,null]]"#,
            r#"[8,"key",[40,80,17,"",null,null]]"#,
            r#"[9,"key",[40,80,145,"",null,null]]"#,
        ]
        .map(str::to_owned)
        .to_vec();
        for (vk, flags) in resent {
            lines.push(format!(r#"[10,"resent",[{vk},{flags}]]"#));
        }
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let log = log(&lines);
        log.check_keys(0..log.0.len()).is_ok()
    }

    #[test]
    fn a_key_taken_for_nvdas_own_refuses_the_recording() {
        const UP: u32 = 0x90;
        // Control again with Home, as it was released by then.
        assert!(are_its_own(&[(162, 16), (36, 16), (36, UP), (162, UP)]));
        // A held key, each press with a release.
        assert!(are_its_own(&[(40, 16), (40, UP), (40, 16), (40, UP)]));
        assert!(are_its_own(&[(255, 16), (255, UP)]));
        // A letter, a second release, and a press that was not kept.
        assert!(!are_its_own(&[(40, 16), (65, 16)]));
        assert!(!are_its_own(&[(36, 16), (36, UP), (162, UP)]));
        assert!(!are_its_own(&[(36, 16), (36, 16)]));
    }
}
