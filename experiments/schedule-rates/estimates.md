# Why the week of 2026-12-07 took one day, and the revised estimates

Scripts: the ones beside this file (`pieces.py`, `seg.py`, `gaps.py`, `main.py`, `days.py`, with `agents.py`, `first.py` and `msgs.py`), as [the readme](readme.md) says. Times are UTC unless marked local (+08:00). This session ran from 14:00 UTC on 2026-12-06 to 02:00 UTC on 2026-12-07, which is 22:00 on 2026-12-06 to 10:00 on 2026-12-07 local.

## How the old estimates were derived

From the earlier plan's sizing notes and proposal, which were scratch work and are not kept:

- **Sizes.** The open items were sized S, M or L by rules over NVDA's source, and Verbatim's own items by hand. Seven process-level items were "big L": the reader roots, `Platform`, the supervisor's root, the live shells, the guardian, the extension host and the injection helper.
- **Unit and rates.** The unit was the agent-minute: each agent's span from its first to its last message (as `agents.py` here measures it), so build and test waits are inside it. On 2026-12-05 four pieces were measured: L 114 and M 15. S was estimated at 5 to 20, and big L at 342 (3 times L, unmeasured).
- **Rate.** The rate was 80 agent-minutes per wall hour, measured over 262 minutes. It was taken as 60 per lane, because builds were shared.
- **Capacity.** One lane at 60 per hour for 168 hours is 168 effort-hours a week. Only 14 percent of 2026-12-05's agent time went to checklist work, so the plan used **25 effort-hours per lane-week** (168 times 0.15).
- **The week's load.** The Windows lane's 14 to 17 is not produced by any script; the weekly loads were assembled by hand in the proposal. Reconstructed from the sizes:
  - the two big L items, `Platform` with its adapter (skeleton line 131) and the reader roots (line 54): 684;
  - transport (M after discount) and the listener walk (M): 30;
  - the five crate checks (two M and three S): 45 to 90.
  - That totals 759 to 804 agent-minutes, 12.7 to 13.4 hours. The remaining 1 to 4 hours were presumably for brief tuning, which was done in an earlier session. This is an estimate: the file does not show it.
- **The Tooling lane** had no effort load, only 5 desktop hours.

## This session's measured costs

Agents were matched to pieces by their first message, and the builder `a98bb1f7` was split at the coordinator's messages. The first figure is the old unit, the sum of the agents' spans. "Active" counts only gaps under 5 minutes between messages.

| Piece | Agents | Span, the old unit (min) | Active (min) | Of the span: build and test waits / desktop / waiting on others | Wall, UTC | Old estimate (min) |
|---|---|---|---|---|---|---|
| Kept-crate checks, five crates, with review | 2 | 64 | 38 | 26 / 0 / 0 | 14:36 to 15:36 | 45 to 90 |
| Shells steps 1 to 5: design, inventory, review | 3 | 75 | 39 | 0 / 0 / 36 | 14:37 to 15:35 | |
| Shells steps 1 to 5: build | 1 | 276 | 180 | 95 / 0 / 0 | 15:36 to 20:12 | |
| Shells: code review, fixes, landing | 2 | 138 | 36 | 12 / 13 / 77 (waiting for the desktop) | 20:12 to 22:30 | |
| **Shells, total** (landed 22:17 UTC, 06:17 local) | 6 | **489** | **255** | 107 / 13 / 113 | 14:37 to 22:30, **7.9 hours** | **714** (two big L, two M) |
| Tooling: audit, matrix file and check, requested-speech matching, with reviews | 3 | 177 | 75 | 84 / 8 / 9 | 14:37 to 17:20 | |
| Tooling: parity, markers, temp folders, disturbance experiment, slice recordings, with review | 2 | 141 | 82 | 32 / 19 / 8 | 17:20 to 19:34 | |
| **Tooling, total** | 5 | **318** | **157** | | 14:37 to 19:34 | not loaded; about 144 to 189 by the size rates (an estimate) |
| Light recorder: study, design, review | 3 | 71 | 56 | 0 / 0 / 15 | 19:04 to 20:00 | |
| Light recorder: build, recordings, experiment rerun, review, fixes | 2 | 228 | 101 | 101 / 15 / 11 | 20:01 to 23:38 | |
| Light recorder: rulings, held-step amendment, its review and measurement | 2 | 60 | 36 | 25 / 0 / 0 | 01:06 to 01:58 | |
| **Light recorder, total** | 7 | **359** | **193** | | 19:04 to 01:58 | not planned: the plan had the experiment only, sized S |
| **Provider-fact fix**: design, review, build, review, fixes, Dickson's option | 3 | **200** | 53 | 44 / 13 / 89 (84 waiting for Dickson's choice) | 22:31 to 01:43 | not planned |
| **All pieces** | 21 | **1,430** | **694** | 420 / 68 / 245 | 14:36 to 01:58 | |

- **Coordination.** The main session was active 423 minutes over its 12 hours. It is not in the old unit, which counted subagents only.
- **Waits.** Build and test waits are 29 percent of the span. The desktop split of the waits is approximate: a background command is counted as desktop when its command line names a desktop run.
- **Beyond the week.** The shells also built:
  - the readers' roots served over Core's pipes (`1066abc81`);
  - the focus slice's real-API matrix cells (`4e019dfbe`), which the plan put in the week of 2026-12-14;
  - the remote-program contract suite (`84ab98519`).
- **Per lane.**
  - The Windows lane spent 553 effort-minutes in 474 wall minutes: 70 per wall hour, or 60 without the desktop wait.
  - The Tooling lane spent 677 in 681: 60 per wall hour.
- **Share.** Of the 1,430 minutes, 871 (61 percent) went to the items the week planned, and 559 to work they raised: the light recorder, after the experiment failed, and the provider fact, which the shells' replays found. No subagent time went to audits or research outside the roadmap.
- **Pipeline hours a day,** as 10-minute buckets with any transcript event across all sessions, local days: 18.5 hours on 2026-12-04, 24.0 on 2026-12-05 and 18.7 on 2026-12-06.

## The error and its causes

The Windows week was planned at 14 to 17 effort-hours, 60 percent of a 25-hour lane-week, or about 4 days. It took 7.9 wall hours. That is about 14 times faster, and it splits into two factors.

1. **The sizes were a little high, a factor of about 1.5.**
   - The shells and checks cost 553 effort-minutes (9.2 hours), against 759 to 804 by the sizes, and they built more than their items.
   - The two big L items cost at most about 190 each: 412 minutes without the desktop wait, less 30 for the two M items, halved. This is an upper bound, since the extra work is inside it. The estimate of 342 (3 times L) was the overestimate.
   - The crate checks (64 against 45 to 90) matched their sizes.
   - In the other direction, one item sized S (the experiment) raised a redesign that cost about 3 L (the light recorder). The sizes miss rework, and it has to be carried in the capacity instead.
2. **The capacity was low, a factor of about 8. This is the error.**
   - The unit did not change meaning. Measured the same way, as agent spans, each lane ran at 60 to 70 effort-minutes per wall hour, the rate assumed.
   - The 25 hours a week came from multiplying 168 hours by the 14 percent checklist share of 2026-12-05. That was a day spent mostly on the recorder, headless NVDA, audits and research. In this session, 100 percent of the agent time went to roadmap items, 61 percent of it to the planned items.
   - Two lanes ran at once, each at the full rate, and the pipeline ran through the night. 25 a week assumed 3.6 effort-hours a day per lane. The Windows lane did 9.2 in under 8 hours.
   - The 25-hour figure also hid its own basis. The roadmap gave only "25 a week" with no unit, rates or source, so nobody could check it.

## The revised method and rates

- **Unit:** unchanged. An effort-hour is 60 agent-minutes of agent span, build and test waits included. Waits for the desktop or for Dickson are counted apart.
- **Size rates,** over the whole cycle of design, review, build and fixes:
  - S 5 to 20 and M 15, unchanged; none was measured apart this session but the checks, which matched;
  - L 114, unchanged; the provider-fact fix, 116 without Dickson's wait, agrees;
  - big L **190**, from 342; measured on two items, an upper bound.
- **Capacity per lane:**
  - 60 effort-minutes per wall hour, measured at 60 to 70;
  - the pipeline running 16 hours a day, below the 18.5 to 24 measured;
  - 60 percent of agent time on planned items, measured at 61; the rest is the rework and fixes they raise.
  - Together that is **9.6 effort-hours of planned load per lane-day, 67 a lane-week**, against 25.
- **Dates:** a row of the plan lasts as many whole days as its largest high load needs at 9.6 a day, and the next row starts the day after.
  - The Core lane's high loads set every row but the first. In that row, the Core lane starts at the live focus, after about one day of the Windows lane's work.
- **Loads:** each later row's Windows load is lowered by 2.5 hours (152 minutes) for each big L item it holds: the supervisor's root and the live shells, the guardian, the extension host, and the injection helper. The other loads are unchanged.
- **Check:** at each row's end, its actual span is measured the same way, and the dates after it are re-derived. This rests on one session of 12 hours; the 16 hours a day and the 60 percent share are the least certain figures.

| Row (old week) | Windows load, old to new | Core high load | Days at 9.6 | New dates |
|---|---|---|---|---|
| 2026-12-07 | 14 to 17, done | not started | | done 2026-12-07 |
| 2026-12-14 | 15 to 20 to 10 to 15 | 12, after the live focus | 3 | 2026-12-08 to 12-10 |
| 2026-12-21 | 15 to 22 to 13 to 20 | 36 | 4 | 2026-12-11 to 12-14 |
| 2026-12-28 | 12 to 20, unchanged | 37 | 4 | 2026-12-15 to 12-18 |
| 2027-01-04 | 17 to 25 to 15 to 23 | 45 | 5 | 2026-12-19 to 12-23 |
| 2027-01-11 | 12 to 25 to 10 to 23 | 45 | 5 | 2026-12-24 to 12-28 |
| 2027-01-18 | 10 to 20, unchanged | 35 | 4 | 2026-12-29 to 2027-01-01 |
| 2027-01-25 | 6 to 15, unchanged | 30 | 4 | 2027-01-02 to 01-05 |

The plan now ends on 2027-01-05 for all three lanes. The Windows lane's own work ends earlier in each row. The old plan ended on 2027-01-31. The critical path moves from agent capacity to Dickson's decisions and the desktop: a decision now has about 4 days between being asked and the build it blocks, against 7.

## What of the week finished, and what carries

Checked against `docs/roadmap/skeleton.md` and `git log`.

- **Windows lane.**
  - Done: the five crate checks, the transport, the `Platform` with its text adapter, the reader roots and the listener walk.
  - Carried: brief tuning, which is paused. Its load is 1 to 4, an estimate: it is the remainder of the old 14 to 17 after the sized items.
- **Tooling lane.**
  - Done:
    - the matrix's file and build check, its focus cells and the contract suite;
    - parity and the port markers;
    - the world format's version 2, with `cargo xtask worlds --convert` (`a815a7fb1`) beside the CI load check (`xtask/src/worlds.rs`), so skeleton line 103 is now ticked;
    - the light recorder;
    - the slice's recordings.
  - Carried, about 3 to 4 effort-hours by the size rates:
    - the rest of the scenario file (line 109, sized L);
    - the matrix's ARM64 run (line 116; `ci-arm64` runs no contract suite);
    - world capture's remote-program values (line 102);
    - the measure of a change (line 137);
    - the disturbance experiment's Open-dialog step, unticked: about 2.5 s slower beside the recorder.
- **Next row.** With the carried work, it is Windows 11 to 19 and Tooling 3 to 4, still under the Core-bound 3 days, so no date moves.
