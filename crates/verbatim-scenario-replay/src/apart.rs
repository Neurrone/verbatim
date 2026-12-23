//! Several replays at once, each by a program of its own, and the limit that ends
//! one that goes on for ever.

use std::io::{self, Write as _};
use std::process::{self, Command, Output};
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// How many recordings are replayed at once.
const AT_ONCE: usize = 4;

/// Ends the process, naming the replay of `name`, its one, if it goes on past
/// `limit` from now, since Core never returns from a job that goes on for ever
/// without waiting.
#[expect(
    clippy::disallowed_methods,
    reason = "nothing but the time that passed tells a replay that never ends"
)]
#[expect(
    clippy::exit,
    reason = "the replay's own thread, which would return from main, is the one that hangs"
)]
pub fn limited(name: &str, limit: Duration) {
    let name = name.to_owned();
    thread::spawn(move || {
        thread::sleep(limit);
        // Written so as not to panic where whoever reads it has gone, which would
        // leave this process to go on for ever.
        let _ = writeln!(
            io::stdout(),
            "FAILED {name}: its replay ran past {} s: a job goes on for ever without waiting, or \
             the replay is too slow",
            limit.as_secs()
        );
        process::exit(1);
    });
}

/// How one of several replays ended.
#[derive(Debug, PartialEq, Eq)]
pub struct Ended {
    /// Whether it passed.
    pub passed: bool,
    /// All it said, to print.
    pub said: String,
}

impl Ended {
    /// The end of the replay of `name`, by a program that ran as `ran` says.
    fn of(name: &str, ran: io::Result<Output>) -> Self {
        let Output {
            status,
            stdout,
            stderr,
        } = match ran {
            Ok(ran) => ran,
            Err(error) => {
                let said = format!("FAILED {name}: its replay could not be run: {error}\n");
                return Self {
                    passed: false,
                    said,
                };
            }
        };
        let [out, errors] = [&stdout, &stderr].map(|bytes| String::from_utf8_lossy(bytes));
        let mut said = format!("{out}{errors}");
        // One that fails a check, or passes its limit, names itself; one that was
        // ended by another program may leave with the same code and say nothing.
        let named = status.code() == Some(1) && said.contains(&format!("FAILED {name}:"));
        if !status.success() && !named {
            said = format!("{said}FAILED {name}: its replay broke off: {status}\n");
        }
        Self {
            passed: status.success(),
            said,
        }
    }
}

/// Runs each of `replays`, a recording's name with the program that replays it
/// alone, [`AT_ONCE`] at a time, and tells `told` how each ended and how long it
/// took, in their order, each as soon as those before it are told.
pub fn apart(replays: Vec<(String, Command)>, mut told: impl FnMut(&str, Ended, Duration)) {
    let with_ends = replays.into_iter().map(|(name, command)| {
        let (ends, end) = mpsc::channel();
        ((command, ends), (name, end))
    });
    let (replays, ends): (Vec<_>, Vec<_>) = with_ends.unzip();
    let replays = Mutex::new(replays.into_iter());
    let next = || {
        let mut replays = replays.lock().unwrap_or_else(PoisonError::into_inner);
        replays.next()
    };
    thread::scope(|scope| {
        for _ in 0..AT_ONCE {
            scope.spawn(|| {
                while let Some((mut command, ends)) = next() {
                    let began = Instant::now();
                    // The ends are taken until each replay's is told.
                    let _ = ends.send((command.output(), began.elapsed()));
                }
            });
        }
        for (name, end) in ends {
            // Only a thread that panicked, which fails the scope, sends none.
            if let Ok((ran, took)) = end.recv() {
                told(&name, Ended::of(&name, ran), took);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::process::{Command, Stdio};
    use std::time::Duration;

    /// The variable that has [`one_of_several`] stand for the replay it names.
    const REPLAYS: &str = "VERBATIM_TEST_REPLAYS";

    /// Not a test of its own: what one of several replays does, by its name, where
    /// [`apart`](super::apart())'s test runs it.
    #[test]
    fn one_of_several() {
        let Ok(name) = std::env::var(REPLAYS) else {
            return;
        };
        match name.as_str() {
            "hangs" => {
                println!("{HANGING}");
                super::limited(&name, Duration::from_millis(50));
                // What never comes: long past the limit, and not for ever, should
                // the limit fail.
                let (_held, never) = std::sync::mpsc::channel::<()>();
                let _ = never.recv_timeout(Duration::from_secs(10));
            }
            "panics" => panic!("a defect in a replay"),
            "is ended" => std::process::exit(1),
            _ => println!("{name}: same speech"),
        }
    }

    /// What [`one_of_several`] says as it hangs.
    const HANGING: &str = "it hangs";

    /// The program that runs [`one_of_several`] as `name`.
    fn one(name: &str) -> Command {
        let mut replay = Command::new(std::env::current_exe().unwrap());
        replay.args(["--exact", "apart::tests::one_of_several", "--nocapture"]);
        replay.env(REPLAYS, name);
        replay
    }

    /// A replay that hangs ends at its limit though nothing reads what it says any
    /// more, as where the program that ran it was ended.
    #[test]
    fn a_hung_replay_whose_reader_has_gone_ends_at_its_limit() {
        let mut hung = one("hangs").stdout(Stdio::piped()).spawn().unwrap();
        let mut said = BufReader::new(hung.stdout.take().unwrap()).lines();
        assert!(said.any(|line| line.unwrap().contains(HANGING)));
        drop(said);
        assert_eq!(hung.wait().unwrap().code(), Some(1));
    }

    /// Of several replays, one that hangs past its limit, one that panics and one
    /// that another program ends each fail by name, with what they said, and the
    /// others are still told, all in the order they were asked for, though more than
    /// run at once come after.
    #[test]
    fn a_hang_or_a_panic_in_one_replay_is_named_and_the_others_are_told() {
        let names = ["hangs", "first", "panics", "is ended", "second", "third"];
        let replays = names.map(|name| (name.to_owned(), one(name)));
        let mut told = Vec::new();
        super::apart(replays.into(), |name, ended, _| {
            let said = match name {
                "hangs" => "FAILED hangs: its replay ran past",
                "panics" => "FAILED panics: its replay broke off",
                "is ended" => "FAILED is ended: its replay broke off",
                _ => "same speech",
            };
            assert!(ended.said.contains(said), "{name}: {ended:?}");
            assert_eq!(ended.passed, said == "same speech", "{name}: {ended:?}");
            if name == "panics" {
                assert!(ended.said.contains("a defect in a replay"), "{ended:?}");
            }
            told.push(name.to_owned());
        });
        assert_eq!(told, names);
        let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
        let missing = super::Ended::of("missing", Err(missing));
        assert!(!missing.passed && missing.said.contains("FAILED missing: "));
    }
}
