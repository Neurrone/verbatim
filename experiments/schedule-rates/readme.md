# Schedule rates

The measurements behind [the roadmap](../../docs/roadmap.md), "How loads and dates are estimated": why the week of 2026-12-07 took one day against its plan of about four, what each piece of that session cost in agent-minutes, and the rates and capacity the plan's dates are now derived from (2026-12-07).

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
