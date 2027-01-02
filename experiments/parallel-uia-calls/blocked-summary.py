"""One line per wait of a `cargo xtask trace waits --blocked` report.

blocked-summary.py <report> <image> <pid> <from> <to>

Prints, for each wait of the process's threads that overlaps the window
(trace times, such as 08:10:25.0), its start, thread, length, what woke it,
and the UIA, oleacc, user32 and mockapp frames of the stack it waited on (W)
and of the stack that readied it (R), innermost first. A wait that an end of
the trace cuts has no stacks: one still blocked or ready as it ended, and one
that began before it, whose start and length are not known. A thread with no
switch in the trace is printed too, and first what the trace lost.

A line that is none the report prints is an error.
"""

import re
import sys

KEYS = re.compile(
    r"RealCrossProcess_\w+|GetComboBoxInfoTimeout|DoNonClientNavigation|AccessibleObjectFromWindowTimeout"
    r"|SendMessageTimeoutW|RequestResponseCoordinator::WaitForResponse|ChannelBasedClientConnection::WaitForResponse"
    r"|FindingVisitor::\w+|HwndProxy::\w+|MsaaNonClientProxyRoot::\w+|ElementFinder::Find|CAutomationElement::\w+"
    r"|OverlappedIOManager::\w+|ChannelBasedServerConnection::\w+|ComInvoker::CallTarget|MTAThreadWaitForCall"
    r"|ProcessIncomingBatchedMessages|ReleaseCollection::\w+|mockapp::window::\w+|GetMessageW|DispatchMessageWorker"
    r"|WriteFile|ReadFile"
)

CLOCK = r"\d\d:\d\d:\d\d\.\d+"
# A process's image and id, and a thread's id and name.
THREAD = re.compile(r'(?P<image>.+?) (?P<pid>\d+) thread (?P<tid>\d+) "(?:[^"\\]|\\.)*"(?P<did>:? .*)')
# What a thread did, by the words after its name.
DID = [
    re.compile(pattern)
    for pattern in (
        rf" blocked (?P<ms>\d+(?:\.\d+)?) ms, from (?P<start>{CLOCK}) to (?P<end>{CLOCK}), (?P<what>woken by .*)",
        rf" (?P<what>blocked since before the trace began), with no known start, to (?P<end>{CLOCK}), (?P<waker>woken by .*)",
        rf": (?P<what>still blocked as the trace ended|ready and not run as the trace ended),"
        rf" for (?P<ms>\d+(?:\.\d+)?) ms by then, from (?P<start>{CLOCK})",
        rf": (?P<what>ready and not run since before the trace began), with no known start, to (?P<end>{CLOCK})",
        r": (?P<what>no switch in the trace(?:, in which it started)?)(?:: .*)?",
    )
]
LOST = re.compile(r"the trace lost \d+ events and \d+ buffers: .*")
SPAN = re.compile(rf"the trace's switches are from {CLOCK} to {CLOCK}|the trace holds no switch and no readying")
STACK = re.compile(r"  where it (waited|was readied)(?:, in .+ \d+:|: no stack recorded)")


def frames(lines):
    seen = []
    for line in lines:
        key = KEYS.search(line)
        if key and key.group(0) not in seen:
            seen.append(key.group(0))
    return " < ".join(seen)


def read(lines):
    """What the trace lost, and each thread's entry: the image, process and thread
    ids, the parts of what it did, and its two stacks, none where it has none."""
    lost, entries, stacks, section = [], [], None, None
    for number, line in enumerate(lines, 1):
        if not line:
            continue
        if section is not None and line.startswith("    "):
            section.append(line.strip())
            continue
        stack = STACK.fullmatch(line)
        if stacks is not None and stack:
            section = stacks.setdefault(stack.group(1), [])
            continue
        section = stacks = None
        if LOST.fullmatch(line):
            lost.append(line)
            continue
        if SPAN.fullmatch(line):
            continue
        thread = THREAD.fullmatch(line)
        did = thread and next(filter(None, (kind.fullmatch(thread["did"]) for kind in DID)), None)
        if not did:
            sys.exit(f"line {number} is none that `trace waits --blocked` prints: {line}")
        parts = did.groupdict()
        if "woken by" in thread["did"]:
            stacks = {}
        entries.append((thread["image"], thread["pid"], thread["tid"], parts, stacks))
    return lost, entries


def main():
    report, image, pid, start, end = sys.argv[1:6]
    with open(report, encoding="utf-8-sig") as file:
        lost, entries = read(file.read().split("\n"))
    out = []
    for its_image, its_pid, tid, parts, stacks in entries:
        began, ended = parts.get("start"), parts.get("end")
        if (its_image, its_pid) != (image, pid) or (ended and ended < start) or (began and began > end):
            continue
        what = parts["what"]
        if ended and not began:
            what += f" to {ended}"
        if "waker" in parts:
            what += f", {parts['waker']}"
        if stacks is not None:
            what = f"{what[:100]} | W: {frames(stacks.get('waited', []))} | R: {frames(stacks.get('was readied', []))}"
        length = f"{parts['ms']:>9} ms" if "ms" in parts else "length not known"
        # What has no known start comes first.
        out.append((began or "", f"{began or 'start not known'} th{tid} {length} {what}"))
    print("\n".join(lost + [line for _, line in sorted(out)]))


main()
