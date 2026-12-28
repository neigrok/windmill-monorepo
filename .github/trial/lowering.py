# Builds the same measurement three times, then calls the three in turn: the clock's median and fewest, and the instructions of each call.
import json, os, re, shutil, statistics, subprocess, sys

ROOT = os.getcwd()
BASE = f'{ROOT}/../base'
HOME = f'{BASE}/packages/device/crates/android'
subprocess.run(['git', 'worktree', 'add', '--detach', BASE, '56ec6bfd7'], check=True)
shutil.copy(f'{ROOT}/.github/trial/lowering_cost.rs', f'{HOME}/src/lowering_cost.rs')
with open(f'{HOME}/src/lib.rs', 'a') as library: library.write('\n#[cfg(test)]\nmod lowering_cost;\n')
manifest = open(f'{BASE}/packages/device/Cargo.toml').read().replace('unsafe_code = "forbid"', 'unsafe_code = "allow"')
open(f'{BASE}/packages/device/Cargo.toml', 'w').write(manifest)
Z = lambda crate: ['--config', f'profile.release.package.{crate}.opt-level="z"']
FORMS = {'today': [], 'z': Z('device_android') + Z('device_app') + Z('uniffi_core'), 'z but uniffi': Z('device_android') + Z('device_app'), 'only app z': Z('device_app')}
SMALL = {**os.environ, 'RUST_MIN_STACK': '16777216'}

for form, settings in FORMS.items():
    ran = subprocess.run(['cargo', *settings, 'test', '--release', '--no-run', '--locked', '-p', 'device_android', '--lib', '--message-format=json'],
                         cwd=f'{BASE}/packages/device', stdout=subprocess.PIPE, text=True, check=True)
    program = [line['executable'] for line in map(json.loads, ran.stdout.splitlines()) if line.get('executable')][-1]
    shutil.copy(program, f'{ROOT}/{form}'.replace(' ', '_'))
    print('built', form, flush=True)

def lines(form, around=(), **more):
    ran = subprocess.run([*around, f'{ROOT}/{form}'.replace(' ', '_'), '--ignored', '--nocapture', '--test-threads=1', 'what_the_largest'],
                         cwd=HOME, capture_output=True, text=True, timeout=1500, env={**SMALL, **more})
    if ran.returncode: sys.exit(ran.stdout[-1500:] + ran.stderr[-2500:])
    return [line.split('|')[1:] for line in ran.stdout.splitlines() if line.startswith('CASE|')]

clock, sizes = {}, {}
forms = list(FORMS)
for turn in range(12):
    for form in forms[turn % 4:] + forms[:turn % 4]:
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
