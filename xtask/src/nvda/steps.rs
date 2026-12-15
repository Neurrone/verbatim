//! A capture's steps, read from the command line.

use std::collections::BTreeSet;
use std::io;
use std::time::Duration;

/// How a [`Step::Launch`] starts its program, as the end-to-end harness
/// starts one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LaunchKind {
    /// As a program starts, the agent's right to the foreground passed on
    /// (`AgentClient::launch_process`).
    Normal,
    /// As the harness launches a terminal (`AgentClient::launch_minimized`):
    /// its first window minimized and inactive, the agent's right to the
    /// foreground not withheld.
    Minimized,
    /// As the harness opens a File Explorer folder
    /// (`AgentClient::launch_without_foreground_right`): its window opens
    /// as the program opens it, the agent's right to the foreground
    /// withheld, for a `--front` to bring it forward.
    WithoutForeground,
}

/// One thing `capture` does, in the order given, before waiting for NVDA's
/// speech to settle and printing it.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Press a key combination through the agent, or several joined by
    /// commas, each checked and pressed on its own, so `numpad8,numpad8`
    /// is a double press.
    Key(String),
    /// Press several keys in one injection, the window checked once
    /// before it, for a race only keys sent together make.
    Batch(Vec<String>),
    /// Start a program through the agent, in its session, as `how` says.
    Launch {
        program: String,
        args: Vec<String>,
        how: LaunchKind,
    },
    /// Wait, through the agent, for a file to exist, as the harness waits
    /// for a shell to write its process id before bringing its window
    /// forward.
    WaitFile(String),
    /// Bring a window of an image, optionally with a title containing some
    /// text, to the foreground through the agent.
    Front {
        image: String,
        title: Option<String>,
    },
    /// Wait for a window of an image, with a title containing some text, to
    /// take the foreground by itself, shown or not yet shown, bringing
    /// nothing forward, and make it the window the keys go to: a dialog in
    /// front before its show, which no `Front` can name.
    AwaitFront { image: String, title: String },
    /// Open the menu of the Verbatim running on this machine through its
    /// control pipe, as a click on its tray icon does, so that no key NVDA
    /// also uses is pressed.
    OpenMenu,
    /// Type text through the agent, each character mapped with the
    /// foreground window's keyboard layout.
    Type(String),
    /// Press one key, such as `control`, down through the agent and keep it
    /// down, so the keys of the steps after it are pressed with it.
    Hold(String),
    /// Release a key a `Hold` step pressed.
    Release(String),
}

impl Step {
    pub(super) fn label(&self) -> String {
        match self {
            Self::Key(key) => key.clone(),
            Self::Batch(keys) => format!("batch {}", keys.join(",")),
            Self::OpenMenu => "open Verbatim's menu".to_owned(),
            Self::Type(text) => format!("type {text:?}"),
            Self::Hold(key) => format!("hold {key}"),
            Self::Release(key) => format!("release {key}"),
            Self::Launch { program, args, how } => format!(
                "launch{} {program} {}",
                match how {
                    LaunchKind::Normal => "",
                    LaunchKind::Minimized => " minimized",
                    LaunchKind::WithoutForeground => " without the foreground right",
                },
                args.join(" ")
            ),
            Self::WaitFile(path) => format!("wait for {path}"),
            Self::Front { image, title } => match title {
                Some(title) => format!("front {image} \"{title}\""),
                None => format!("front {image}"),
            },
            Self::AwaitFront { image, title } => format!("await front {image} \"{title}\""),
        }
    }
}

pub(super) struct CaptureOptions {
    /// The agent to run through, or none for one the command starts.
    pub(super) agent: Option<String>,
    /// Record the local Verbatim's speech rather than NVDA's.
    pub(super) verbatim: bool,
    /// Print one JSON object per step and per entry, rather than lines for
    /// reading.
    pub(super) json: bool,
    pub(super) quiet: Duration,
    pub(super) timeout: Duration,
    pub(super) steps: Vec<Step>,
    /// The indices of the steps a `--then` joins to the step before: run
    /// at once after it, with no wait for speech to settle between them.
    pub(super) joined: BTreeSet<usize>,
}

/// A window named as `<image>[=<title>]`.
fn image_and_title(target: &str) -> (String, Option<String>) {
    match target.split_once('=') {
        Some((image, title)) => (image.to_owned(), Some(title.to_owned())),
        None => (target.to_owned(), None),
    }
}

pub(super) fn parse_capture_args(args: &[String]) -> io::Result<CaptureOptions> {
    let mut options = CaptureOptions {
        agent: None,
        verbatim: false,
        json: false,
        quiet: Duration::from_secs(1),
        timeout: Duration::from_secs(10),
        steps: Vec::new(),
        joined: BTreeSet::new(),
    };
    // A `--then` waiting for the step it joins.
    let mut then = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let steps_before = options.steps.len();
        let mut value = || {
            args.next()
                .ok_or_else(|| io::Error::other(format!("{arg} needs a value")))
        };
        let millis = |text: &String| {
            text.parse::<u64>()
                .map(Duration::from_millis)
                .map_err(|_| io::Error::other(format!("not a number of milliseconds: {text}")))
        };
        match arg.as_str() {
            "--agent" => options.agent = Some(value()?.clone()),
            "--verbatim" => options.verbatim = true,
            "--json" => options.json = true,
            "--quiet-ms" => options.quiet = millis(value()?)?,
            "--timeout-ms" => options.timeout = millis(value()?)?,
            "--launch" => options.steps.push(Step::Launch {
                program: value()?.clone(),
                args: Vec::new(),
                how: LaunchKind::Normal,
            }),
            "--launch-minimized" => options.steps.push(Step::Launch {
                program: value()?.clone(),
                args: Vec::new(),
                how: LaunchKind::Minimized,
            }),
            "--launch-without-foreground" => options.steps.push(Step::Launch {
                program: value()?.clone(),
                args: Vec::new(),
                how: LaunchKind::WithoutForeground,
            }),
            "--wait-file" => options.steps.push(Step::WaitFile(value()?.clone())),
            "--arg" => {
                let arg = value()?.clone();
                match options.steps.last_mut() {
                    Some(Step::Launch { args, .. }) => args.push(arg),
                    _ => {
                        return Err(io::Error::other(
                            "--arg must follow --launch, --launch-minimized, or --launch-without-foreground",
                        ));
                    }
                }
            }
            "--batch" => options.steps.push(Step::Batch(
                value()?.split(',').map(str::to_owned).collect(),
            )),
            "--open-menu" => options.steps.push(Step::OpenMenu),

            "--type" => options.steps.push(Step::Type(value()?.clone())),
            "--hold" => options.steps.push(Step::Hold(value()?.clone())),
            "--release" => options.steps.push(Step::Release(value()?.clone())),
            "--front" => {
                let (image, title) = image_and_title(value()?);
                options.steps.push(Step::Front { image, title });
            }
            "--await-front" => {
                let target = value()?;
                let (image, Some(title)) = image_and_title(target) else {
                    return Err(io::Error::other(format!(
                        "--await-front needs <image>=<title>, not {target}: any window \
                         already in front would match a title left out"
                    )));
                };
                options.steps.push(Step::AwaitFront { image, title });
            }
            "--then" => {
                if options.steps.is_empty() || then {
                    return Err(io::Error::other("--then must come between two steps"));
                }
                then = true;
            }
            key => options.steps.push(Step::Key(key.to_owned())),
        }
        if then && options.steps.len() > steps_before {
            options.joined.insert(steps_before);
            then = false;
        }
    }
    if then {
        return Err(io::Error::other("--then must come between two steps"));
    }
    if options.steps.is_empty() {
        return Err(io::Error::other(
            "capture needs at least one key, launch, or front",
        ));
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn then_joins_the_next_step_to_the_one_before() {
        let args = [
            "enter",
            "--then",
            "--await-front",
            "verbatim.exe=Import a Theme",
            "--then",
            "a",
            "escape",
        ]
        .map(str::to_owned);
        let options = parse_capture_args(&args).unwrap();
        assert_eq!(
            options.steps,
            [
                Step::Key("enter".to_owned()),
                Step::AwaitFront {
                    image: "verbatim.exe".to_owned(),
                    title: "Import a Theme".to_owned(),
                },
                Step::Key("a".to_owned()),
                Step::Key("escape".to_owned()),
            ]
        );
        assert_eq!(options.joined, BTreeSet::from([1, 2]));
    }

    #[test]
    fn then_and_await_front_refuse_what_cannot_be_joined_or_named() {
        for args in [
            &["--then", "a"][..],
            &["a", "--then"],
            &["a", "--then", "--then", "b"],
            &["--await-front", "verbatim.exe"],
        ] {
            let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
            assert!(parse_capture_args(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn json_is_an_option_anywhere_among_the_steps() {
        let args = ["tab", "--json", "--type", "hi"].map(str::to_owned);
        let options = parse_capture_args(&args).unwrap();
        assert!(options.json);
        assert_eq!(
            options.steps,
            [Step::Key("tab".to_owned()), Step::Type("hi".to_owned())]
        );
    }

    #[test]
    fn a_key_is_held_across_the_steps_between_hold_and_release() {
        let args = ["--hold", "control", "shift+tab", "--release", "control"].map(str::to_owned);
        let options = parse_capture_args(&args).unwrap();
        assert_eq!(
            options.steps,
            [
                Step::Hold("control".to_owned()),
                Step::Key("shift+tab".to_owned()),
                Step::Release("control".to_owned()),
            ]
        );
    }

    #[test]
    fn a_batch_is_one_step() {
        let args = ["--batch", "f6,end", "tab"].map(str::to_owned);
        assert_eq!(
            parse_capture_args(&args).unwrap().steps,
            [
                Step::Batch(vec!["f6".to_owned(), "end".to_owned()]),
                Step::Key("tab".to_owned()),
            ]
        );
    }

    #[test]
    fn a_minimized_launch_takes_its_args_and_a_file_is_waited_for() {
        let args = [
            "--launch-minimized",
            "wt.exe",
            "--arg",
            "-w",
            "--wait-file",
            r"C:\run\pid",
        ]
        .map(str::to_owned);
        let options = parse_capture_args(&args).unwrap();
        assert_eq!(
            options.steps,
            [
                Step::Launch {
                    program: "wt.exe".to_owned(),
                    args: vec!["-w".to_owned()],
                    how: LaunchKind::Minimized,
                },
                Step::WaitFile(r"C:\run\pid".to_owned()),
            ]
        );
    }
}
