# flings.py <what the reader wrote> [<the test's log>]: a line for each fling near the log's end: how far the end stood before the finger
# came, how far past it the log was pulled, how long it moved once the finger had gone, and what the bar, the list's inset and HeldFoot's
# margin did, in seconds from the first move. The marks were fixed before the first figure:
#   LOST    starts at the log's end, is pulled past it, and rests in under 0.1 s once the finger has gone
#   STAYED  starts at the log's end with the bar folded, is pulled past it, and leaves the bar folded
import re, sys
from datetime import datetime, timezone

NEAR, END, AT_ONCE, CALM = 1500, 1, 0.1, 0.3


def read(text):
    moves, notes = [], []
    for line in text.splitlines():
        part = line.split()
        if len(part) not in (4, 7): continue
        time = datetime.fromisoformat(part[0].replace('Z', '+00:00')).timestamp()
        if part[1] == 'NOTE': notes.append((time, part[2], float(part[3])))
        elif len(part) == 7: moves.append((time, float(part[1]), float(part[3]), part[4], float(part[6])))
    return moves, notes


def flings(text):
    moves, notes = read(text)
    found, before = [], None
    for now in moves:
        time, left, inset, kind, offset = now
        if before and kind == 'T' and before[3] != 'T':
            found.append(dict(at=time, start=before[1], caught=before[3] == 'C', past=left, off=None, end=time, rest=left, insets=[(time, before[2])]))
        if found:
            fling = found[-1]
            if fling['off'] is None and kind != 'T': fling['off'] = time
            if offset != before[4]: fling['end'] = time
            if inset != fling['insets'][-1][1]: fling['insets'].append((time, inset))
            fling['past'] = min(fling['past'], left); fling['rest'] = left
        before = now

    bars = [(time, value) for time, word, value in notes if word == 'bar']
    open_bar = max((value for _, value in bars), default=0)
    def folded(time): return next((value for at, value in reversed(bars) if at <= time), open_bar) < open_bar - 20
    for fling, after in zip(found, found[1:] + [None]):
        until = after['at'] - CALM if after else float('inf')
        fling['notes'] = [note for note in notes if fling['at'] - CALM <= note[0] < until]
        fling['folded'] = folded(fling['at'] - CALM), folded(until)
        bounces = abs(fling['start']) <= END and not fling['caught'] and fling['past'] < -END and fling['off'] is not None
        fling['bounces'] = bounces
        fling['lost'] = bounces and fling['end'] - fling['off'] < AT_ONCE
        fling['stayed'] = bounces and all(fling['folded'])
    return found


def told(fling):
    clock = datetime.fromtimestamp(fling['at'], timezone.utc).strftime('%H:%M:%S.%f')[:-3]
    state = ' > '.join('folded' if folded else 'open' for folded in fling['folded'])
    coast = 'finger never left' if fling['off'] is None else f"finger off +{fling['off'] - fling['at']:.2f}, rests {max(0, fling['end'] - fling['off']):.2f} s later"
    insets = ' '.join([f"{fling['insets'][0][1]:.0f}"] + [f"{inset:.0f}@{time - fling['at']:+.2f}" for time, inset in fling['insets'][1:]])
    notes = ' '.join(f"{word.removeprefix('phase-')}{f' {value:.0f}' if value else ''}@{time - fling['at']:+.2f}" for time, word, value in fling['notes'])
    marks = ''.join(f' {mark}' for mark, holds in (('LOST', fling['lost']), ('STAYED', fling['stayed']), ('CAUGHT MOVING', fling['caught'])) if holds)
    return f"{clock} before {fling['start']:.1f}, farthest {fling['past']:.1f}, after {fling['rest']:.1f}; {coast}; bar {state}; inset {insets}; {notes}{marks}"


if __name__ == '__main__':
    found = flings(open(sys.argv[1]).read())
    near = [fling for fling in found if fling['start'] < NEAR]
    margins = [note[1] for fling in found for note in fling['notes'] if note[1] in ('set', 'dropped', 'taken-up')]
    print(f"{len(found)} flings, {len(near)} within {NEAR} pt of the end, {sum(fling['bounces'] for fling in found)} bounce there; HeldFoot's margin: "
          + ', '.join(f'{word} {margins.count(word)}' for word in ('set', 'dropped', 'taken-up')))
    for fling in near: print('  ' + told(fling))
