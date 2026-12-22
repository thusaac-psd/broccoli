"""The pixel rule: snaps in a reel of 60 fps stepped frames.

Per 8x8 tile: d_t = mean |frame_t - frame_{t-1}| over the tile's pixels and
channels. An episode is a run of frames with d_t > 0.5, ended by 6 still
frames. Its excursion is the largest mean |frame - frame_first| within it.
With excursion >= 8, a snap is an episode whose change lands in one or two
frames, or a step over 45% of the excursion or over 3x its neighbours (a
change landing on a moving tile), unless that step is motion: the tile is
textured and its new content matches a block of the previous frame shifted
up to 128 px along one axis.
"""
import glob, json, multiprocessing, os
import numpy as np
from PIL import Image

T = 8
STILL = 6
R = 128


def load(path):
    # Kept as bytes: a reel of a thousand frames at 1080p would not fit in
    # memory as wider numbers. Each test widens the pixels it compares.
    return np.asarray(Image.open(path).convert('RGB'), dtype=np.uint8)


def tiles(diff):
    h, w = diff.shape[:2]
    d = diff[: h - h % T, : w - w % T].mean(axis=2)
    return d.reshape(h // T, T, w // T, T).mean(axis=(1, 3))


def offset(prev, cur, ty, tx):
    """The shift along one axis, up to R px, that best carries the tile's
    block in the previous frame to this one, with its error: None for a
    flat tile, which matches anywhere."""
    y, x = ty * T, tx * T
    block = cur[y : y + T, x : x + T].astype(np.int16)
    if block.std(axis=(0, 1)).mean() < 6:
        return None
    h, w = prev.shape[:2]
    from numpy.lib.stride_tricks import sliding_window_view as win
    best = (1e9, None)
    def search(windows, origin, axis):
        # Integer shifts, then the blends between neighbouring ones, since an
        # eased edge moves by fractions of a pixel a frame.
        errs = np.abs(windows - block).mean(axis=(1, 2, 3))
        found = (float(errs.min()), (axis, origin + int(np.argmin(errs))))
        near = set()
        for i in np.argsort(errs)[:6]:
            near.update((int(i) - 1, int(i)))
        for i in sorted(near):
            if not 0 <= i < len(windows) - 1:
                continue
            for w in (0.25, 0.5, 0.75):
                e = float(np.abs(windows[i] * (1 - w) + windows[i + 1] * w - block).mean())
                if e < found[0]:
                    found = (e, (axis, origin + i + w))
        return found
    y0, y1 = max(0, y - R), min(h, y + T + R)
    col = prev[y0:y1, x : x + T].astype(np.int16)
    if col.shape[0] >= T:
        best = min(best, search(win(col, (T, T, 3))[:, 0, 0], y0 - y, 'y'), key=lambda b: b[0])
    x0, x1 = max(0, x - R), min(w, x + T + R)
    row = prev[y : y + T, x0:x1].astype(np.int16)
    if row.shape[1] >= T:
        best = min(best, search(win(row, (T, T, 3))[0, :, 0], x0 - x, 'x'), key=lambda b: b[0])
    return best


def shifted(prev, cur, ty, tx, axis, by):
    """The error of carrying the tile's block from the previous frame by the
    given shift, blending neighbouring whole pixels for a fractional one."""
    y, x = ty * T, tx * T
    block = cur[y : y + T, x : x + T].astype(np.int16)
    lo = int(np.floor(by))
    w = by - lo
    def at(o):
        yy, xx = (y + o, x) if axis == 'y' else (y, x + o)
        if yy < 0 or xx < 0 or yy + T > prev.shape[0] or xx + T > prev.shape[1]:
            return None
        return prev[yy : yy + T, xx : xx + T].astype(np.int16)
    a, b = at(lo), at(lo + 1)
    if a is None or b is None:
        return 1e9
    return float(np.abs(a * (1 - w) + b * w - block).mean())


def moved(prev, cur, ty, tx, limit, steps=None, k=None):
    """Motion explains the tile's change: its block came from a shifted
    place in the previous frame, and at least one changing textured tile
    beside it came by the same shift (so a digit that happens to look
    like one nearby is not taken for motion)."""
    mine = offset(prev, cur, ty, tx)
    if mine is None:
        # Flat now: what was here moved off. Its block is found again in
        # this frame, shifted, as its neighbours' are.
        prev, cur = cur, prev
        mine = offset(prev, cur, ty, tx)
    if mine is None or mine[0] >= limit:
        return False
    if steps is None:
        return True
    axis, by = mine[1]
    H, W = steps.shape[1:]
    agree = seen = 0
    for ny in (ty - 1, ty, ty + 1):
        for nx in (tx - 1, tx, tx + 1):
            if (ny, nx) == (ty, tx) or not (0 <= ny < H and 0 <= nx < W):
                continue
            if steps[k, ny, nx] <= 0.5:
                continue
            other = offset(prev, cur, ny, nx)
            if other is None:
                continue
            seen += 1
            # Text repeats row after row, so a neighbour's best match can be
            # another glyph; what counts is whether this shift carries it too.
            there = shifted(prev, cur, ny, nx, axis, by)
            if min(other[0] if other[1][0] == axis and abs(other[1][1] - by) <= 2 else 1e9, there) < max(limit, 0.25 * steps[k, ny, nx]):
                agree += 1
    # Motion moves a whole area: most of the changing textured tiles around
    # came by the same shift.
    if seen == 0:
        # Nothing textured beside it changed: its own match must be close.
        return mine[0] < 0.25 * limit
    return agree >= min(2, seen) and agree >= 0.6 * seen


def cornered(prev, cur, ty, tx, limit, steps, k):
    """The corner of a moving area, which moves along both axes at once:
    its block came from up to 32 px away in any direction, and a changing
    tile beside it moved along one axis with its neighbours."""
    y, x = ty * T, tx * T
    block = cur[y : y + T, x : x + T].astype(np.int16)
    if block.std(axis=(0, 1)).mean() < 6:
        return False
    from numpy.lib.stride_tricks import sliding_window_view as win
    h, w = prev.shape[:2]
    y0, y1 = max(0, y - 32), min(h, y + T + 32)
    x0, x1 = max(0, x - 32), min(w, x + T + 32)
    area = prev[y0:y1, x0:x1].astype(np.int16)
    errs = np.abs(win(area, (T, T, 3))[:, :, 0] - block).mean(axis=(2, 3, 4))
    if errs.min() >= limit:
        return False
    H, W = steps.shape[1:]
    for ny in (ty - 1, ty, ty + 1):
        for nx in (tx - 1, tx, tx + 1):
            if (ny, nx) == (ty, tx) or not (0 <= ny < H and 0 <= nx < W):
                continue
            if steps[k, ny, nx] > 0.5 and moved(prev, cur, ny, nx, 0.25 * steps[k, ny, nx], steps, k):
                return True
    return False


# The thickest band an edge sweeps in a frame: the fastest move on air,
# the most the sheet carries in a frame, and a tile either side. Set from
# the reel's limits.
EDGE_BAND = 48

# The frame number of the chunk's first frame: the DOM's records are keyed
# by the reel's frame numbers, the chunk's frames from 0.
OFF = 0

WINDOW = {}


def in_window(k, ty, tx):
    y0, x0 = ty * T, tx * T
    for n in (OFF + k, OFF + k + 1):
        w = WINDOW.get(n)
        if w and w[0] <= y0 and y0 + T <= w[1] and w[2] <= x0 and x0 + T <= w[3]:
            return True
    return False


def swept(steps, frames, k, ty, tx):
    """A flat tile an edge passes over: the change goes on next to it in the
    frame before or after, its new colour was already beside it, and its
    old colour is still beside it."""
    r = R // T
    n = steps.shape[0]
    y0, y1 = max(0, ty - r), ty + r + 1
    x0, x1 = max(0, tx - r), tx + r + 1
    def busy(q):
        if not (0 <= q < n):
            return False
        area = steps[q, y0:y1, x0:x1].copy()
        if q == k:
            return True
        return bool((area > 0.5).any())
    if not (busy(k - 1) or busy(k + 1)):
        return False
    # An edge passing changes a thin band in a step, thin across the way it
    # moves; a block that changes whole, thick both ways, is no edge.
    def run(dy, dx):
        m = 0
        a, b = ty + dy, tx + dx
        while 0 <= a < steps.shape[1] and 0 <= b < steps.shape[2] and steps[k, a, b] > 0.5:
            m += 1
            a, b = a + dy, b + dx
        return m
    # The board's window, where the DOM rule follows every row and the sheet
    # carries whole cells past, is judged by those; elsewhere a thick block
    # is no edge.
    if not in_window(k, ty, tx) and min(1 + run(-1, 0) + run(1, 0), 1 + run(0, -1) + run(0, 1)) * T > EDGE_BAND:
        return False
    y, x = ty * T, tx * T
    old = frames[k][y : y + T, x : x + T].astype(np.int16)
    new = frames[k + 1][y : y + T, x : x + T].astype(np.int16)
    # Only a flat tile: an edge passing leaves no texture of its own.
    if old.std(axis=(0, 1)).mean() >= 6 and new.std(axis=(0, 1)).mean() >= 6:
        return False
    def near(frame, block):
        # Every colour of `block` is already in the strips through the tile.
        h, w = frame.shape[:2]
        strip = np.concatenate([
            frame[max(0, y - R) : y + T + R, x : x + T].reshape(-1, 3),
            frame[y : y + T, max(0, x - R) : x + T + R].reshape(-1, 3),
        ])
        have = {tuple(c) for c in (strip // 12).tolist()}
        px = block.reshape(-1, 3).astype(float)
        ok = np.array([tuple(c) in have for c in (block.reshape(-1, 3) // 12).tolist()])
        if ok.mean() >= 0.9:
            return True
        # An anti-aliased edge pixel is a blend of two colours on either
        # side of the edge: it counts when it lies within 12 of the line
        # between two of the strips' commonest colours.
        cols, counts = np.unique(strip, axis=0, return_counts=True)
        top = cols[np.argsort(-counts)[:16]].astype(float)
        for i in np.where(~ok)[0]:
            c = px[i]
            for a in range(len(top)):
                d = top[a + 1 :] - top[a]
                L = (d * d).sum(axis=1)
                t = np.clip(((c - top[a]) * d).sum(axis=1) / np.maximum(L, 1e-9), 0, 1)
                dist = np.abs(top[a] + t[:, None] * d - c).max(axis=1)
                if (dist <= 12).any():
                    ok[i] = True
                    break
        return ok.mean() >= 0.9
    return near(frames[k], new) and near(frames[k + 1], old)


ROWS = {}
SHEET = {}
WINDOWS = {}


# A row easing to rest under this many px a frame lands on screen a whole
# pixel at a time: the DOM rule judges its way there.
CREEP = 3


def bands_of(reel):
    out = {}
    last_overlays = {}
    last_rows = {}
    path = f'{reel}/dom.jsonl'
    if os.path.exists(path):
        for line in open(path):
            if not line.strip():
                continue
            fr = json.loads(line)
            # A running Swap's faces and a colour in a transition are judged
            # by the DOM rule, each in its own box.
            # A colour on a box whose size or weight also changes is not:
            # its pixels are judged as they are.
            boxes = [f for s in fr.get('swaps', []) for f in s['faces']] + [a for a in fr.get('accents', []) if not a.get('mixed')]
            # A flourish while it runs (a list opening a row with the rows
            # it pushes, a card coming in over its scrim) is judged by the
            # DOM rule, in its moving parts' own boxes.
            boxes += [p for g in fr.get('flourishes', []) if g.get('running') for p in g['parts']]
            if boxes:
                WINDOWS.setdefault(fr['n'], []).extend([(b['top'], b['bottom'], b['left'], b['right']) for b in boxes])
            # A part over the board moving from one frame to the next, on
            # screen or against the sheet, is judged by the DOM rule, over
            # all it covers on the way.
            now = {o['id']: o for o in fr.get('overlays', [])}
            for oid, o in now.items():
                q = last_overlays.get(oid)
                # On screen or against the sheet: a band holding still on
                # screen while the sheet runs under it sweeps what it passes.
                if q and (abs(o['top'] - q['top']) > 0.05 or abs(o['rel'] - q['rel']) > 0.05 or abs(o['o'] - q['o']) > 0.005):
                    WINDOWS.setdefault(fr['n'], []).append((min(o['top'], q['top']), max(o['bottom'], q['bottom']), min(o['left'], q['left']), max(o['right'], q['right'])))
            last_overlays = now
            # Particles are left to the eye: what they cover in this frame
            # and the one before is not judged.
            pad = 4
            for b in fr.get('particles', []):
                w = (b['top'] - pad, b['bottom'] + pad, b['left'] - pad, b['right'] + pad)
                WINDOWS.setdefault(fr['n'], []).append(w)
                WINDOWS.setdefault(fr['n'] + 1, []).append(w)
            now_rows = {r['id']: r for r in fr.get('rows', [])}
            edge = [b for b in fr.get('bands', []) if b['kind'] == 'top']
            if edge:
                l, r = edge[0]['left'], edge[0]['right']
                for rid, row in now_rows.items():
                    q = last_rows.get(rid)
                    if q and 0.05 < abs(row['top'] - q['top']) <= CREEP:
                        top = min(row['top'], q['top'])
                        bottom = max(row['top'], q['top']) + row['height']
                        WINDOWS.setdefault(fr['n'], []).append((top, bottom, l, r))
            last_rows = now_rows
            if fr.get('sheetTop') is not None and 'bands' in fr:
                SHEET[fr['n']] = fr['sheetTop']
            if 'bands' in fr:
                out[fr['n']] = fr['bands']
                e = {b['kind']: b for b in fr['bands']}
                if 'top' in e and 'bottom' in e:
                    WINDOW[fr['n']] = (e['top']['top'], e['bottom']['bottom'], e['top']['left'], e['top']['right'])
                edge = [b for b in fr['bands'] if b['kind'] == 'top']
                if edge and fr.get('rows'):
                    l, r = edge[0]['left'], edge[0]['right']
                    ROWS[fr['n']] = [(w['top'], w['top'] + w['height'], l, r) for w in fr['rows'] if w.get('inBand')]
    return out


def carried(prev, cur, bands, k, ty, tx, limit):
    """The tile lies in the board's window and the sheet's own measured
    shift from frame k to k+1 carries it: the board scrolling, read from
    the DOM rather than guessed from look-alike glyphs."""
    a, b = OFF + k, OFF + k + 1
    if a not in SHEET or b not in SHEET:
        return False
    edges = {e['kind']: e for e in bands.get(a, [])}
    if 'top' not in edges or 'bottom' not in edges:
        return False
    y0, x0 = ty * T, tx * T
    if y0 < edges['top']['top'] or y0 + T > edges['bottom']['bottom'] or x0 < edges['top']['left'] or x0 + T > edges['top']['right']:
        return False
    d = SHEET[b] - SHEET[a]
    for by in (d - 0.5, d - 0.25, d, d + 0.25, d + 0.5):
        if shifted(prev, cur, ty, tx, 'y', -by) < limit or shifted(cur, prev, ty, tx, 'y', by) < limit:
            return True
    return False


def in_band(bands, k, ty, tx):
    """The tile lies in the flier's band in frame k or k+1, in a row that
    band reaches, or in a part the DOM rule follows: the DOM rule checks it
    there instead."""
    y0, x0 = ty * T, tx * T
    for n in (OFF + k, OFF + k + 1):
        for b in bands.get(n, []):
            if y0 + T > b['top'] and y0 < b['bottom'] and x0 + T > b['left'] and x0 < b['right']:
                return True
        for top, bottom, left, right in ROWS.get(n, []) + WINDOWS.get(n, []):
            if y0 + T > top and y0 < bottom and x0 + T > left and x0 < right:
                return True
    return False


def explained(frames, steps, bands, k, ty, tx, d):
    """The tile's change from frame k to k+1 is motion the rules account
    for: a part the DOM rule follows, the sheet carrying it, a shift its
    neighbours share, a moving corner or an edge passing over it."""
    a, b = frames[k], frames[k + 1]
    return (
        in_band(bands, k, ty, tx)
        or carried(a, b, bands, k, ty, tx, 0.25 * d)
        or moved(a, b, ty, tx, 0.25 * d, steps, k)
        or cornered(a, b, ty, tx, 0.25 * d, steps, k)
        or swept(steps, frames, k, ty, tx)
    )


def analyze(files, bands):
    """The snaps in a run of frames: (frame, tile row, tile column, the
    snapping step, the episode's excursion), frames counted from the run's
    first."""
    frames = [load(f) for f in files]
    if len(frames) < 2:
        return []
    H, W = frames[0].shape[0] // T, frames[0].shape[1] // T
    steps = np.stack([tiles(np.abs(frames[i].astype(np.int16) - frames[i - 1])) for i in range(1, len(frames))])
    snaps = []
    for ty in range(H):
        for tx in range(W):
            d = steps[:, ty, tx]
            if d.max() <= 0.5:
                continue
            i = 0
            n = len(d)
            while i < n:
                if d[i] <= 0.5:
                    i += 1
                    continue
                start = i
                still = 0
                j = i
                while j < n and still < STILL:
                    still = still + 1 if d[j] <= 0.5 else 0
                    j += 1
                end = j - still  # last changing step index + 1
                first = frames[start][ty * T : ty * T + T, tx * T : tx * T + T].astype(np.int16)
                exc = max(
                    np.abs(frames[k + 1][ty * T : ty * T + T, tx * T : tx * T + T] - first).mean()
                    for k in range(start, end)
                )
                seg = d[start:end]
                big = d[start + int(np.argmax(seg))]
                active = int((seg > 0.1 * big).sum())
                found = None
                if exc >= 8:
                    for k in range(start, end):
                        if active <= 2:
                            # The whole change lands in one or two frames,
                            # unless each of them is motion.
                            suspect = d[k] >= max(8, 0.1 * big)
                        else:
                            # A step over 45% of the excursion, or over 3x
                            # its neighbours: a change landing on a moving tile.
                            near = [d[q] for q in (k - 2, k - 1, k + 1, k + 2) if start <= q < end]
                            suspect = (d[k] >= 8 and d[k] > 3 * max(near or [0])) or d[k] > 0.45 * exc
                        if suspect and not explained(frames, steps, bands, k, ty, tx, d[k]):
                            found = k
                            break
                if found is not None and d[found] >= 8:
                    snaps.append((found + 1, ty, tx, float(d[found]), float(exc)))
                i = j
    return snaps


# Frames per chunk, and the frames before it each chunk reads too, so an
# episode that starts before the chunk is seen whole; and the frames after,
# so one can end.
CHUNK, LEAD, TAIL = 130, 40, 30


def _chunk(job):
    global OFF, EDGE_BAND
    reel, lo, hi, own0, own1, edge = job
    OFF, EDGE_BAND = lo, edge
    bands = bands_of(reel)
    files = sorted(glob.glob(f'{reel}/f*.png'))[lo:hi]
    return [(f + lo, ty, tx, big, exc) for f, ty, tx, big, exc in analyze(files, bands) if own0 <= f + lo < own1]


def check(reel, jobs=3):
    """Every snap in a reel, its frames analysed in chunks in parallel."""
    meta = json.load(open(f'{reel}/meta.json')) if os.path.exists(f'{reel}/meta.json') else {}
    edge = meta.get('limits', {}).get('maxFramePx', 32) + 2 * T
    n = len(glob.glob(f'{reel}/f*.png'))
    work = []
    for start in range(0, n, CHUNK):
        work.append((reel, max(0, start - LEAD), min(n, start + CHUNK + TAIL), start, min(n, start + CHUNK), edge))
    with multiprocessing.Pool(jobs) as pool:
        found = [s for part in pool.map(_chunk, work) for s in part]
    return sorted(set(found))


def marks_of(reel):
    out = []
    if os.path.exists(f'{reel}/marks.tsv'):
        for line in open(f'{reel}/marks.tsv'):
            n, label = line.rstrip('\n').split('\t', 1)
            out.append((int(n), label))
    return out


def label_of(marks, frame):
    label = 'start'
    for n, l in marks:
        if n <= frame:
            label = l
    return label


def report(reel, snaps):
    """The pixel rule's findings in words, and whether every row stayed on
    its place; written to the reel too."""
    name = os.path.basename(reel.rstrip('/'))
    lines = []
    with open(os.path.join(reel, 'snaps.tsv'), 'w') as out:
        for f, ty, tx, big, exc in snaps:
            out.write(f'{f}\t{ty}\t{tx}\t{big:.1f}\t{exc:.1f}\n')
    pf = os.path.join(reel, 'places.tsv')
    if os.path.exists(pf):
        off = [l.rstrip('\n').split('\t') for l in open(pf) if l.strip()]
        bad = [o for o in off if abs(float(o[1])) > 1]
        if bad:
            w = max(bad, key=lambda o: abs(float(o[1])))
            lines.append(f'{name}: {len(bad)} of {len(off)} frames show a row off its place by over 1 px; worst {float(w[1]):.0f} px at frame {w[0]} ({w[2] or "not flying"} {w[3]})')
        else:
            lines.append(f'{name}: every row on its place in all {len(off)} frames')
    by = {}
    for f, ty, tx, big, exc in snaps:
        by.setdefault(f, []).append((ty, tx, big, exc))
    if not by:
        lines.append(f'{name}: pixels clean')
        return lines
    marks = marks_of(reel)
    lines.append(f'{name}: {len(snaps)} snapping tiles in {len(by)} frames')
    for f in sorted(by):
        ts = by[f]
        ys = [t[0] for t in ts]
        xs = [t[1] for t in ts]
        box = (min(xs) * T, min(ys) * T, (max(xs) + 1) * T, (max(ys) + 1) * T)
        lines.append(f'  frame {f} after "{label_of(marks, f)}": {len(ts)} tiles, box {box}, worst step {max(t[2] for t in ts):.0f} of {max(t[3] for t in ts):.0f}')
    return lines
