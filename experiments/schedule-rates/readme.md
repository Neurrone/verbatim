# Schedule rates

What [the roadmap](../../docs/roadmap.md)'s dates rest on, "How the dates are estimated": the minutes a change of each size costs, measured in the session of 2026-12-06 to 2026-12-07, and the size of every open and finished item on 2026-12-28.

## The sizes of 2026-12-28

`sizes.txt` holds each piece's changes with their sizes and item numbers, and the finished items' in the same form. `python sizes.py` counts them, the pace, the items added and the dates; `--list` prints the finished items with their numbers, and `S=5` tries other minutes for a size. It reads git at one commit, so a later count changes `COMMIT`, the last day and `sizes.txt`.

The rules, for open and finished items alike:

- **Small (S), 12.5 minutes,** the middle of 5 to 20: NVDA functions of under about 30 lines and 6 branches in all; a row of the port list's generated tables, such as a setting or an event, on a mechanism that exists; for Verbatim's own, one place in the code, one document or one check. Rows that are covered or not applicable count together as one.
- **Medium (M), 15:** 30 to 150 lines or 7 to 30 branches; a new read, command or page; a measurement, a cause to find, or a capture with its scenario.
- **Large (L), 114:** more than that with most of it unbuilt; a new state across processes; a design with its review; an old feature brought back with its tests.
- **Process-level (P), 190:** a new process or a new thread that owns state.
- What is already built is left out. Items that one change builds count once, at the size of the whole, such as the quick navigation keys. An item that several changes build counts as several, such as the rules moved program by program.

What the sizes show:

- **The pace rose about 1.9 times, not 3.9.** Until 2026-12-23, 115 items in 12 days, two of them idle, were 79 hours, 6.6 a day. In the five days after, 186 items were 62 hours, 12.5 a day. By count that is 9.6 items a day against 37: the later items were smaller, a large change for each 10 items against each 3.
- **Half of the later work was in the plan's pieces,** 31 of 62 hours. The skeleton, now closed, took 21, and 10 went elsewhere: the recording fixes, the build times and other phases.
- **Added to the pieces:** 132 items of 89 hours, 67 of them on 2026-12-24 and 25, most by the designs of extensions and the web.
- **What was left out:** the 42 items that the plan of 2026-12-12 listed as done before that day.

The limits:

- One agent gave the sizes, mostly from the first lines of each item and a script's count of the NVDA lines and branches, not from reading the functions. A second sizing of 40 changes drawn at random agreed on 39, but the same agent made both, so it shows that the rules are applied evenly, not that they are right.
- No minutes were measured for these items. The rates come from one session, and only the ratio between sizes moves the dates: with S at 5 or 20 minutes browse mode still ends on 2027-02-07.

## The session of 2026-12-06 to 2026-12-07

Why the week of 2026-12-07 took one day against its plan of about four, and what each piece of that session cost in agent-minutes. Its own dates and capacity are superseded; its minutes for each size are used above.

- `estimates.md`: the old method, the session's measured costs per piece, the two causes of the error, the revised method and rates, and the dates they give.
- The scripts, in Python, read the agent transcripts of the session of 2026-12-06 to 2026-12-07. Each takes the session's transcript folder, the one holding `subagents/`, from the environment variable `SESSION`; the main transcript is that folder's name with `.jsonl`. Run them from this folder:
  - `agents.py <out.json>`: each agent's span, active minutes, idle minutes and first message;
  - `seg.py <agent id>...`: one agent's span, active minutes and waits, split by what ended each wait;
  - `pieces.py`: the per-piece table of `estimates.md`, in agent span and in active minutes, with the waits for builds, the desktop and others;
  - `gaps.py <agent id>`: one agent's waits of 5 minutes or more, with the command before each and what ended it;
  - `main.py`: the main session's span and active minutes;
  - `days.py <hours ahead of UTC>`: the hours a day with any transcript event, each day counted in that time zone, across every session's transcripts;
  - `first.py` and `msgs.py <agent id>`: the briefs and the coordinator's messages, used to match agents to pieces.

The transcripts themselves are not kept: they hold the session's whole conversation.
