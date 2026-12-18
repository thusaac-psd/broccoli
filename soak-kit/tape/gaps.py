# The gaps in what the server heard during the contest, from its log: the
# relay stand-in's reports, the director's posts, and the console's reads
# of the relay's feeds.
# With the watch log, also how often and how long the console showed Auto
# waiting while it was on.
#   python3 gaps.py <server.log> <timeline.json> <contest> [watch.log]
import json, re, sys, datetime as dt
log, timeline, C = sys.argv[1], sys.argv[2], sys.argv[3]
tl = json.load(open(timeline))
start = tl['start_ms'] / 1000
end = start + tl['length_s'] / tl['speed']
def ts(s): return dt.datetime.fromisoformat(s.replace('Z', '+00:00')).timestamp()
seen = {'relay reports': [], 'director posts': [], 'console relay reads': []}
for line in open(log):
    if '"message":"response"' not in line: continue
    report = 'plugins/studio/relay/report' in line
    if not report and f'contests/{C}/' not in line: continue
    try: d = json.loads(line)
    except Exception: continue
    f = d['fields']; t = ts(d['timestamp'])
    if t < start or t > end: continue
    if report:
        if f['method'] == 'POST': seen['relay reports'].append(t)
        continue
    p = f['path'].split(f'contests/{C}/')[1].split('?')[0]
    if p == 'suggestions' and f['method'] == 'POST': seen['director posts'].append(t)
    elif p == 'relay/feeds' and f['method'] == 'GET': seen['console relay reads'].append(t)
for name, at in seen.items():
    g = sorted(b - a for a, b in zip(at, at[1:]))
    if not g:
        print(f'{name}: none'); continue
    print(f'{name} {len(at)}, gap p50 {g[len(g)//2]:.2f} s, p90 {g[int(len(g)*.9)]:.2f} s, '
          f'max {g[-1]:.2f} s, over 6 s {sum(x > 6 for x in g)}')
if len(sys.argv) > 4:
    states = []
    for line in open(sys.argv[4]):
        m = re.match(r'(\S+Z) console: Auto (\w+)', line)
        if m: states.append((ts(m[1]), m[2]))
    waits = sorted(b[0] - a[0] for a, b in zip(states, states[1:]) if a[1] == 'waiting')
    if waits:
        print(f'console showed Auto waiting {len(waits)}, p50 {waits[len(waits)//2]:.2f} s, '
              f'max {waits[-1]:.2f} s')
    else:
        print('console showed Auto waiting 0')
