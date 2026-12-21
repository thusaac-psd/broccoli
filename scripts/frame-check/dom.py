"""The DOM rule, over what the page says of its moving parts each frame.

Inside the flier's band: every row overlapping the band (its box plus the
glow's reach), each frame against the last. A row moves at most the sheet's
most in a frame, against the sheet at most a step aside's eased peak, and
its step changes by at most MAX_JERK px; a row or a leaf never changes
opacity by over 0.25 in a frame; a visible leaf never changes its text; a
cell's colour never changes by over a quarter of the range in a frame;
nothing visible appears or leaves in one frame. Elsewhere: a Swap's faces
cross over their whole way, a colour fades, and a flourish's parts move
no faster than its driver's eased peak.
"""
import json, re, os

MAX_JERK = 16
OPACITY = 0.25
SEEN = 0.05
COLOUR = 64
# Set from the reel's limits (`meta.json`) by `limits`.
MAX_STEP = MAX_REL = RISE = RISE_EM = 0.0


def bezier(x1, y1, x2, y2):
    def at(t, a, b):
        return 3 * (1 - t) ** 2 * t * a + 3 * (1 - t) * t * t * b + t ** 3
    def y_of(x):
        lo, hi = 0.0, 1.0
        for _ in range(60):
            mid = (lo + hi) / 2
            if at(mid, x1, x2) < x:
                lo = mid
            else:
                hi = mid
        return at((lo + hi) / 2, y1, y2)
    return y_of


def peak_step(ms, ease):
    y = bezier(*ease)
    n = ms / (1000 / 60)
    return max(abs(y(min(1, (i + 1) / n)) - y(i / n)) for i in range(int(n) + 1))


def limits(reel):
    """The reel's limits: the sheet carries at most `maxFramePx` a frame,
    plus a pixel for the bezier solver and box rounding; a row moves against
    the sheet at most a step aside's eased peak, plus the same pixel; a
    Swap's face rises `swapRiseEm` over `swapMs`."""
    global MAX_STEP, MAX_REL, RISE, RISE_EM
    meta = json.load(open(os.path.join(reel, 'meta.json')))['limits']
    MAX_STEP = meta['maxFramePx'] + 1
    MAX_REL = meta['rowPx'] * peak_step(meta['stepMs'], meta['stepEase']) + 1
    RISE = peak_step(meta['swapMs'], meta['swapEase'])
    RISE_EM = meta['swapRiseEm']


def rgb(s):
    m = re.findall(r'[\d.]+', s or '')
    if len(m) < 3:
        return None
    v = [float(x) for x in m[:4]]
    a = v[3] if len(v) > 3 else 1.0
    return [c * a for c in v[:3]]


def check_motion(frames, flags):
    """Swaps while a face runs, followed to the frame they stop or leave the
    page, and colours in a transition."""
    prev = {}
    prev_acc = {}
    prev_len = {}
    for i, fr in enumerate(frames):
        n = fr['n']
        now = {s['id']: s for s in fr.get('swaps', [])}
        for sid, sw in now.items():
            faces = {f['id']: f for f in sw['faces']}
            was = prev.get(sid)
            if not sw.get('running', True):
                # Stopped: what came in is whole, what went out has gone.
                for f in sw['faces']:
                    if f.get('cls') == 'in' and f['o'] < 1 - OPACITY:
                        flags.append((n, 'face ends early', f['id'], f"{f['text']} {f['o']:.2f}"))
                    if f.get('cls') == 'out' and f['o'] > OPACITY:
                        flags.append((n, 'face cut off', f['id'], f"{f['text']} {f['o']:.2f}"))
            if was is None:
                if i == 0:
                    continue
                # The window opens: the face coming in starts unseen.
                for f in sw['faces']:
                    if f.get('cls') == 'in' and f['o'] > OPACITY:
                        flags.append((n, 'face in at once', f['id'], f"{f['text']} {f['o']:.2f}"))
                continue
            pf = {f['id']: f for f in was['faces']}
            for fid, f in faces.items():
                q = pf.get(fid)
                if q is None:
                    if f['o'] > OPACITY:
                        flags.append((n, 'face appears', fid, f"{f['text']} {f['o']:.2f}"))
                    continue
                if abs(f['o'] - q['o']) > OPACITY:
                    flags.append((n, 'face opacity', fid, round(f['o'] - q['o'], 2)))
                # A face leaves from where it shows: one replaced while
                # still rising in travels its rise twice, below its place to
                # above it.
                limit = (2 if f.get('cls') == 'out' else 1) * RISE_EM * f['em'] * RISE + 1
                if f['em'] and q['em'] and abs(f['ty'] - q['ty']) > limit:
                    flags.append((n, 'face rise', fid, f"{f['ty'] - q['ty']:.1f} > {limit:.1f} em {f['em']}"))
                if f['text'] != q['text'] and min(f['o'], q['o']) > SEEN:
                    flags.append((n, 'face text', fid, f"{q['text']} -> {f['text']}"))
            for fid, q in pf.items():
                if fid not in faces and q['o'] > OPACITY:
                    flags.append((n, 'face leaves', fid, f"{q['text']} {q['o']:.2f}"))
        prev = {k: v for k, v in now.items() if v.get('running', True)}
        acc = {(a['id'], a['prop']): a for a in fr.get('accents', [])}
        for key, a in acc.items():
            q = prev_acc.get(key)
            if q:
                x, y = rgb(q['value']), rgb(a['value'])
                if x and y and max(abs(i - j) for i, j in zip(x, y)) > COLOUR:
                    flags.append((n, 'accent step', key[0], f"{q['value']} -> {a['value']}"))
        prev_acc = acc
        # A length in a transition (a ring's weight, a padding) steps by no
        # more than a quarter of its span, and half a pixel, in a frame:
        # from where it starts, frame to frame, and onto where it ends.
        lens = {(l['id'], l['prop']): l for l in fr.get('lengths', [])}
        for key, l in lens.items():
            q = prev_len.get(key)
            was = q['value'] if q else l['from']
            step = abs(l['value'] - was)
            if step > max(0.5, 0.25 * abs(l['to'] - l['from'])):
                flags.append((n, 'length step', key[0], f"{key[1]} {was:g} -> {l['value']:g}px"))
        for key, q in prev_len.items():
            if key not in lens:
                step = abs(q['to'] - q['value'])
                if step > max(0.5, 0.25 * abs(q['to'] - q['from'])):
                    flags.append((n, 'length step', key[0], f"{key[1]} {q['value']:g} -> {q['to']:g}px"))
        prev_len = lens


NAMED = {'ease': (0.25, 0.1, 0.25, 1), 'linear': (0, 0, 1, 1), 'ease-in': (0.42, 0, 1, 1), 'ease-out': (0, 0, 0.58, 1), 'ease-in-out': (0.42, 0, 0.58, 1)}


def driver_peak(d):
    """The largest share of its whole way a flourish's driver covers in one
    frame: its easing's peak over the shortest keyframe segment."""
    if not d:
        return 1.0
    e = d['easing'].strip()
    if e.startswith('steps'):
        return 1.0
    m = re.match(r'cubic-bezier\(([^)]*)\)', e)
    ease = tuple(float(x) for x in m.group(1).split(',')) if m else NAMED.get(e, (0, 0, 1, 1))
    ms = d['ms'] * d.get('seg', 1)
    return peak_step(ms, ease) if ms > 0 else 1.0


PROPS = (('top', 1), ('left', 1), ('bottom', 1), ('right', 1), ('o', 0))
# A part opening in place is judged by its size and opacity: the panel
# around may carry it as a whole.
REVEAL = (('h', 1), ('o', 0))


def props(g):
    return REVEAL if g['kind'] == 'reveal' else PROPS


def sized(g):
    # Each part against its list or layer, so a panel opening above that
    # carries the whole list down is judged as the panel, not the list.
    for x in g['parts']:
        x['h'] = x['bottom'] - x['top']
        if g['kind'] != 'reveal' and x['id'] != g['id']:
            for k, edge in (('top', 'top'), ('bottom', 'top'), ('left', 'left'), ('right', 'left')):
                x[k] = x[k] - g[edge]
    return g


def check_lists_appear(frames, flags):
    """A list or award layer that comes into the page already showing."""
    prev = {}
    for i, fr in enumerate(frames):
        now = {g['id']: g for g in fr.get('flourishes', [])}
        if i > 0:
            for gid, g in now.items():
                if gid not in prev and g.get('seen', 0) > OPACITY and g['bottom'] - g['top'] > 4:
                    flags.append((fr['n'], 'list appears', gid, f"{g['kind']} seen {g['seen']:.2f} h {g['bottom'] - g['top']:.0f}"))
            for gid, g in prev.items():
                if gid not in now and g.get('seen', 0) > OPACITY and g['bottom'] - g['top'] > 4:
                    flags.append((fr['n'], 'list leaves', gid, f"{g['kind']} seen {g['seen']:.2f}"))
        prev = now


def check_glow(frames, flags):
    """A glowing row that enters or leaves the page with its glow showing in
    the window."""
    prev = sheet = None
    for fr in frames:
        if 'rows' not in fr:
            prev = None
            continue
        now = {r['id']: r for r in fr['rows']}
        # A cut to another sheet is judged as the cut's fade.
        if prev is not None and fr.get('sheet') == sheet:
            for rid, r in now.items():
                if rid not in prev and r.get('glow', 0) > 2:
                    flags.append((fr['n'], 'glow appears', rid, f"{r['glow']:.0f} px"))
            for rid, r in prev.items():
                if rid not in now and r.get('glow', 0) > 2:
                    flags.append((fr['n'], 'glow leaves', rid, f"{r['glow']:.0f} px"))
        prev = now
        sheet = fr.get('sheet')


def check_flourishes(frames, flags):
    """A flourish's parts: each step of a box edge or opacity bounded by the
    driver's eased peak over the whole way the part travels in the flourish,
    plus a pixel (0.02 of opacity); opacity never over 0.25 a frame; nothing
    appears or leaves in one frame; outside a flourish nothing moves."""
    seq = [{g['id']: sized(g) for g in fr.get('flourishes', [])} for fr in frames]
    # Runs of frames per group: running frames and one either side.
    ids = set(k for s in seq for k in s)
    for gid in ids:
        run = None
        runs = []
        for i, s in enumerate(seq):
            g = s.get(gid)
            if g and g['running']:
                if run is None:
                    run = [max(0, i - 1), i]
                run[1] = i
            elif run is not None:
                run[1] = i
                runs.append(run)
                run = None
        if run is not None:
            runs.append(run)
        within = set()
        for a, b in runs:
            # The whole way each part travels in this flourish.
            way = {}
            for i in range(a + 1, b + 1):
                p, c = seq[i - 1].get(gid), seq[i].get(gid)
                if not p or not c:
                    continue
                pp = {x['id']: x for x in p['parts']}
                for x in c['parts']:
                    q = pp.get(x['id'])
                    if q:
                        for prop, _ in props(c):
                            way[(x['id'], prop)] = way.get((x['id'], prop), 0) + abs(x[prop] - q[prop])
            for i in range(a + 1, b + 1):
                within.add(i)
                p, c = seq[i - 1].get(gid), seq[i].get(gid)
                n = frames[i]['n']
                d = (c or {}).get('driver') or (p or {}).get('driver')
                peak = driver_peak(d)
                if c and not p:
                    for x in c['parts']:
                        if x['o'] > OPACITY and c['kind'] == 'award':
                            flags.append((n, 'flourish in at once', x['id'], f"{x['o']:.2f}"))
                    continue
                if not c or not p:
                    continue
                pp = {x['id']: x for x in p['parts']}
                for x in c['parts']:
                    q = pp.get(x['id'])
                    if q is None:
                        if x['o'] > OPACITY and x['bottom'] - x['top'] > 4:
                            flags.append((n, 'part appears', x['id'], f"{x['o']:.2f} h {x['bottom'] - x['top']:.0f}"))
                        continue
                    for prop, px in props(c):
                        step = abs(x[prop] - q[prop])
                        limit = way[(x['id'], prop)] * peak + (1 if px else 0.02)
                        if not px:
                            limit = min(OPACITY, limit)
                        if step > limit:
                            flags.append((n, f'part {prop}', x['id'], f"{step:.2f} > {limit:.2f}"))
                cc = {x['id'] for x in c['parts']}
                for q in p['parts']:
                    if q['id'] not in cc and q['o'] > OPACITY and q['bottom'] - q['top'] > 4:
                        flags.append((n, 'part leaves', q['id'], f"{q['o']:.2f}"))
        # Outside a flourish its parts hold still; a part opening in place
        # grows with a list in it that runs.
        for i in range(1, len(seq)):
            if i in within:
                continue
            p, c = seq[i - 1].get(gid), seq[i].get(gid)
            if not p or not c:
                continue
            if c['kind'] == 'reveal':
                inner = [
                    o for o in seq[i].values()
                    if o['id'] != gid and o['kind'] != 'reveal' and o['top'] >= c['top'] - 1 and o['bottom'] <= c['bottom'] + 1
                    and (o['running'] or (seq[i - 1].get(o['id']) or {}).get('running'))
                ]
                if inner:
                    # It grows by what the list in it grows, and no more.
                    grew = sum((o['bottom'] - o['top']) - ((seq[i - 1].get(o['id']) or o)['bottom'] - (seq[i - 1].get(o['id']) or o)['top']) for o in inner)
                    own = (c['bottom'] - c['top']) - (p['bottom'] - p['top'])
                    if abs(own - grew) > 1:
                        flags.append((frames[i]['n'], 'part h still', gid, f"{own:.2f} beyond its list's {grew:.2f}"))
                    for x, q in zip(c['parts'], p['parts']):
                        if abs(x['o'] - q['o']) > 0.02:
                            flags.append((frames[i]['n'], 'part o still', gid, f"{x['o'] - q['o']:.2f}"))
                    continue
            pp = {x['id']: x for x in p['parts']}
            for x in c['parts']:
                q = pp.get(x['id'])
                if q is None:
                    if x['o'] > OPACITY and x['bottom'] - x['top'] > 4:
                        flags.append((frames[i]['n'], 'part appears', x['id'], 'outside a flourish'))
                    continue
                for prop, px in props(c):
                    if abs(x[prop] - q[prop]) > (1 if px else 0.02):
                        flags.append((frames[i]['n'], f'part {prop} still', x['id'], f"{x[prop] - q[prop]:.2f}"))


def check_overlays(frames, flags):
    """A part over the board moves no further a frame than the sheet may,
    against the sheet when it rides on it, never changes opacity by over
    OPACITY in a frame, and never appears or leaves showing."""
    prev = None
    for fr in frames:
        now = {o['id']: o for o in fr.get('overlays', [])}
        if prev is not None:
            for oid, o in now.items():
                q = prev.get(oid)
                if q is None:
                    if o['o'] > OPACITY:
                        flags.append((fr['n'], 'overlay appears', oid, f"{o['o']:.2f}"))
                    continue
                # Against the sheet only while the part rides on the same
                # one: a part the sheet lets go of (a board leaving at a
                # cut) is held to the screen.
                same = o['onSheet'] == q['onSheet']
                step = o['rel'] - q['rel'] if same else o['top'] - q['top']
                if abs(step) > MAX_STEP and max(o['o'], q['o']) > SEEN:
                    flags.append((fr['n'], 'overlay step', oid, round(step, 1)))
                if abs(o['o'] - q['o']) > OPACITY:
                    flags.append((fr['n'], 'overlay opacity', oid, round(o['o'] - q['o'], 2)))
            for oid, q in prev.items():
                if oid not in now and q['o'] > OPACITY:
                    flags.append((fr['n'], 'overlay leaves', oid, f"{q['o']:.2f}"))
        prev = now


def check(reel):
    frames = [json.loads(l) for l in open(os.path.join(reel, 'dom.jsonl')) if l.strip()]
    flags = []
    check_motion(frames, flags)
    check_flourishes(frames, flags)
    check_lists_appear(frames, flags)
    check_glow(frames, flags)
    check_overlays(frames, flags)
    seen_rows, seen_leaves = set(), set()
    prev = None
    bands = []
    for fr in frames:
        if 'bands' not in fr:
            prev = None
            continue
        bands.append((fr['n'], fr['bands']))
        rows = {r['id']: r for r in fr['rows']}
        if prev is not None:
            sheet = fr['sheetTop'] - prev['sheetTop']
            seen = lambda f: max([r['o'] for r in f['rows'] if r.get('o') is not None] or [1])
            # A sheet placed while its scene is still unseen moves no pixel.
            if abs(sheet) > MAX_STEP and min(seen(prev), seen(fr)) > SEEN:
                flags.append((fr['n'], 'sheet step', 'sheet', round(sheet, 1)))
            prows = {r['id']: r for r in prev['rows']}
            for rid, r in rows.items():
                p = prows.get(rid)
                if not r.get('inBand', True) and not (p and p.get('inBand', True)):
                    continue
                # A row the window shows none of, now and before, moves no pixel.
                if p is not None and r.get('shown', 64) <= 0 and p.get('shown', 64) <= 0:
                    continue
                if p is None:
                    if rid not in seen_rows and r.get('shown', 64) > 8 and (r['o'] or 0) > OPACITY:
                        flags.append((fr['n'], 'row appears', rid, r['o']))
                    continue
                # The flier keeps its place on screen while the sheet runs
                # under it: it is judged on screen, every other row against
                # the sheet.
                dy = r['top'] - p['top'] - (0 if r['flying'] else sheet)
                limit = MAX_STEP if r['flying'] else MAX_REL
                if abs(dy) > limit:
                    flags.append((fr['n'], 'row step', rid, round(dy, 1)))
                pdy = p.get('dy')
                if pdy is not None and abs(dy - pdy) > MAX_JERK:
                    flags.append((fr['n'], 'row jerk', rid, round(dy - pdy, 1)))
                r['dy'] = dy
                if r['o'] is not None and p['o'] is not None and abs(r['o'] - p['o']) > OPACITY:
                    flags.append((fr['n'], 'row opacity', rid, round(r['o'] - p['o'], 2)))
                if not (r.get('inBand', True) and p.get('inBand', True)):
                    continue
                pl = {l['id']: l for l in p['leaves']}
                nl = {l['id']: l for l in r['leaves']}
                # A hand-off: a leaf leaves as a new one with its text and
                # colour comes in its row in the same frame, as drawn (its
                # opacity within OPACITY). A figure drawn plain until it first
                # changes hands its face to the parts that play the change.
                # Where the new one stands is the pixel rule's to judge.
                handed = set()
                arrived = [l for lid, l in nl.items() if lid not in pl and lid not in seen_leaves]
                for lid, q in pl.items():
                    if lid in nl:
                        continue
                    for l in arrived:
                        if l['id'] in handed:
                            continue
                        if (l['text'], l['bg']) == (q['text'], q['bg']) and abs(l['o'] - q['o']) <= OPACITY:
                            handed.add(l['id'])
                            handed.add(lid)
                            break
                for lid, l in nl.items():
                    q = pl.get(lid)
                    if q is None:
                        if lid not in seen_leaves and lid not in handed and l['o'] > OPACITY:
                            flags.append((fr['n'], 'leaf appears', lid, l['text'] or l['bg']))
                        continue
                    if l['text'] != q['text'] and min(l['o'], q['o']) > SEEN:
                        flags.append((fr['n'], 'text swap', lid, f"{q['text']} -> {l['text']}"))
                    if abs(l['o'] - q['o']) > OPACITY:
                        flags.append((fr['n'], 'leaf opacity', lid, round(l['o'] - q['o'], 2)))
                    a, c = rgb(q['bg']), rgb(l['bg'])
                    if a and c and max(abs(x - y) for x, y in zip(a, c)) > 64:
                        flags.append((fr['n'], 'colour step', lid, f"{q['bg']} -> {l['bg']}"))
                for lid, q in pl.items():
                    if lid not in nl and lid not in handed and q['o'] > OPACITY:
                        flags.append((fr['n'], 'leaf leaves', lid, q['text'] or q['bg']))
        for r in fr['rows']:
            if r.get('inBand', True):
                seen_rows.add(r['id'])
            for l in r['leaves']:
                seen_leaves.add(l['id'])
        prev = fr
    return flags, bands


def report(reel):
    """The DOM rule's findings in words; written to the reel too."""
    limits(reel)
    name = os.path.basename(reel.rstrip('/'))
    flags, bands = check(reel)
    lines = []
    if bands:
        for kind in ('flier', 'top', 'bottom'):
            got = [b for _, bs in bands for b in bs if b['kind'] == kind]
            if not got:
                continue
            area = sum((b['right'] - b['left']) * (b['bottom'] - b['top']) for b in got) / len(got)
            reach = max(b['reach'] for b in got)
            lines.append(f'{name}: {kind} band in {len(got)} frames, mean {area / (1920 * 1080) * 100:.1f}% of the frame' + (f', glow reach up to {reach:.0f} px' if kind == 'flier' else ''))
    with open(os.path.join(reel, 'dom-flags.tsv'), 'w') as out:
        for f in flags:
            out.write('\t'.join(str(x) for x in f) + '\n')
    if not flags:
        lines.append(f'{name}: DOM clean')
        return flags, lines
    by = {}
    for f in flags:
        by.setdefault(f[1], []).append(f)
    lines.append(f'{name}: {len(flags)} DOM flags in {len(set(f[0] for f in flags))} frames: ' + ', '.join(f'{k} {len(v)}' for k, v in by.items()))
    for k, v in by.items():
        for f in v[:3]:
            lines.append(f'  frame {f[0]} {k}: {f[2]} {f[3]}')
    return flags, lines
