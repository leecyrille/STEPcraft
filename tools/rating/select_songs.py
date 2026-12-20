"""Pick ~1000 contest songs: pad, full audio, mixed difficulty, ranked by downloads within each contest.

Usage: select_songs.py DATA_DIR [TARGET]
DATA_DIR holds ziv-catalog.json and ziv-details*.tsv (id, downloads, views, rating, votes, chart file).
Writes DATA_DIR/picked.json.
"""
import json, glob, collections, sys, math, os

DATA = sys.argv[1]

cat = json.load(open(os.path.join(DATA, 'ziv-catalog.json'), encoding='utf-8-sig'))
det = {}
for f in glob.glob(os.path.join(DATA, 'ziv-details*.tsv')):
    for line in open(f, encoding='utf-8-sig'):
        p = line.rstrip('\n').split('\t')
        if len(p) >= 6:
            det[p[0]] = dict(dl=int(p[1] or 0), views=int(p[2] or 0), rating=float(p[3] or 0), nrat=int(p[4] or 0), file=p[5])
SKIP_CONTESTS = ('Cafe Cursed', 'BMSSCFZIV', "DDRdave's Pissing", 'DustMAX')
TARGET = int(sys.argv[2]) if len(sys.argv) > 2 else 1000

def ok(r):
    s = list(r['single'].values()) if isinstance(r['single'], dict) else []
    if r['pad'] != 'Pad' or not ('Perfect' in r['audio'] or r['audio'] == 'Music Cut'):
        return False
    if any(r['contest'].startswith(x) for x in SKIP_CONTESTS):
        return False
    if len(s) < 3 or min(s) > 5 or max(s) > 15 or not any(6 <= x <= 10 for x in s):
        return False
    return str(r['id']) in det and det[str(r['id'])]['file'] != ''

cands = [r for r in cat if ok(r)]
by = collections.defaultdict(list)
for r in cands:
    d = det[str(r['id'])]
    # quality: downloads (popularity) plus community rating where there are votes
    r['score'] = math.log1p(d['dl']) + (0.15 * (d['rating'] - 5) * min(d['nrat'], 5) / 5 if d['nrat'] else 0)
    by[r['contest']].append(r)
frac = TARGET / len(cands)
picked = []
for c, rs in by.items():
    rs.sort(key=lambda r: -r['score'])
    k = max(1, round(len(rs) * frac))
    picked += rs[:k]
print(len(cands), 'candidates,', len(picked), 'picked', file=sys.stderr)
json.dump([dict(id=r['id'], contest=r['contest'], title=r['title'], single=r['single']) for r in picked], open(os.path.join(DATA, 'picked.json'), 'w'), indent=0)
for c in sorted(by, key=lambda c: -len(by[c])):
    print(f"{len([r for r in picked if r['contest']==c]):4} / {len(by[c]):4}  {c}", file=sys.stderr)
