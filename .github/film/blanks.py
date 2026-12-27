# blanks.py <film> <points high> <folder and name for the pictures>: for each picture, the tallest stretch between the canvas's head and
# foot whose rows are as even as paper, and where it lies. Today's stack mounts every page, so its film tells what is no hole.
import subprocess, sys
import numpy as np
film, high, out = sys.argv[1], float(sys.argv[2]), sys.argv[3]
probe = lambda what: subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", what, "-of", "csv=p=0", film], capture_output=True, text=True, check=True).stdout
w, h = map(int, probe("stream=width,height").strip().split(",")[:2])
times = [float(line.strip(",")) for line in probe("frame=pts_time").split() if line.strip(",")]
scale = h / high
pipe = subprocess.Popen(["ffmpeg", "-v", "fatal", "-i", film, "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "gray", "-"], stdout=subprocess.PIPE)
top, foot, left, right = int(130 * scale), int((high - 110) * scale), w * 26 // 402, w * 376 // 402
lines, count = [], 0
while True:
    data = pipe.stdout.read(w * h)
    if len(data) < w * h: break
    rows = np.frombuffer(data, np.uint8).reshape(h, w)[top:foot, left:right].astype(np.int16)
    at = np.flatnonzero(np.concatenate([[True], rows.max(1) - rows.min(1) > 10, [True]])); gaps = np.diff(at) - 1; widest = int(gaps.argmax())
    lines.append((count, times[count] if count < len(times) else -1, gaps[widest] / scale, 130 + at[widest] / scale, 130 + (at[widest] + gaps[widest]) / scale))
    count += 1
print(f"{count} pictures {w}x{h}")
with open(f"{out}-all.txt", "w") as all_:
    for n, time, points, a, b in lines: all_.write(f"{n} {time:.3f} {points:.0f} {a:.0f} {b:.0f}\n")
# A strip of small pictures of the whole film, one in every forty, tells which part of it is the walk.
subprocess.run(["ffmpeg", "-v", "fatal", "-y", "-i", film, "-vf", "select='not(mod(n,40))',scale=80:-1,tile=25x5:padding=3:color=red", "-fps_mode", "passthrough", "-frames:v", "1", f"{out}-strip.jpg"])
# The pictures asked for by number, seven before each and two after it.
for number in [int(n) for n in (sys.argv[4] if len(sys.argv) > 4 else "").split(",") if n]:
    subprocess.run(["ffmpeg", "-v", "fatal", "-y", "-i", film, "-vf", f"select='between(n,{max(0, number - 7)},{number + 2})',scale=200:-1,tile=10x1:padding=6:color=red", "-fps_mode", "passthrough", "-frames:v", "1", f"{out}-{number}.jpg"])
