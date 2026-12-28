# Builds the same measurement in both trees, then calls the two in turn: the clock's median and fewest, and the instructions of each call.
import json, os, re, shutil, statistics, subprocess, sys

ROOT = os.getcwd()
BASE = '56ec6bfd7'
TREES = {'today': f'{ROOT}/../base', 'one way': ROOT}
SMALL = {**os.environ, 'RUST_MIN_STACK': '16777216'}
subprocess.run(['git', 'worktree', 'add', '--detach', TREES['today'], BASE], check=True)

for form, tree in TREES.items():
    device = f'{tree}/packages/device'
    shutil.copy(f'{ROOT}/.github/trial/spoken_calls.rs', f'{device}/crates/android/src/spoken_calls.rs')
    with open(f'{device}/crates/android/src/lib.rs', 'a') as library: library.write('\n#[cfg(test)]\nmod spoken_calls;\n')
    manifest = open(f'{device}/Cargo.toml').read().replace('unsafe_code = "forbid"', 'unsafe_code = "allow"')
    open(f'{device}/Cargo.toml', 'w').write(manifest)
    ran = subprocess.run(['cargo', 'test', '--release', '--no-run', '--locked', '-p', 'device_android', '--lib', '--message-format=json'],
                         cwd=device, stdout=subprocess.PIPE, text=True, check=True, env={**os.environ, 'CARGO_TARGET_DIR': f'{tree}/built'})
    program = [line['executable'] for line in map(json.loads, ran.stdout.splitlines()) if line.get('executable')][-1]
    shutil.copy(program, f'{ROOT}/{form}'.replace(' ', '_'))
    print('built', form, flush=True)

def lines(form, around=(), **more):
    ran = subprocess.run([*around, f'{ROOT}/{form}'.replace(' ', '_'), '--ignored', '--nocapture', '--test-threads=1', 'what_the_largest'],
                         cwd=f'{TREES[form]}/packages/device/crates/android', capture_output=True, text=True, timeout=1500, env={**SMALL, **more})
    if ran.returncode: sys.exit(ran.stdout[-1500:] + ran.stderr[-2500:])
    return [line.split('|')[1:] for line in ran.stdout.splitlines() if line.startswith('CASE|')]

clock, sizes = {}, {}
forms = list(TREES)
for turn in range(20):
    for form in forms[turn % 2:] + forms[:turn % 2]:
        for name, size, whole, reading in lines(form):
            sizes[name] = size
            kept = clock.setdefault((name, form), ([], []))
            kept[0].extend(json.loads(whole)); kept[1].extend(json.loads(reading))

median = statistics.median
for form in forms[1:]:
    print(f'\n== {form}, against today, a whole call by the clock: median, fewest, the median today and how much more')
    for name in sizes:
        old, new = clock[name, 'today'][0], clock[name, form][0]
        print(f'{name:40} {sizes[name]:>7} bytes  {median(new) / median(old):6.3f} {min(new) / min(old):6.3f}  {median(old):9.1f} us {median(new) - median(old):+8.1f} us', flush=True)

counts = {}
for form in forms:
    slug = form.replace(' ', '_')
    called = lines(form, ('valgrind', '--tool=callgrind', '--collect-atstart=no', '--toggle-collect=counted_calls', '--dump-after=counted_calls', f'--callgrind-out-file={ROOT}/calls.{slug}'), COUNTED='1')
    totals = []
    for part in range(1, 2 * len(called) + 1):
        text = open(f'{ROOT}/calls.{slug}.{part}').read()
        totals.append(int(re.search(r'^(?:summary|totals): (\d+)', text, re.M).group(1)) / 4)
    for at, (name, *_) in enumerate(called):
        counts[name, form] = totals[2 * at], totals[2 * at + 1]

for form in forms[1:]:
    print(f'\n== {form}, against today, by instructions: a whole call, the lowering alone, and how many a call takes today')
    for name in sizes:
        (a, a_read), (b, b_read) = counts[name, 'today'], counts[name, form]
        lowering = (b - b_read) / (a - a_read) if a - a_read > 500 else float('nan')
        print(f'{name:40} {b / a:6.3f} {lowering:6.2f} {a:12.0f}')
