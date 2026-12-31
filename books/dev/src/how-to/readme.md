# Tooling guide

The practical companion to `books/dev/src/explanation/architecture.md` and `docs/roadmap.md`: how
to actually drive this project day to day. Where the architecture doc
explains why something exists and the roadmap says when it lands, these
guides say which command to type. The tools are `cargo xtask` (the
standard check, measurement, traces, NVDA captures, and the end-to-end
runs), `verbatim-inspect` against a running Verbatim, and the
end-to-end suite with its test agent. Read the rule below before
running anything that launches Verbatim or injects input.

Like every doc in this repository, these avoid ASCII diagrams, box
drawings, arrow chains, and pipe tables, so they read well with a screen
reader in both rendered and source form.

## The interactive-session rule

**Nothing launched over WinRM or PowerShell Direct can drive or be read by
a screen reader.** This is the interactive-session rule, and it is the
reason `verbatim-agent` exists at all instead of the harness just using
WinRM or PowerShell Direct directly: both put the launched process in a
non-interactive session ("session 0"), which has no input desktop a screen
reader could speak through or inject input into. The agent must run in a
real signed-in session, started there by hand, by `cargo xtask e2e`, or by
a scheduled task that runs only when the user is logged on (not as SYSTEM),
which is why `verbatim-agent` itself refuses to even bind a socket at
startup — and `SessionInfo` reports the same check live — when its own
window station is not interactive.
`verbatim.exe` makes the same check and exits with a diagnosis, so a
Verbatim launched from WinRM or PowerShell Direct says why it cannot run. If
`session_info` (the E2E test, or `AgentClient::session_info` by hand) ever
reports `interactive_window_station: false`, something started the agent
outside the signed-in session; restart it there before debugging anything
downstream.

## The guides

- [Setup and builds](setup.md): the submodules, CMake and wxWidgets,
  cargo-hakari and the workspace-hack crate, which check to run, worktrees,
  and the build's disk use.
- [Driving a running Verbatim with verbatim-inspect](inspect.md): the
  control plane's subcommands and the latency line.
- [Running mockapp by hand](mockapp.md): `mockapp` against a fixture, and
  its stdin commands.
- [Measuring](measuring.md): "Measuring performance", with `cargo xtask
  trace`, and what every measurement reports.
- [The end-to-end suite](e2e.md): running scenarios here, on another
  machine and on GitHub, `cargo xtask park`, every environment variable,
  recording a video and reading a failure.
- [Try a rule without a build](rules.md): `cargo xtask reload-rules`.
- [Adding a fact or an action](adding-to-rules.md): giving the rules a word
  they lack, from whether it is allowed to the tests to run.
- [Look inside a recording](recordings.md): opening one, and its views for
  questions in SQL.
- [Code coverage](coverage.md): `cargo xtask coverage` for the unit
  tests on this machine, the CI workflow's coverage run, which
  adds the end-to-end suite, its reports, and what the end-to-end level
  can and cannot show.
- [Recording what NVDA says](nvda.md): the transcript add-on,
  and `cargo xtask nvda capture`.
- [The simulated terminal's conformance](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-term-sim/src/lib.rs),
  the crate's root docs: what the real console host and Windows Terminal
  answered, which the simulated terminal is tested against, and why no
  command records new answers until the terminal phase.
- [Debugging other processes with cdb](debugging.md): where cdb is, the
  symbol cache and filling it safely, non-invasive and invasive attach and
  what each freezes, the processes never to attach to, counting
  breakpoints, every stack, and detaching from a script.
- [Troubleshooting](troubleshooting.md): the traps, each with its rule and
  its reason.
