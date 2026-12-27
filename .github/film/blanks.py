# blanks.py <film> <points high> <folder for the pictures>: for each picture of the film, the tallest stretch without ink between the
# canvas's head and its foot; tells those over 90 points and lays the pictures around each side by side.
import subprocess, sys
import numpy as np
film, high, out = sys.argv[1], float(sys.argv[2]), sys.argv[3]
probe = lambda what: subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", what, "-of", "csv=p=0", film], capture_output=True, text=True, check=True).stdout
w, h = map(int, probe("stream=width,height").strip().split(",")[:2])
times = [float(line.strip(",")) for line in probe("frame=pts_time").split() if line.strip(",")]
scale, small = h / high, 0
pipe = subprocess.Popen(["ffmpeg", "-v", "error", "-i", film, "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "gray", "-"], stdout=subprocess.PIPE)
top, foot, left, right = int(130 * scale), int((high - 110) * scale), w * 26 // 402, w * 376 // 402
wide, histogram, count = [], {}, 0
while True:
    data = pipe.stdout.read(w * h)
    if len(data) < w * h: break
    rows = np.frombuffer(data, np.uint8).reshape(h, w)[top:foot, left:right].astype(np.int16)
    ink = np.concatenate([[True], rows.max(1) - rows.min(1) > 28, [True]])
    at = np.flatnonzero(ink); gaps = np.diff(at) - 1; most = int(gaps.max())
    points = most / scale
    histogram[int(points // 20) * 20] = histogram.get(int(points // 20) * 20, 0) + 1
    if points > 90: wide.append((count, times[count] if count < len(times) else -1, points, (at[int(gaps.argmax())] + most) / scale + 130))
    count += 1
print(f"{count} pictures {w}x{h}; tallest stretch without ink, by 20 points:", ", ".join(f"{k}: {v}" for k, v in sorted(histogram.items())))
for number, time, points, down in wide[:80]: print(f"picture {number} at {time:.3f} s: {points:.0f} points without ink, down to {down:.0f}")
last = -100
for number, time, points, _ in wide:
    if number < last + 20: continue
    last = number
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", film, "-vf", f"select='between(n,{max(0, number - 4)},{number + 5})',scale=200:-1,tile=10x1:padding=6:color=red", "-fps_mode", "passthrough", "-frames:v", "1", f"{out}-{number}.png"])
