#!/usr/bin/env bash
# twins.sh <commit before> <scratch folder>: the gym before and after, built from one tree. First the same random acts on both,
# every end compared word for word; then a set after 1, 3 and 6 years, timed on both in turns.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd); before=$1; out=$2
tree=$out/tree; tests=$tree/packages/device/crates/testing/tests/syncing
mkdir -p "$tree" "$out/left"
git -C "$root" archive "$before" packages services | tar -x -C "$tree"
python3 "$here/wild.py" "$tests/first_picture.rs"
python3 "$here/years.py" "$tests/unsent_workouts.rs"

for way in old new; do
  if [ $way = new ]; then
    rm -r "$tree/packages/device/crates/gym/src"
    cp -R "$root/packages/device/crates/gym/src" "$tree/packages/device/crates/gym/src"
  fi
  touch "$tree/packages/device/crates/gym/src/lib.rs"
  (cd "$tree/packages/device" && ${SLOT:-} cargo test --release -p device_testing --test syncing --no-run) 2>&1 | tee "$out/$way.build" | grep -E '^error|-->|Finished|Executable' || true
  built=$(grep -oE '\([^)]*deps/syncing-[0-9a-f]*\)' "$out/$way.build" | tr -d '()')
  cp "$( [ -f "$built" ] && echo "$built" || echo "$tree/packages/device/$built" )" "$out/$way"
done

echo '== the same acts on both, and on each twice'
for run in old-1 old-2 new-1 new-2; do
  "$out/${run%-*}" the_first_picture_says_nothing --nocapture | python3 "$here/wild_told.py" "$out/$run.told" > "$out/$run.count"
  echo "$run $(head -1 "$out/$run.count") $(grep -c '^ACT' "$out/$run.told") acts"
done
tail -n +2 "$out/new-1.count"
for pair in 'old-1 old-2' 'new-1 new-2' 'old-1 new-1'; do
  set -- $pair
  if cmp -s "$out/$1.told" "$out/$2.told"; then echo "$1 and $2 are the same"; else echo "$1 and $2 DIFFER"; diff "$out/$1.told" "$out/$2.told" | head -20 || true; fi
done

echo '== in turns: account, years, then the middle of 40 in microseconds of a set, of the gym drawn after it and of a receipt'
LEFT=$out/left "$out/new" years_are_left --ignored --nocapture | grep -oE 'LEFT [a-z]+ [0-9]+'
for turn in 1 2 3 4 5 6 7; do
  for way in old new; do
    LEFT=$out/left "$out/$way" a_set_after_years --ignored --nocapture | grep -oE 'TOOK .*' | sed "s/^/$way $turn /" | tee -a "$out/took"
  done
done
python3 - "$out/took" <<'P'
import sys, collections, statistics
took = collections.defaultdict(list)
for line in open(sys.argv[1]):
    way, _, _, account, years, *micros = line.split()
    for what, micro in zip(('set', 'drawn', 'receipt'), micros):
        took[account, int(years), what, way].append(int(micro) / 1000)
print('account years what      before ms  now ms   now/before')
for account, years, what, way in sorted(took):
    if way == 'old':
        old, new = (statistics.median(took[account, years, what, way]) for way in ('old', 'new'))
        print(f'{account:7} {years:5} {what:8} {old:9.2f} {new:8.2f} {new / old:9.3f}')
P
