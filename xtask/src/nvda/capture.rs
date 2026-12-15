//! A capture run: each step made, its keys sent only to the window in front.

use std::time::Instant;
use std::{io, thread};

use serde_json::json;
use verbatim_agent::protocol::{WindowCondition, WindowInfo};
use verbatim_control::client::Client as ControlClient;
use verbatim_control::protocol::{Frame, Request};
use verbatim_e2e::agent_client::AgentClient;
use verbatim_e2e::nvda::{POLL_INTERVAL, QuietWait, Settling};

use super::steps::{LaunchKind, Step, parse_capture_args};
use super::{ANY_IMAGE, Entry, Source, agent_for};

pub(super) fn capture(args: &[String]) -> io::Result<()> {
    let options = parse_capture_args(args)?;
    let (address, _agent) = agent_for(options.agent.as_deref())?;
    let mut agent = AgentClient::connect(address.as_str())?;
    let mut source = if options.verbatim {
        Source::verbatim()?
    } else {
        Source::nvda(&mut agent)?
    };
    let print = |step: usize, ms: Option<i64>, entry: &Entry| {
        if options.json {
            println!("{}", entry.to_json(step, ms));
        } else {
            match ms {
                Some(ms) => println!("  {ms:+} ms  {}", entry.line()),
                None => println!("  ({})", entry.line()),
            }
        }
    };
    // The window the keys go to, by its handle: the one in front when the
    // capture starts, then the one each --front brings forward or each
    // --await-front finds in front. A launch leaves none until a --front
    // or an --await-front names its window.
    let mut target = agent
        .foreground_info()?
        .foreground
        .map(|window| window.window);
    // Keys a --hold step holds down, released when the capture ends,
    // whether it ended on an error or not, so no modifier stays down; the
    // agent releases them too if the connection ends first.
    let mut held: Vec<String> = Vec::new();
    let steps = (|| -> io::Result<()> {
        for (index, step) in options.steps.iter().enumerate() {
            let sent_ms = source.now_ms();
            let notes = run_step(&mut agent, &mut target, &mut held, step)?;
            if options.json {
                println!("{}", json!({"step": index, "label": step.label()}));
            } else {
                println!("> {}", step.label());
            }
            for note in notes {
                print(index, None, &Entry::Note(note));
            }
            // A step joined to this one runs at once; the speech of both
            // is printed after the later, timed from it.
            if options.joined.contains(&(index + 1)) {
                continue;
            }
            let mut wait = QuietWait::starting_at(Instant::now(), options.quiet, options.timeout);
            loop {
                thread::sleep(POLL_INTERVAL);
                let entries = source.poll()?;
                if !entries.is_empty() {
                    wait.activity(Instant::now());
                }
                for (ms, entry) in entries {
                    print(index, Some(ms - sent_ms), &entry);
                }
                match wait.settling(Instant::now()) {
                    Settling::Waiting => {}
                    Settling::Settled => break,
                    Settling::TimedOut => {
                        let note = format!("speech did not settle within {:?}", options.timeout);
                        print(index, None, &Entry::Note(note));
                        break;
                    }
                }
            }
        }
        Ok(())
    })();
    for key in held.iter().rev() {
        if let Err(error) = agent.release_key(key) {
            eprintln!("xtask nvda: could not release {key}: {error}");
        }
    }
    steps?;
    // Keys the window has not read yet go to whichever window is in front
    // when they are read, or when it closes: a capture that ends with its
    // window behind another, or not responding, says so.
    let foreground = agent.foreground_info()?.foreground;
    in_front(target, foreground).map(drop).map_err(|why| {
        io::Error::other(format!(
            "at the end of the capture {why}; keys it was sent may not have been read, and \
             closing it would hand them to the window behind it"
        ))
    })
}

/// Does what `step` says through the agent: presses its keys, types its
/// text, launches, brings a window forward or awaits one in front, opens
/// Verbatim's menu, or holds or releases a key, recording a held key in
/// `held`; `target` is the window the keys go to, by its handle, which a
/// launch, a --front or an --await-front changes. Returns the notes the
/// step leaves in its transcript.
fn run_step(
    agent: &mut AgentClient,
    target: &mut Option<u64>,
    held: &mut Vec<String>,
    step: &Step,
) -> io::Result<Vec<String>> {
    let mut notes = Vec::new();
    match step {
        Step::Key(keys) => {
            // Each key of a comma-joined step is checked and pressed on
            // its own.
            for key in keys.split(',') {
                send_checked(agent, *target, step, key, &mut notes, |agent| {
                    agent.send_keys(&[key.to_owned()]).map(drop)
                })?;
            }
        }
        Step::Batch(keys) => {
            send_checked(agent, *target, step, &keys.join(","), &mut notes, |agent| {
                agent.send_keys(keys).map(drop)
            })?;
        }
        Step::Launch { program, args, how } => {
            match how {
                LaunchKind::Normal => {
                    agent.launch_process(program, args, None, &[], None)?;
                }
                LaunchKind::Minimized => {
                    // With its standard input a pipe the agent holds, so
                    // that a program which quits when its input closes
                    // quits when the capture's agent ends.
                    let output = std::env::temp_dir().join("verbatim-capture-stderr.txt");
                    agent.launch_minimized_with_stdin(program, args, &output.to_string_lossy())?;
                }
                LaunchKind::WithoutForeground => {
                    agent.launch_without_foreground_right(program, args)?;
                }
            }
            *target = None;
        }
        Step::WaitFile(path) => {
            if !agent.wait_for_file(path, verbatim_e2e::scenario::WINDOW_TIMEOUT)? {
                return Err(io::Error::other(format!(
                    "{path} was not written within {:?}; the remaining steps were not run",
                    verbatim_e2e::scenario::WINDOW_TIMEOUT
                )));
            }
        }
        Step::Front { image, title } => {
            let (window, already) = bring_forward(agent, image, title.as_deref())?;
            if already {
                notes.push("the window was already in front".to_owned());
            }
            *target = Some(window);
        }
        Step::AwaitFront { image, title } => {
            let window = await_front(agent, image, title)?;
            notes.push(format!(
                "the capture's window is now {:?} of {} (window {}), {}",
                window.title,
                window.image,
                window.window,
                if window.hidden {
                    "not yet shown"
                } else {
                    "shown"
                }
            ));
            *target = Some(window.window);
        }
        Step::OpenMenu => open_menu()?,
        Step::Type(text) => {
            // One character at a time, each checked just before it.
            for character in text.chars() {
                let character = character.to_string();
                send_checked(agent, *target, step, &character, &mut notes, |agent| {
                    agent.type_text(&character).map(drop)
                })?;
            }
        }
        Step::Hold(key) => {
            send_checked(agent, *target, step, key, &mut notes, |agent| {
                agent.press_key(key).map(drop)
            })?;
            held.push(key.clone());
        }
        Step::Release(key) => {
            held.retain(|held| held != key);
            agent.release_key(key)?;
        }
    }
    Ok(notes)
}

/// Brings the window of `image` titled with `title`, if given, to the
/// foreground through the agent, and returns its handle and whether it was
/// already in front, when bringing it forward did nothing; fails when there
/// is none or it does not take the foreground.
fn bring_forward(
    agent: &mut AgentClient,
    image: &str,
    title: Option<&str>,
) -> io::Result<(u64, bool)> {
    // A window named by its title is waited for until it is present, as
    // the harness waits before it brings one forward
    // (`Scenario::bring_forward`).
    if let Some(title) = title {
        agent.wait_for_window(
            WindowCondition::Present {
                title_contains: title.to_owned(),
            },
            verbatim_e2e::scenario::WINDOW_TIMEOUT,
        )?;
    }
    // The window, found by its image and title, is brought forward with
    // SetForegroundWindow, which injects no input; Windows allows it when
    // the agent injected the last input.
    let desktop = agent.foreground_info()?;
    let already = desktop.foreground.map(|front| front.window);
    let window = desktop
        .windows
        .into_iter()
        .find(|window| named(window, image, title));
    let Some(window) = window else {
        return Err(io::Error::other(format!(
            "no window of {image} titled {title:?} is open; the remaining steps were not run"
        )));
    };
    // The steps after it press keys in whatever is in front: without the
    // window, none of them may run.
    let outcome = agent.set_foreground(window.window)?;
    if !outcome.in_front() {
        // The window in front after the attempt, not before it.
        let after = match agent.foreground_info()?.foreground {
            Some(front) => format!("{:?} of {} (pid {})", front.title, front.image, front.pid),
            None => "no window".to_owned(),
        };
        return Err(io::Error::other(format!(
            "the window of {image} titled {title:?} did not take the foreground: {}; after the attempt, {after} is in front; the remaining steps were not run",
            outcome.describe()
        )));
    }
    Ok((window.window, already == Some(window.window)))
}

/// Waits for the window of `image` titled with `title` to take the
/// foreground by itself, shown or not yet shown, and returns it as it was
/// then. The wait is woken by the foreground's change, never polled, and
/// the one read of the window in front as it ends both names the window
/// and verifies it.
fn await_front(agent: &mut AgentClient, image: &str, title: &str) -> io::Result<WindowInfo> {
    let (_, desktop) = agent.wait_for_window(
        WindowCondition::Foreground {
            title_contains: title.to_owned(),
            unsaved: None,
        },
        verbatim_e2e::scenario::WINDOW_TIMEOUT,
    )?;
    desktop
        .foreground
        .filter(|window| named(window, image, Some(title)))
        .ok_or_else(|| {
            io::Error::other(format!(
                "no window of {image} titled {title:?} took the foreground within {:?}; the remaining steps were not run",
                verbatim_e2e::scenario::WINDOW_TIMEOUT
            ))
        })
}

/// Whether `window` is of the program `image` (any, for `*`) and, when a
/// title is given, has a title containing it.
fn named(window: &WindowInfo, image: &str, title: Option<&str>) -> bool {
    (image == ANY_IMAGE || window.image.eq_ignore_ascii_case(image))
        && title.is_none_or(|title| window.title.contains(title))
}

/// Sends one key or character of `step`, `what`, with `send`, just after
/// checking that the capture's window, `target` by its handle, is in front
/// and responding. When that window was not yet shown, as a dialog in
/// front before its show is, notes whether it was still not shown once the
/// key was sent: the evidence that the key came before the show.
fn send_checked(
    agent: &mut AgentClient,
    target: Option<u64>,
    step: &Step,
    what: &str,
    notes: &mut Vec<String>,
    send: impl FnOnce(&mut AgentClient) -> io::Result<()>,
) -> io::Result<()> {
    let window = require_in_front(agent, target, step)?;
    send(agent)?;
    if window.hidden {
        let after = agent.foreground_info()?.foreground;
        notes.push(hidden_note(what, window.window, after.as_ref()));
    }
    Ok(())
}

/// The note for `what`, sent while the capture's window, `target`, was in
/// front and not yet shown, given the window in front once it was sent.
fn hidden_note(what: &str, target: u64, after: Option<&WindowInfo>) -> String {
    let after = match after {
        Some(window) if window.window == target && window.hidden => "still not shown".to_owned(),
        Some(window) if window.window == target => "shown".to_owned(),
        Some(window) => format!(
            "no longer in front ({:?} of {} is)",
            window.title, window.image
        ),
        None => "no longer in front (no window is)".to_owned(),
    };
    format!(
        "{what} was sent while the capture's window was not yet shown; once sent, it was {after}"
    )
}

/// Fails, just before one key or character of `step` is sent, unless the
/// capture's window, `target` by its handle, is in front and responding
/// (`books/dev/src/how-to/nvda.md`, "Keeping keys in the capture's window");
/// the window, as it is then, otherwise.
fn require_in_front(
    agent: &mut AgentClient,
    target: Option<u64>,
    step: &Step,
) -> io::Result<WindowInfo> {
    let foreground = agent.foreground_info()?.foreground;
    in_front(target, foreground).map_err(|why| {
        io::Error::other(format!(
            "{why}; the rest of {} and the steps after it were not run",
            step.label()
        ))
    })
}

/// The window `target`, by its handle, when it is `foreground`, the window
/// in front, and responding, shown or not; why not, otherwise. A key sent
/// to any other window acts on whatever it is. A key sent to a window that
/// is not responding waits unread, and goes to whichever window is in front
/// when it is read, or when that window closes.
fn in_front(target: Option<u64>, foreground: Option<WindowInfo>) -> Result<WindowInfo, String> {
    let Some(target) = target else {
        return Err("no window was brought forward after the launch".to_owned());
    };
    match foreground {
        Some(window) if window.window == target && !window.hung => Ok(window),
        Some(window) if window.window == target => Err(format!(
            "the capture's window, {:?} of {}, is not responding",
            window.title, window.image
        )),
        Some(window) => Err(format!(
            "the window in front is {:?} of {} (window {}), not the capture's (window {target})",
            window.title, window.image, window.window
        )),
        None => Err(format!(
            "no window is in front, not the capture's (window {target})"
        )),
    }
}

/// Opens the local Verbatim's menu through its control pipe.
fn open_menu() -> io::Result<()> {
    let mut control = ControlClient::connect_pipe()?;
    match control.request(Request::OpenMenu)? {
        Frame::Error { message, .. } => Err(io::Error::other(format!(
            "Verbatim did not open its menu: {message}"
        ))),
        Frame::Reply { .. }
        | Frame::Event { .. }
        | Frame::Speech { .. }
        | Frame::SpeechStarted { .. }
        | Frame::SpeechEnded { .. }
        | Frame::OutpostEnded { .. }
        | Frame::Sound { .. }
        | Frame::SpeechPaused { .. } => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(handle: u64, pid: u32, hung: bool) -> WindowInfo {
        WindowInfo {
            window: handle,
            pid,
            title: "capture".to_owned(),
            class: "ConsoleWindowClass".to_owned(),
            image: "conhost.exe".to_owned(),
            cloaked: false,
            minimized: false,
            hung,
            no_activate: false,
            hidden: false,
            root_owner: handle,
        }
    }

    #[test]
    fn keys_go_only_to_the_capture_s_window_in_front_and_responding() {
        assert_eq!(
            in_front(Some(7), Some(window(7, 10, false))),
            Ok(window(7, 10, false))
        );
        // A window in front before its show is the capture's all the same.
        let hidden = WindowInfo {
            hidden: true,
            ..window(7, 10, false)
        };
        assert_eq!(in_front(Some(7), Some(hidden.clone())), Ok(hidden));
        // Another window of the same process is not the capture's.
        assert!(in_front(Some(7), Some(window(8, 10, false))).is_err());
        assert!(in_front(Some(7), Some(window(7, 10, true))).is_err());
        assert!(in_front(Some(7), None).is_err());
        assert!(in_front(None, Some(window(7, 10, false))).is_err());
    }

    #[test]
    fn an_awaited_window_is_named_by_its_program_and_title() {
        let dialog = WindowInfo {
            title: "Import a Theme".to_owned(),
            image: "verbatim.exe".to_owned(),
            hidden: true,
            ..window(7, 10, false)
        };
        assert!(named(&dialog, "Verbatim.exe", Some("Import")));
        assert!(named(&dialog, ANY_IMAGE, Some("Import")));
        assert!(!named(&dialog, "notepad.exe", Some("Import")));
        assert!(!named(&dialog, "verbatim.exe", Some("Export")));
    }

    #[test]
    fn a_key_sent_before_the_show_says_whether_it_came_before_it() {
        let shown = window(7, 10, false);
        let hidden = WindowInfo {
            hidden: true,
            ..window(7, 10, false)
        };
        assert_eq!(
            hidden_note("a", 7, Some(&hidden)),
            "a was sent while the capture's window was not yet shown; once sent, it was still not shown"
        );
        assert_eq!(
            hidden_note("tab", 7, Some(&shown)),
            "tab was sent while the capture's window was not yet shown; once sent, it was shown"
        );
        assert_eq!(
            hidden_note("tab", 8, Some(&shown)),
            "tab was sent while the capture's window was not yet shown; once sent, it was no longer in front (\"capture\" of conhost.exe is)"
        );
        assert_eq!(
            hidden_note("control", 7, None),
            "control was sent while the capture's window was not yet shown; once sent, it was no longer in front (no window is)"
        );
    }
}
