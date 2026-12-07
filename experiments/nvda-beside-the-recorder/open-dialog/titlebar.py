"""Prints the first read of the Open dialog and of its title bar in each world."""
import json
import sys


def text(props, name):
    plain = props.get(name, {}).get("plain")
    return plain.get("text") if isinstance(plain, dict) else None


def i4(props, name):
    plain = props.get(name, {}).get("plain")
    return plain.get("i4") if isinstance(plain, dict) else None


for path in sys.argv[1:]:
    dialogs, bars = {}, []
    for line in open(path, encoding="utf-8"):
        if not line.startswith('{"element"'):
            continue
        e = json.loads(line)["element"]
        p = e["props"]
        if text(p, "ClassName") == "#32770" and text(p, "Name") == "Open":
            dialogs.setdefault(e["id"], e)
        parent = e["raw_parent"].get("is") if isinstance(e["raw_parent"], dict) else None
        if i4(p, "ControlType") == 50037 and parent in dialogs:
            bars.append(e)
    print(path)
    for e in list(dialogs.values())[:1] + bars[:1]:
        began = e.get("began", e["t0"])
        print(f"  {e['id']} t0 {e['t0']} began {began} t1 {e['t1']}: {(e['t1'] - began) / 1000:.1f} ms,"
              f" IsOffscreen {'read' if 'IsOffscreen' in e['props'] else 'not read'}")
