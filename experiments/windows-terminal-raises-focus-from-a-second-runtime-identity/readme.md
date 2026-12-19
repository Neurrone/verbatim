# Experiments: Windows Terminal raises focus from a second runtime identity

These measurements support the application fault recorded in `docs/uia-bugs.md` under [Windows Terminal raises focus from a second runtime identity](../../docs/uia-bugs.md#windows-terminal-raises-focus-from-a-second-runtime-identity). They ran on 2026-10-17 and 2026-10-18 on Dickson's x64 machine (Windows 11, build 26200), against a running Verbatim, through the end-to-end suite; the plan that uses them is the focus veto in the roadmap's M5 entry ([roadmap](../../docs/roadmap.md), M5), which drops every second-identity focus.

Terms: the usual identity is the terminal control's runtime id that starts 42 with its window's handle; the second identity is the one that starts 14 and carries a counter. A segment is the part of the listener's log from one foreground event of a Windows Terminal window to the next: "launch" is a window's first foreground when it is its process's first window, "second" a second window's first, "return" any later foreground of a known window. An extra announcement is an accepted terminal focus in a segment beyond the first, which Verbatim speaks as a repeated "terminal".

## The fault

### Trigger

Windows Terminal starting, or opening a second window in its running process.

### Symptoms

Windows Terminal's XAML raises some focus events for its terminal from a second identity of the same control, a runtime id that starts 14 and carries a counter, instead of the usual one that starts 42 with the window's handle; `CompareElements` says the two differ, so a client announces it as a new focus, and "terminal" is said twice, or three times when the focus flips from the usual identity to the second and back. Measured with Verbatim's registration: raised in 2 of 150 launches and 19 of 150 second windows; NVDA receives it in second windows too, 6 times in 15 pairs. Locally the second identity's plain keyboard focus read almost always answers false; on GitHub's slower runner it answers true more often, and the flip is commoner there. An early second identity, raised before the terminal's island is joined to its window, has no window above it. Whether UIA delivers it at launch depends on the client's registration: a client whose focus handler is registered alone, or after its event handler group, received it at launch, and one registered in NVDA's order, the desktop root fetched first, then the focus handler, then the group on that root, did not.

### Not affected

No registration prevents the second window's second identity: its rate was the same with NVDA's whole global group ([the experiment](https://github.com/Neurrone/verbatim/blob/main/experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/readme.md), "Results").

### Workarounds that worked

- The listener registers in NVDA's order (`crates/verbatim-uia/src/subscribe.rs`), drops a focus with no window above it, and drops one whose plain keyboard focus read answers no (see "A remote operation's keyboard focus read can differ from a plain read"). A focus veto in the Windows Terminal built-in drops every focus from a `TermControl` whose runtime id starts 14, planned for [the extensions phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/extension-host.md); until then the scenarios accept up to two repeats of "terminal" as an optional utterance (`LAUNCH_REPEATS` in `crates/verbatim-e2e/src/scenarios/terminal.rs`; `books/dev/src/reference/testing.md`).

### Workarounds that didn't work

- Registering through one handler object for the focus handler and every part of the group, as NVDA does: 2 of 150 launches and 11 of 150 second windows, 2 launches announced twice.
- NVDA's whole global group on the root: none of 150 launches, but 19 of 150 second windows.
- Registering the group through a second client in the same process (received 3 times), and the client's age, NVDA's local groups, and making an element from each new window's handle as it appeared.

### NVDA

NVDA receives it in second windows and takes none: its `shouldAllowUIAFocusEvent` finds that the second identity has no keyboard focus.

### Reproduction test

No test reproduces it; mockapp has no second identity. The identity judge in its experiments folder measures it live.

### Evidence

[`experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/`](https://github.com/Neurrone/verbatim/blob/main/experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/readme.md): the identity judge and its three 150-round runs; the handler's registration order in [verbatim-uia](../../books/dev/src/reference/crates/verbatim-uia.md), "Event registrations".

## The judge

The scratch scenario `measure_terminal_identities` opens Windows Terminal and then a second window in the same process and closes both, `VERBATIM_IDENTITY_ROUNDS` times; `identity_judge.py` splits the listener's log into segments and counts, per kind, the segments with any second-identity event, the second identity's focus events received, those accepted, and the extra announcements. `VERBATIM_EXP` selects one of the listener registrations below. The judge was checked on the log of the GitHub run the design record describes, where it counts the one accepted second identity and the two extra announcements.

## Results, 150 rounds per registration

- `judge/baseline`, the listener's registration on main at the time: the second identity was raised in 2 of 150 launches and 19 of 150 second windows, with 4 and 57 focus events from it received; 1 launch accepted it and announced the terminal twice; no second window did.
- `judge/exp-one`, one handler object for the focus handler and every part of the group, as NVDA registers its one handler object: 2 of 150 launches and 11 of 150 second windows; 2 launches announced it twice.
- `judge/exp-full`, NVDA's whole global group on the root with the listener's own handlers: none of 150 launches and 19 of 150 second windows; none announced it twice.
- No return segment had a second-identity event in any run.

`suffix.py` checked what stays equal between the two identities: in all 156 focus events from a second identity in these runs and the GitHub run, a focus from the usual identity in the same process arrived within 1 second, and the usual identity's runtime id after its `[42, window]` prefix equalled the last two parts of the second identity's.

Established, on this machine: the second identity occurs with every registration tried, in about 1 in 8 to 1 in 14 second windows; at launch the counts are too few to tell the registrations apart. NVDA receives it in second windows too (6 times in 15 pairs, `books/dev/src/reference/uia-bugs.md`, "Windows Terminal raises focus from a second runtime identity").

## Files

- `identity_judge.py`: the judge (`python -I identity_judge.py <listener.log or folder of runs> [--verbose]`).
- `suffix.py`: the runtime-id comparison.
- `identity-judge-and-experiments.patch`: the scratch scenario and the two registration experiments, against 32948a4d.
- `judge/baseline/`, `judge/exp-one/`, `judge/exp-full/`: each run's judge output (`judge.txt`) and test result (`test.out`). The listener logs the judge read, about 5 MB each, and the timelines are not kept. The scratch folder in the judge's paths is redacted to `<scratch folder>`.

The GitHub runs these findings came from (Actions runs [38988118089](https://github.com/Neurrone/verbatim/actions/runs/38988118089) and [39032739474](https://github.com/Neurrone/verbatim/actions/runs/39032739474)) are not copied here: their artifacts, about 200 MB in all, expire on GitHub, and the findings this entry needs are recorded above.

## Rerunning

Apply the patch to a scratch worktree of 32948a4d, build, start `verbatim-agent` as `docs/tooling/e2e.md` says, and run `cargo test -p verbatim-e2e --test e2e -- --ignored --exact measure_terminal_identities --test-threads=1` with `VERBATIM_IDENTITY_ROUNDS=150` and, for an experiment, `VERBATIM_EXP` set to `one` or `full`; then run the judge on the kept listener log. It takes over the desktop for about 11 minutes per 150 rounds.
