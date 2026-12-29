# tally.py <folder of turns>: the marks counted for each commit, and whether d8b46a90f has more lost bounces than chance gives in 5 of 100 cases
import subprocess, sys
from math import comb
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
from flings import flings

after, before = 'd8b46a90f', 'e0b1ca1c3'


def chance(lost, of, others_lost, of_others):
    # Fisher's exact test, one side: how often this many or more of the lost ones would fall to the first by chance alone
    every, all_lost = of + of_others, lost + others_lost
    return sum(comb(all_lost, k) * comb(every - all_lost, of - k) for k in range(lost, min(of, all_lost) + 1) if of - k <= every - all_lost) / comb(every, of)


counted = {}
for side in (after, before):
    found = [flings(file.read_text()) for file in sorted(Path(sys.argv[1]).glob(f'*-{side}.why'))]
    bounces = [fling for turn in found for fling in turn if fling['bounces']]
    follows = [later for turn in found for first, later in zip(turn, turn[1:]) if first['lost']]
    dropped = [fling for fling in bounces if any(word == 'dropped' for _, word, _ in fling['notes'])]
    counted[side] = sum(fling['lost'] for fling in bounces), len(bounces)
    print(f"{side}: {len(found)} turns, {len(bounces)} bounces at the end, {counted[side][0]} LOST, {sum(fling['stayed'] for fling in bounces)} STAYED folded"
          f" ({sum(fling['stayed'] for fling in follows)} of them right after a lost one); a finger dropped the margin in {len(dropped)}, {sum(fling['lost'] for fling in dropped)} of these lost")
if all(of for _, of in counted.values()):
    print(f'By chance alone {after} would have this many lost ones or more in {100 * chance(*counted[after], *counted[before]):.1f} of 100 cases')
