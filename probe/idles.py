# idles.py <log>…: for each fling of Gym's nightly tests, how long the app took to come to rest after it (the runner's own wait)
import re, sys
for name in sys.argv[1:]:
    test, wait, swipe, rows = None, None, None, {}
    for line in open(name, errors='replace'):
        if m := re.search(r"Test Case '-\[WindmillUITests\.(\w+) (\w+)\]' started", line): test = m[2] if m[1] == 'GymNightlyFlowTests' else None; swipe = None; continue
        if not test or not (m := re.search(r"t = +([\d.]+)s( +)(.*)", line)): continue
        t, text = float(m[1]), m[3]
        if wait is not None and 'idle' not in text: rows.setdefault(test, []).append((swipe, round(t - wait, 2))); wait = None
        if text.startswith('Swipe up'): swipe = t; waits = 0
        elif swipe and 'to idle' in text:
            waits += 1
            if waits == 2: wait = t
        elif swipe and not text.startswith(('Wait', 'Find the Target', 'Synth', 'Check for')): swipe = None
    print('==', name.rsplit('/', 1)[-1])
    for test, flings in rows.items(): print(f'{test[:75]:75}', ' '.join(f'{rest:.2f}' for _, rest in flings))
