#!/usr/bin/env python3
"""The frame checker: whether anything on air changes in one frame.

Reads the reels the `*.frames.ts` browser runs shoot (`pnpm --filter
@broccoli/web frames`), each a frame every sixtieth of a second with what
the page said of its moving parts, and judges them by two rules: the pixel
rule (`pixel.py`) over the frames and the DOM rule (`dom.py`) over the
parts. See README.md.

  frame_check.py check REEL...     both rules; exit 1 on a finding
  frame_check.py controls REEL...  the seeded controls: a reel named
                                   control-*-eased must be clean, every other
                                   control-* reel must be caught; exit 1 if not
  frame_check.py video REEL OUT    the reel as a 60 fps video
  frame_check.py compare VIDEO REEL  a video against the reel it was made
                                   from: every change in it is the reel's
"""
import os
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import dom  # noqa: E402
import pixel  # noqa: E402


def judge(reel):
    """Both rules over a reel: the findings' count and the report."""
    flags, lines = dom.report(reel)
    snaps = pixel.check(reel)
    lines += pixel.report(reel, snaps)
    return len(flags) + len(snaps), lines


def write(reel, lines):
    with open(os.path.join(reel, 'report.txt'), 'w') as out:
        out.write('\n'.join(lines) + '\n')
    print('\n'.join(lines), flush=True)


def check(reels):
    bad = 0
    for reel in reels:
        found, lines = judge(reel)
        write(reel, lines)
        bad += found > 0
    return 1 if bad else 0


def controls(reels):
    wrong = []
    for reel in reels:
        name = os.path.basename(reel.rstrip('/'))
        if not name.startswith('control-'):
            continue
        found, lines = judge(reel)
        write(reel, lines)
        clean = name.endswith('-eased')
        if (found == 0) != clean:
            wrong.append(f'{name}: {"expected clean" if clean else "expected caught"}, found {found}')
    for line in wrong:
        print(f'CONTROL FAILED {line}')
    return 1 if wrong else 0


def video(reel, out):
    subprocess.run(
        ['ffmpeg', '-v', 'error', '-y', '-framerate', '60', '-i', f'{reel}/f%05d.png',
         '-c:v', 'libx264', '-preset', 'slow', '-crf', '6', '-pix_fmt', 'yuv420p', '-r', '60', out],
        check=True,
    )
    return compare(out, reel)


def compare(path, reel):
    """Decodes the video beside the reel's own frames: how far it strays from
    them, and any frame where it changes while the reel does not."""
    import numpy as np
    from PIL import Image

    first = Image.open(f'{reel}/f00000.png')
    W, H = first.size
    T = 8
    proc = subprocess.Popen(['ffmpeg', '-v', 'error', '-i', path, '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-'], stdout=subprocess.PIPE)

    def tiles(a):
        return a[: H - H % T, : W - W % T].reshape(H // T, T, W // T, T, 3).mean(axis=(1, 3, 4))

    prev_v = prev_c = None
    n = 0
    bad = []
    worst = 0.0
    while True:
        buf = proc.stdout.read(W * H * 3)
        if len(buf) < W * H * 3:
            break
        v = np.frombuffer(buf, np.uint8).reshape(H, W, 3).astype(np.int16)
        c = np.asarray(Image.open(f'{reel}/f{n:05d}.png').convert('RGB')).astype(np.int16)
        worst = max(worst, float(np.abs(tiles(v) - tiles(c)).max()))
        if prev_v is not None:
            spurious = (tiles(np.abs(v - prev_v)) > 6) & (tiles(np.abs(c - prev_c)) < 1)
            if spurious.any():
                bad.append(n)
        prev_v, prev_c = v, c
        n += 1
    print(f'{path}: {n} frames; worst tile mean off the reel {worst:.1f}; frames that change where the reel does not: {len(bad)} {bad[:10]}')
    return 1 if bad else 0


def main(argv):
    if len(argv) < 2:
        print(__doc__)
        return 2
    command, args = argv[1], argv[2:]
    if command == 'check':
        return check(args)
    if command == 'controls':
        return controls(args)
    if command == 'video' and len(args) == 2:
        return video(*args)
    if command == 'compare' and len(args) == 2:
        return compare(*args)
    print(__doc__)
    return 2


if __name__ == '__main__':
    sys.exit(main(sys.argv))
