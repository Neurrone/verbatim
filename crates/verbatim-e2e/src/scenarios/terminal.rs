//! The setup the terminal scenarios share (`books/dev/src/reference/crates/verbatim-e2e.md`,
//! "Shared setups"), so their results depend neither on the user's
//! own terminals and settings nor on timing.
//!
//! A scenario in Windows Terminal and its twin in the console host are
//! separate code, each with its own expectations (`books/dev/src/reference/testing.md`): the
//! helpers here open a terminal and drive the shell, and every expectation
//! is the caller's.
//!
//! Each scenario opens a window of its own, titled with a marker unique to
//! the run ([`harness_marker`]), brings it forward once its shell has
//! started (the shell's process id written), waits for it to take the
//! foreground, and
//! closes it by that title at cleanup, never by class or program, so the
//! user's own terminals are never touched. Each scenario names its
//! terminal, and gets that one or fails. Windows Terminal is the harness's
//! own portable copy ([`crate::windows_terminal`]), never the installed
//! one or `wt.exe`: its settings folder is deleted, so it starts from the
//! release's defaults, and its `WindowsTerminal.exe` is started directly
//! with `-w new --size 120,30 new-tab --title <title>
//! --suppressApplicationTitle`. The process the harness launched must own
//! the window, no other Windows Terminal process may have opened a window
//! meanwhile, and the process must exit once the window closes. The
//! console host opens with `conhost.exe`, its
//! window titled from its first frame (the launch's console title, without
//! which it shows its own path until the shell sets one), owns its window,
//! and must exit, and the shell sets its size with `mode con cols=120
//! lines=30` and its title. The program that owns the window is
//! asserted; Windows reports a console window as the shell's, so for the
//! console host the window's class is, and that the shell is the launched
//! console host's child. Nothing depends on the machine's name.
//!
//! The shell is Windows PowerShell, present on both, started with
//! `-NoProfile -NoLogo -NoExit -ExecutionPolicy Bypass -File start.ps1`.
//! With Verbatim running, Windows' screen reader flag is set, and the
//! interactive host prints, as it starts, a notice that it leaves
//! `PSReadLine` out, before it runs the start script. Nothing the harness
//! waits for orders the notice after the terminal's announcement: in
//! Windows Terminal, which takes the text from its own console host some
//! time later, its window was announced before the notice, or with half of
//! it, on GitHub's runner; and the console window takes the foreground as
//! it is created, still minimized, before the script runs, so Verbatim
//! reads the terminal before the notice, and the start script's `mode
//! con` then clears it, so it is not on screen when the shell's process
//! id is written either (a read-only diagnosis of the `conhost_` runs on
//! 2026-10-11). Spoken as new output, the notice is what NVDA speaks too
//! (`docs/parity/terminals.md`, "New terminal output"). So every shell,
//! in both terminals, runs with `-NonInteractive` ([`shell_command`]),
//! which prints no notice. No scenario needs more of the interactive host
//! than its prompt, which
//! `-NoExit` keeps; the password prompt is a script's own
//! ([`super::terminal_commands`]), and the footer scripts read keys with
//! `[Console]::ReadKey`, which a shell that is not interactive still
//! allows.
//! The start script removes `PSReadLine`, so a line is neither re-rendered
//! nor given predictions, moves to the run's folder, and sets a one-word
//! prompt, `ready> `, spoken as "ready>". It writes the shell's process id
//! to a file, so cleanup can wait for the shell to exit before deleting the
//! folder it ran in. The script then waits, on the folder's change
//! notifications, for a file the scenario writes once Verbatim's
//! announcement of the focused terminal has been asserted, so the first prompt appears only after the outpost
//! has read where the terminal's text ends, and is spoken as new output,
//! which the scenario hears in full before it goes on: the evidence that
//! Verbatim follows this terminal's text. It then waits for Core to receive
//! the caret on the prompt line (an event, through a subscription of its
//! own), since the review cursor follows the caret and the console host
//! reports its caret some time after its text. The prompt also writes a file the
//! first time it runs, the evidence that the shell is waiting for input.
//! Everything a scenario runs is a small script written into that
//! folder before the window opens, so the typed command is short (such as
//! `.\flood.ps1 1`) and the output is exactly known. Commands are typed
//! with the agent's `TypeText`, and Enter is pressed with `SendKeys`.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::WindowInfo;

use crate::scenario::{Launch, Start};
use crate::scenario::{Scenario, harness_marker};
use crate::windows_terminal;

/// The prompt line as Verbatim speaks it, without its trailing space.
pub(crate) const PROMPT: &str = "ready>";

/// A terminal window the harness opened with a title of the run's own
/// ([`Scenario::launch`]).
#[derive(Debug)]
pub(crate) struct TerminalWindow {
    /// Its title.
    pub(crate) title: String,
    /// The folder, on the agent's machine, holding the files it uses.
    pub(crate) directory: String,
}

/// How long the shell is given to show its first prompt.
const READY_TIMEOUT: Duration = Duration::from_secs(30);

/// The file the prompt writes the first time it runs.
const READY_FILE: &str = "prompt-ready";

/// The file the start script waits for before the shell shows its first
/// prompt, written once Verbatim's announcement of the terminal's focus
/// has been asserted.
const GO_FILE: &str = "prompt-go";

/// The file the start script writes the shell's process id into.
const SHELL_PID_FILE: &str = "shell-pid";
/// The file a shell that titles its tab waits for before setting its title
/// ([`start_script`]).
const SETTLED_FILE: &str = "title-settled";

/// PowerShell functions a script uses to wait for a file the scenario
/// writes into the script's folder, on the folder's change notifications,
/// never polling, and to write one the scenario waits for. The watcher
/// queues its events from before the check that the file exists, so a file
/// created at any time after the watcher is made is seen:
/// `FileSystemWatcher.WaitForChanged` turns the watcher on only when it is
/// called, after that check, and missed a file created between the two.
pub(crate) const FILE_SIGNALS: &str = "function Wait-For([string]$Name) {\r\n\
\x20   $watcher = New-Object IO.FileSystemWatcher($PSScriptRoot, $Name)\r\n\
\x20   $id = [guid]::NewGuid().ToString()\r\n\
\x20   $null = Register-ObjectEvent -InputObject $watcher -EventName Created -SourceIdentifier $id\r\n\
\x20   $watcher.EnableRaisingEvents = $true\r\n\
\x20   if (-not (Test-Path -LiteralPath (Join-Path $PSScriptRoot $Name))) { $null = Wait-Event -SourceIdentifier $id }\r\n\
\x20   Unregister-Event -SourceIdentifier $id\r\n\
\x20   Get-Event -SourceIdentifier $id -ErrorAction Ignore | Remove-Event\r\n\
\x20   $watcher.Dispose()\r\n\
}\r\n\
function Mark([string]$Name) { [IO.File]::WriteAllText((Join-Path $PSScriptRoot $Name), '') }\r\n";

/// The window class only the console host registers.
const CONSOLE_WINDOW_CLASS: &str = "ConsoleWindowClass";

/// The terminal a scenario's shell runs in, for launching it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Terminal {
    /// Windows Terminal.
    WindowsTerminal,
    /// The console host, `conhost.exe`.
    ConsoleHost,
}

impl Terminal {
    /// The program that owns the terminal's window.
    fn owner(self) -> &'static str {
        match self {
            Self::WindowsTerminal => "WindowsTerminal.exe",
            Self::ConsoleHost => "conhost.exe",
        }
    }
}

/// Opens Windows Terminal running the shell, as [`open`] describes.
///
/// # Errors
///
/// As [`open`].
pub(crate) fn open_windows_terminal(
    scenario: &mut Scenario,
    name: &str,
    scripts: &[(&str, &str)],
) -> io::Result<TerminalWindow> {
    open(scenario, name, Terminal::WindowsTerminal, scripts)
}

/// Writes `scripts` (file names and contents) and the start script into a
/// folder of the run's own, opens `terminal` running the shell in it, with
/// `name` in its title (after "console-" in the console host, so the two
/// terminals' runs of a scenario never share a title or a folder), waits
/// for its window to take the foreground, and
/// asserts the program that owns it. The shell shows its first prompt once
/// [`expect_prompt_read`] lets it. The window is closed at cleanup.
///
/// # Errors
///
/// Returns an error if a file cannot be written, the terminal cannot be
/// started, its window does not take the foreground, or another program
/// owns it.
fn open(
    scenario: &mut Scenario,
    name: &str,
    terminal: Terminal,
    scripts: &[(&str, &str)],
) -> io::Result<TerminalWindow> {
    open_with(scenario, name, terminal, scripts, (None, false))
}

/// [`open`], with Windows Terminal's `settings.json` written as
/// `windows_terminal_settings` when given, instead of starting from the
/// release's defaults, and its tab titled by the shell when
/// `shell_titles` ([`open_windows_terminal_titled_by_its_shell`]).
fn open_with(
    scenario: &mut Scenario,
    name: &str,
    terminal: Terminal,
    scripts: &[(&str, &str)],
    (windows_terminal_settings, shell_titles): (Option<&[u8]>, bool),
) -> io::Result<TerminalWindow> {
    let name = match terminal {
        Terminal::WindowsTerminal => name.to_owned(),
        Terminal::ConsoleHost => format!("console-{name}"),
    };
    let title = harness_marker(&name);
    let (directory, start) = prepare_shell(scenario, &name, &title, scripts, shell_titles)?;
    let started = format!(r"{directory}\{SHELL_PID_FILE}");
    let settled = shell_titles.then(|| format!(r"{directory}\{SETTLED_FILE}"));
    let window = match terminal {
        Terminal::WindowsTerminal => {
            let (folder, executable) = windows_terminal_paths(scenario);
            // Every run starts from the release's default settings.
            let settings = format!(r"{folder}\{}", windows_terminal::SETTINGS_FOLDER);
            scenario.delete_agent_folder(&settings)?;
            if let Some(contents) = windows_terminal_settings {
                scenario.write_agent_file(&format!(r"{settings}\settings.json"), contents)?;
            }
            let others_before = other_terminal_windows(scenario, None)?;
            let mut args = new_window();
            args.extend(new_tab(&title, &start, shell_titles));
            let window = scenario.launch(
                &executable,
                &args,
                Launch {
                    ready: Some(&started),
                    settled: settled.as_deref(),
                    owns_window: true,
                    ..Launch::titled(&title)
                },
            )?;
            require_no_other_terminal_window(scenario, &others_before, window.pid)?;
            window
        }
        Terminal::ConsoleHost => {
            let args = shell_command(&start, terminal);
            scenario.launch(
                "conhost.exe",
                &args,
                Launch {
                    start: Start::Console,
                    ready: Some(&started),
                    ..Launch::titled(&title)
                },
            )?
        }
    };
    match terminal {
        Terminal::WindowsTerminal => {
            if !window.image.eq_ignore_ascii_case(terminal.owner()) {
                return Err(io::Error::other(format!(
                    "the terminal window {title:?} belongs to {}, not {}",
                    window.image,
                    terminal.owner()
                )));
            }
        }
        Terminal::ConsoleHost => {
            // Windows reports a console window as the console's first
            // client's, here the shell; the window is the console host's
            // when it has the class only the console host registers and
            // that client is the shell the launched console host started.
            let (host, children) = scenario.launched_children()?;
            if window.class != CONSOLE_WINDOW_CLASS
                || !children.iter().any(|child| child.pid == window.pid)
            {
                return Err(io::Error::other(format!(
                    "the terminal window {title:?} (class {}, reported as {} pid {}) is not the                      window of the {} the scenario launched, pid {host}, whose children are {children:?}",
                    window.class,
                    window.image,
                    window.pid,
                    terminal.owner()
                )));
            }
        }
    }
    Ok(TerminalWindow { title, directory })
}

/// Writes `scripts` and the start script for a shell whose terminal is
/// titled `title` into the run's folder named `name`, and returns the
/// folder and the start script's path.
fn prepare_shell(
    scenario: &mut Scenario,
    name: &str,
    title: &str,
    scripts: &[(&str, &str)],
    shell_titles: bool,
) -> io::Result<(String, String)> {
    let directory = scenario.harness_folder(name);
    for (file, contents) in scripts {
        scenario.write_agent_file(&format!(r"{directory}\{file}"), contents.as_bytes())?;
    }
    let ready = format!(r"{directory}\{READY_FILE}");
    let shell_pid = format!(r"{directory}\{SHELL_PID_FILE}");
    let start = format!(r"{directory}\start.ps1");
    scenario.write_agent_file(
        &start,
        start_script(title, &directory, (&ready, &shell_pid), shell_titles).as_bytes(),
    )?;
    Ok((directory, start))
}

/// The harness's Windows Terminal's arguments for a new window of the
/// test size, before its tabs.
fn new_window() -> Vec<String> {
    ["-w", "new", "--size", "120,30"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// A Windows Terminal tab titled `title` running the shell with the start
/// script `start`, keeping that title unless `shell_titles`, when the
/// shell's title changes it.
fn new_tab(title: &str, start: &str, shell_titles: bool) -> Vec<String> {
    let mut args: Vec<String> = ["new-tab", "--title", title]
        .into_iter()
        .map(str::to_owned)
        .collect();
    if !shell_titles {
        args.push("--suppressApplicationTitle".to_owned());
    }
    args.extend(shell_command(start, Terminal::WindowsTerminal));
    args
}

/// The harness's Windows Terminal's folder and executable.
fn windows_terminal_paths(scenario: &Scenario) -> (String, String) {
    let folder = format!(r"{}\{}", scenario.run_directory(), windows_terminal::FOLDER);
    let executable = format!(r"{folder}\{}", windows_terminal::EXECUTABLE);
    (folder, executable)
}

/// Fails if a Windows Terminal process other than `own` has a window that
/// was not among `before`: the harness's start was handed to another one.
fn require_no_other_terminal_window(
    scenario: &mut Scenario,
    before: &[WindowInfo],
    own: u32,
) -> io::Result<()> {
    let opened: Vec<WindowInfo> = other_terminal_windows(scenario, Some(own))?
        .into_iter()
        .filter(|after| !before.iter().any(|before| before.window == after.window))
        .collect();
    if opened.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "starting the harness's Windows Terminal (pid {own}) opened windows in another Windows Terminal process: {opened:?}"
        )))
    }
}

/// The windows of every Windows Terminal process other than `own`, the
/// harness's: compared before and after the harness's starts, they show
/// that no other Windows Terminal process was asked to open a window.
fn other_terminal_windows(
    scenario: &mut Scenario,
    own: Option<u32>,
) -> io::Result<Vec<WindowInfo>> {
    Ok(scenario
        .top_level_windows()?
        .into_iter()
        .filter(|window| {
            window
                .image
                .eq_ignore_ascii_case(Terminal::WindowsTerminal.owner())
                && Some(window.pid) != own
        })
        .collect())
}

/// The shell's command line, running the start script, in both terminals
/// not interactive (`-NonInteractive`), so it prints no notice that it
/// leaves `PSReadLine` out, which either terminal can show after it is
/// announced (the module's documentation).
fn shell_command(start: &str, terminal: Terminal) -> Vec<String> {
    let mut command: Vec<String> = vec!["powershell.exe".to_owned()];
    command.extend(
        [
            "-NonInteractive",
            "-NoProfile",
            "-NoLogo",
            "-NoExit",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            start,
        ]
        .into_iter()
        .map(str::to_owned),
    );
    if terminal == Terminal::ConsoleHost {
        command.push("-ConsoleHost".to_owned());
    }
    command
}

/// The start script: `PSReadLine` removed, the console host's size and
/// every terminal's title set, the shell's process id written to
/// `shell_pid`, the run's folder made current, and the prompt, which writes
/// `ready` the first time it runs. The prompt removes `PSReadLine` again,
/// in case the shell loaded it after the script ran. The script ends, and
/// the shell shows its first prompt, once [`GO_FILE`] exists, and a shell
/// that titles its tab (`settled`) sets its title once [`SETTLED_FILE`]
/// exists: it waits with [`FILE_SIGNALS`], in its own folder, `directory`.
fn start_script(
    title: &str,
    directory: &str,
    (ready, shell_pid): (&str, &str),
    settled: bool,
) -> String {
    // A shell that titles its tab first shows a title of its own and waits:
    // the console host's "Administrator: " prefix on an elevated runner has
    // reached the window once that title has, so the harness brings it
    // forward only after the title that follows.
    let write_title =
        |title: &str| format!("[Console]::Write([char]27 + ']0;' + {title} + [char]7)");
    let (first_title, after_pid) = if settled {
        (
            write_title(&quoted(&format!("{title} settling"))),
            format!(
                "Wait-For {}\r\n{}\r\n",
                quoted(SETTLED_FILE),
                write_title(&quoted(title))
            ),
        )
    } else {
        (write_title(&quoted(title)), String::new())
    };
    let title = quoted(title);
    let directory_text = quoted(directory);
    let go_name = quoted(GO_FILE);
    let ready = quoted(ready);
    let shell_pid = quoted(shell_pid);
    format!(
        "param([switch]$ConsoleHost)\r\n\
         {FILE_SIGNALS}\
         Remove-Module PSReadLine -ErrorAction SilentlyContinue\r\n\
         if ($ConsoleHost) {{\r\n\
         \x20   mode con cols=120 lines=30 | Out-Null\r\n\
         \x20   $Host.UI.RawUI.BufferSize = New-Object Management.Automation.Host.Size(120, 9001)\r\n\
         }}\r\n\
         $Host.UI.RawUI.WindowTitle = {title}\r\n\
         if (-not $ConsoleHost) {{ {first_title} }}\r\n\
         [IO.File]::WriteAllText({shell_pid}, \"$PID\")\r\n\
         {after_pid}\
         Set-Location -LiteralPath {directory_text}\r\n\
         function global:prompt {{\r\n\
         \x20   Remove-Module PSReadLine -ErrorAction SilentlyContinue\r\n\
         \x20   if (-not (Test-Path -LiteralPath {ready})) {{ [IO.File]::WriteAllText({ready}, '') }}\r\n\
         \x20   'ready> '\r\n\
         }}\r\n\
         Wait-For {go_name}\r\n"
    )
}

/// `text` as a PowerShell single-quoted string.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// Lets the shell in `directory`, whose window is titled `title`, write its
/// first prompt, and has cleanup wait for it to exit. The go file makes the
/// shell write it: in compare mode a step of its own, apart from the
/// window's announcement.
///
/// # Errors
///
/// Returns an error if a file cannot be written, or the shell does not write
/// its own in time.
pub(crate) fn show_first_prompt(
    scenario: &mut Scenario,
    title: &str,
    directory: &str,
) -> io::Result<()> {
    scenario.begin_action("let the shell write its first prompt", "");
    scenario.write_agent_file(&format!(r"{directory}\{GO_FILE}"), b"")?;
    scenario.wait_for_agent_file(&format!(r"{directory}\{READY_FILE}"), READY_TIMEOUT)?;
    let shell =
        scenario.wait_for_agent_file(&format!(r"{directory}\{SHELL_PID_FILE}"), READY_TIMEOUT)?;
    let shell = String::from_utf8_lossy(&shell)
        .trim()
        .parse()
        .map_err(io::Error::other)?;
    scenario.expect_exit_at_cleanup(title, shell);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_script_quotes_what_it_names() {
        let script = start_script(
            "it's",
            r"C:\run's",
            (r"C:\run's\ready", r"C:\run's\pid"),
            false,
        );
        assert!(script.contains("WindowTitle = 'it''s'"));
        assert!(script.contains(r"Set-Location -LiteralPath 'C:\run''s'"));
        assert!(script.contains(r"WriteAllText('C:\run''s\ready', '')"));
        assert!(script.contains("    'ready> '\r\n"));
        assert!(script.contains(r"WriteAllText('C:\run''s\pid', "));
        assert!(script.contains("Wait-For 'prompt-go'\r\n"));
        assert!(!script.contains("Sleep"));
    }

    #[test]
    fn every_shell_runs_not_interactive() {
        assert!(
            shell_command("start.ps1", Terminal::WindowsTerminal)
                .contains(&"-NonInteractive".to_owned())
        );
        assert!(
            shell_command("start.ps1", Terminal::ConsoleHost)
                .contains(&"-NonInteractive".to_owned())
        );
    }

    #[test]
    fn only_the_console_host_is_sized_by_the_shell() {
        assert!(
            shell_command("start.ps1", Terminal::ConsoleHost).contains(&"-ConsoleHost".to_owned())
        );
        assert!(
            !shell_command("start.ps1", Terminal::WindowsTerminal)
                .contains(&"-ConsoleHost".to_owned())
        );
    }
}
