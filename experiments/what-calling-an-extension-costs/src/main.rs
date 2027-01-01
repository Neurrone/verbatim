//! What calling an extension costs: Core and a contained extension host over
//! Verbatim's own pipes and ports, with a Wasm guest called in between.
//!
//! With no argument it measures everything, prints a line a case and writes
//! every sample to `results.csv` beside the manifest. `--clean` only removes
//! what a killed run left: the AppContainer profile and the `run` folder.
//! `--host` and `--spin` are how it starts itself.

mod calls;
mod host;
mod launch;
mod report;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// A focus event as the design gives it to a hook: names, not numbers.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub role: String,
    pub states: Vec<String>,
    pub name: String,
    pub class: String,
    /// Each ancestor's role, name and class, the parent first.
    pub ancestors: Vec<(String, String, String)>,
}

impl Event {
    /// A tab of File Explorer's, made up but of the usual sizes.
    pub fn sample() -> Self {
        let node = |role: &str, name: &str, class: &str| (role.to_owned(), name.to_owned(), class.to_owned());
        Self {
            role: "tab".into(),
            states: ["focusable", "focused", "selectable", "selected"].map(String::from).into(),
            name: "Documents - File Explorer".into(),
            class: "Microsoft.UI.Xaml.Controls.TabViewItem".into(),
            ancestors: vec![
                node("tab control", "", "Microsoft.UI.Xaml.Controls.Primitives.TabViewListView"),
                node("pane", "", "Microsoft.UI.Content.DesktopChildSiteBridge"),
                node("title bar", "Title bar", "TITLE_BAR_SCAFFOLDING_WINDOW_CLASS"),
                node("window", "Documents - File Explorer", "CabinetWClass"),
            ],
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ToHost {
    Empty,
    Lane,
    Hook { event: Event, reads: u32 },
    Read(String),
    Costs,
}

/// Every time is the performance counter's, the same in every process.
#[derive(Debug, Serialize, Deserialize)]
pub enum FromHost {
    /// When the host's own code began, and whether its token says that it is
    /// in an AppContainer.
    Started { began: i64, contained: bool },
    /// When the lane began, had its engine, its component and its instance.
    Ready { stamps: Vec<i64> },
    /// The changed name, and how long the guest's call took.
    Answer { name: String, inside: i64 },
    Read { node: u32, property: String },
    /// Private and working set bytes with one instance and with all, and how
    /// long making each took.
    Costs { one: (u64, u64), all: (u64, u64), took: Vec<i64> },
    Failed(String),
}

pub fn ticks() -> i64 {
    let mut count = 0;
    // SAFETY: a valid place for the count.
    let _ = unsafe { QueryPerformanceCounter(&raw mut count) };
    count
}

pub fn ms(ticks: i64) -> f64 {
    let mut frequency = 1;
    // SAFETY: a valid place for the frequency.
    let _ = unsafe { QueryPerformanceFrequency(&raw mut frequency) };
    ticks as f64 * 1000.0 / frequency as f64
}

/// Keeps every processor busy at normal priority. Its job ends it; if that
/// failed, it would end by itself.
fn spin() {
    let end = ticks() + (60_000.0 / ms(1)) as i64;
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    let spinning: Vec<_> = (0..processors)
        .map(|_| std::thread::spawn(move || while ticks() < end {}))
        .collect();
    for thread in spinning {
        let _ = thread.join();
    }
}

/// Ends the program after `limit`, past every wait's own, taking the profile
/// away. Its handles to the jobs close as it ends, which ends all it started.
fn end_after(limit: Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(limit);
        launch::delete_profile();
        eprintln!("work-crossing: ended at its limit; run it with --clean once");
        std::process::exit(3);
    });
}

fn everything(folder: PathBuf, home: &Path) -> Res<()> {
    let log = std::fs::File::create(home.join("hosts.log"))?;
    let container = launch::Container::new(folder)?;
    let mut report = report::Report::default();
    let measured = calls::measure(&mut report, &container, &log);
    std::fs::write(home.join("results.csv"), &report.csv)?;
    measured
}

fn run() -> Res<()> {
    let home = Path::new(env!("CARGO_MANIFEST_DIR"));
    let folder = home.join("run");
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["--host", commands, messages, lane, compiled] => {
            // SAFETY: the two handles the launch made for this process alone.
            let (commands, messages) = unsafe {
                verbatim_process::links::inherited::inherited_pipe_handles(commands.parse()?, messages.parse()?)
            }?;
            let lane = match lane {
                "0" => host::Lane::Normal,
                "1" => host::Lane::Raised,
                "2" => host::Lane::Unboosted,
                _ => return Err("an unknown lane".into()),
            };
            host::host(commands, messages, Path::new(compiled), lane)
        }
        ["--spin"] => {
            spin();
            Ok(())
        }
        ["--clean"] => {
            launch::delete_profile();
            if folder.exists() {
                std::fs::remove_dir_all(folder)?;
            }
            Ok(())
        }
        [] => {
            end_after(Duration::from_secs(285));
            everything(folder, home)
        }
        _ => Err("the only argument to give is --clean".into()),
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("work-crossing: {error}");
        std::process::exit(1);
    }
}
