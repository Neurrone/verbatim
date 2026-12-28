"""Counts the roadmap's items by size: open ones in the plan's order, finished ones by period, and items added.

python experiments/schedule-rates/sizes.py [--list] [S=5]: git at COMMIT and sizes.txt give the counts and the dates;
--list prints the finished items with their numbers, and S=5 tries other minutes for a size.
"""
import collections, datetime, functools, math, os, re, subprocess, sys

COMMIT = '445d22d03'
MINUTES = {'S': 12.5, 'M': 15, 'L': 114, 'P': 190}
PIECES = ('speech-reducer gui events-objects text focus keys extension-host review synthesizers windows-builtins '
          'terminals resilience own-windows ia2-helper browse').split()
HERE = os.path.dirname(os.path.abspath(__file__))
# Ticked in the plan before 2026-12-12, or citing only commits made before it.
EARLIER = {3, 4, 15, 16, 17, 22, 25, 27, 32, 40, 41, 43, 45, 46, 47, 60, 90, 112, 121, 138, 139, 145, 152, 160, 162,
           163, 164, 166, 168, 183, 29, 30, 35, 38, 39, 56, 57, 58, 59, 143, 182, 189}


def git(*args):
    return subprocess.run(['git', '-C', HERE, *args], capture_output=True, text=True, encoding='utf-8').stdout


def parse(text):
    """Each checkbox as (ticked, section, text), its indented lines joined."""
    out, section, item = [], '', None
    for line in text.splitlines():
        m = re.match(r'( *)- \[([ xX])\] (.*)', line)
        if line.startswith('#'):
            section, item = line.strip('# '), None
        elif m:
            item = [m[2] != ' ', section, m[3], len(m[1])]
            out.append(item)
        elif item and line.strip() and len(line) - len(line.lstrip()) > item[3]:
            item[2] += ' | ' + line.strip()
        elif line.strip():
            item = None
    return [tuple(i[:3]) for i in out]


def key(text):
    return re.sub(r'\W+', ' ', re.sub(r'\[([^\]]*)\]\([^)]*\)', r'\1', text)).lower().strip()[:45]


@functools.lru_cache(None)
def words(text):
    return frozenset(re.findall(r'[a-z_]{4,}', text.lower()))


def same_as(text, others):
    """The key among others whose text shares over 0.4 of its words, for an item that was reworded or moved."""
    def share(k):
        return len(words(text) & words(others[k])) / max(1, len(words(text) | words(others[k])))
    best = max(others, key=share, default=None)
    return best if best and share(best) > .4 else None


def history():
    """Finished items as {key: (day, file, section, text)}, and items added to the pieces as [(day, file, key)]."""
    names = git('log', COMMIT, '--format=', '--name-only', '--since=2026-12-11', '--', ':/docs/roadmap').split()
    files = sorted({n for n in names if n.endswith('.md')})
    before, done, added = None, {}, []
    for n in range(18):
        day = str(datetime.date(2026, 12, 11) + datetime.timedelta(n))
        commit = git('rev-list', '-1', f'--before={day}T23:59:59', COMMIT).strip()
        now = {}
        for f in files:
            for ticked, section, text in parse(git('show', f'{commit}:{f}')):
                now[key(text)] = (ticked, os.path.basename(f)[:-3], section, text)
        if before is not None:
            lost = {k: v[3] for k, v in before.items() if k not in now}
            for k, (ticked, f, section, text) in now.items():
                if k in before and (before[k][0] or not ticked):
                    continue
                old = k if k in before else same_as(text, lost)
                if ticked and not (old and before[old][0]):
                    done.setdefault(k, (day, f, section, text))
                if not old and f in PIECES and n > 1:
                    added.append((day, f, k))
        before = now
    return done, added


def groups():
    """sizes.txt as {piece: [(size, changes, item numbers)]}."""
    out = collections.defaultdict(list)
    for line in open(os.path.join(HERE, 'sizes.txt'), encoding='utf-8'):
        if line.startswith('#'):
            continue
        piece, rest = line.split(':')
        for part in rest.split(';'):
            size, *spans = part.split()
            size, _, times = size.partition('*')
            items = [i for s in spans for i in range(int(s.split('-')[0]), int(s.split('-')[-1]) + 1)]
            out[piece].append((size, int(times or 1), items))
    for piece, found in out.items():
        items = [i for g in found for i in g[2]]
        assert sorted(items) == list(range(1, len(items) + 1)), (piece, 'an item is missing or twice')
    return out


def show(name, items, sizes):
    minutes = sum(sizes[s] * MINUTES[s] for s in MINUTES)
    counts = ' '.join(f'{s} {sizes[s]:g}' for s in MINUTES)
    print(f'{name}: {items} items, {counts}, {minutes / 60:.1f} hours')


def main():
    sys.stdout.reconfigure(encoding='utf-8')
    for pair in sys.argv[1:]:
        if '=' in pair:
            MINUTES[pair[0]] = float(pair[2:])
    done, added = history()
    order = sorted(done.items(), key=lambda e: (e[1][1] != 'skeleton', e[1][1], e[1][2], e[0]))
    if '--list' in sys.argv:
        for n, (_, (_, f, section, text)) in enumerate(order, 1):
            print(f'{n}. {f}, {section}: {text}')
        return
    sized, minutes, total, count, load = groups(), {}, collections.Counter(), 0, {}
    for piece in PIECES:
        items = [i for i in parse(git('show', f'{COMMIT}:docs/roadmap/{piece}.md')) if not i[0]]
        sizes = collections.Counter()
        for size, times, numbers in sized[piece]:
            sizes[size] += times
            for n in numbers:
                minutes[key(items[n - 1][2])] = times * MINUTES[size] / len(numbers)
        assert len(items) == sum(len(g[2]) for g in sized[piece]), (piece, len(items))
        show(piece, len(items), sizes)
        load[piece] = sum(sizes[s] * MINUTES[s] for s in MINUTES) / 60
        total += sizes
        count += len(items)
    show('all open', count, total)
    periods = collections.defaultdict(collections.Counter)
    for size, times, numbers in sized['finished']:
        for n in numbers:
            k, (day, f, _, _) = order[n - 1]
            minutes[k] = times * MINUTES[size] / len(numbers)
            if n in EARLIER:
                continue
            where = 'the pieces' if f in PIECES else f if f in ('skeleton', 'recording-fixes', 'compile-times') else 'other'
            for name in (day, 'until 12-23' if day <= '2026-12-23' else 'after 12-23'):
                for w in (where, 'all'):
                    periods[name, w][size] += times / len(numbers)
                    periods[name, w]['items'] += 1
    assert len(order) == sum(len(g[2]) for g in sized['finished'])
    for (name, where), sizes in sorted(periods.items()):
        if where == 'all' or 'until' in name or 'after' in name:
            show(f'finished {name}, {where}', sizes['items'], {s: round(sizes[s], 1) for s in MINUTES})
    found = collections.Counter()
    for day, _, k in added:
        found[day] += minutes.get(k, 0) / 60
    for day in sorted(found):
        print(f'added {day}: {sum(d == day for d, _, _ in added)} items, {found[day]:.1f} hours')

    def hours(name, where='all'):
        return sum(periods[name, where][s] * MINUTES[s] for s in MINUTES) / 60
    # Of the later pace, what went to the pieces and the skeleton; of the whole 17 days, the same.
    planned = {n: hours(n, 'the pieces') + hours(n, 'skeleton') for n in ('until 12-23', 'after 12-23')}
    likely, slow = planned['after 12-23'] / 5, sum(planned.values()) / 17
    # Added outside the two days of the extension and web designs, for each hour finished outside them.
    studies = ('2026-12-24', '2026-12-25')
    growth = (sum(h for d, h in found.items() if d not in studies)
              / sum(hours(d) for d in {v[0] for v in done.values()} if d not in studies))
    print(f'hours a day: likely {likely:.1f}, slow {slow:.1f}; found on the way {growth:.2f} for each hour')
    reached = 0
    for piece in PIECES:
        reached += load[piece] / (1 - growth)
        ends = [datetime.date(2026, 12, 28) + datetime.timedelta(math.ceil(reached / pace)) for pace in (likely, slow)]
        print(piece, f'{load[piece]:.0f} hours', *ends)


if __name__ == '__main__':
    main()
