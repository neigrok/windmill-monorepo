# blanks.py <film> <points high> <folder and name for the pictures>: for each picture, the tallest stretch between the canvas's head and
# foot whose rows are as even as paper, at four measures of even. Today's stack mounts every page, so the measure that counts is the one
# that finds nothing in its film.
import subprocess, sys
import numpy as np
film, high, out = sys.argv[1], float(sys.argv[2]), sys.argv[3]
probe = lambda what: subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", what, "-of", "csv=p=0", film], capture_output=True, text=True, check=True).stdout
w, h = map(int, probe("stream=width,height").strip().split(",")[:2])
times = [float(line.strip(",")) for line in probe("frame=pts_time").split() if line.strip(",")]
scale, evens = h / high, [3, 6, 10, 28]
pipe = subprocess.Popen(["ffmpeg", "-v", "fatal", "-i", film, "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "gray", "-"], stdout=subprocess.PIPE)
top, foot, left, right = int(130 * scale), int((high - 110) * scale), w * 26 // 402, w * 376 // 402
found, spread, count, began = {even: [] for even in evens}, {even: {} for even in evens}, 0, False
while True:
    data = pipe.stdout.read(w * h)
    if len(data) < w * h: break
    rows = np.frombuffer(data, np.uint8).reshape(h, w)[top:foot, left:right].astype(np.int16)
    range_ = rows.max(1) - rows.min(1)
    for even in evens:
        at = np.flatnonzero(np.concatenate([[True], range_ > even, [True]])); gaps = np.diff(at) - 1
        points = gaps.max() / scale
        # The journal has opened once a picture shows words from head to foot.
        if even == 28 and points < 90: began = True
        if not began: continue
        spread[even][int(points // 50) * 50] = spread[even].get(int(points // 50) * 50, 0) + 1
        if points > 150: found[even].append((count, times[count] if count < len(times) else -1, points))
    count += 1
print(f"{count} pictures {w}x{h}")
for even in evens:
    print(f"even within {even}: by 50 points", ", ".join(f"{k}: {v}" for k, v in sorted(spread[even].items())))
    print("   over 150:", "; ".join(f"picture {n} at {t:.2f} s {p:.0f}" for n, t, p in found[even][:14]))
last, made = -100, 0
for number, _, points in found[6]:
    if number < last + 20 or made == 6: continue
    last, made = number, made + 1
    subprocess.run(["ffmpeg", "-v", "fatal", "-y", "-i", film, "-vf", f"select='between(n,{max(0, number - 4)},{number + 5})',scale=200:-1,tile=10x1:padding=6:color=red", "-fps_mode", "passthrough", "-frames:v", "1", f"{out}-{number}.jpg"])
