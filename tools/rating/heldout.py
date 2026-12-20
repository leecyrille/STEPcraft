"""Whole-pack held-out tests for the chart rating.

fit.py's cross validation holds out songs, but each contest's meter scale is
learned from that same contest, which flatters the score. Here each contest is
held out entirely: the weights and every other contest's scale are fitted
without it, and its charts are then predicted with no information from it.

Three checks per held-out contest (singles):
- family: the ITG prediction is mapped to the contest's meters with the average
  scale of its family (classic scale = ZIv contests up to 2019, modern DDR scale
  = 2020 on, and OutFox Serenity), learned from the other contests.
- raw: for the classic-scale contests, the ITG prediction compared to the
  meters directly, with no mapping at all.
- order: Spearman rank correlation inside the contest (scale-free).

Usage: heldout.py ziv-catalog.json dump.csv [more dumps...]
"""
import re, sys, collections
import numpy as np
sys.path.insert(0, __import__('os').path.dirname(__file__))
from fit import load, matrix, fit_latent, NAMES, ITG_ANCHORS, stats
import fit


def family(contest):
    if contest == 'OutFox Serenity':
        return 'modern'
    m = re.search(r'(20\d\d)', contest)
    year = int(m.group(1)) if m else None
    if contest.startswith(('ZIv Simfile Tournament of Immortals', 'Z-I-v Simfile Tournament', "Z-I-v Simfile Tycoon '1")):
        return 'classic'
    if contest.startswith(('Z-I-v Simfile League', 'Z-I-v Simfile Tycoon Deluxe', 'Z-I-v Simfile Tycoon Platinum', 'Z-I-v - ', 'FEARMIX', 'Cafe Cursed')):
        return 'modern'
    if year is None:
        return None
    return 'classic' if year < 2020 else 'modern'


def spearman(a, b):
    ra = np.argsort(np.argsort(a)); rb = np.argsort(np.argsort(b))
    return float(np.corrcoef(ra, rb)[0, 1])


def main():
    catalog, *paths = sys.argv[1:]
    rows = [r for r in load(paths, catalog) if r['style'] == 'dance-single']
    X = matrix(rows, NAMES); y = np.array([float(r['meter']) for r in rows]); grp = np.array([r['contest'] for r in rows])
    counts = collections.Counter(grp)
    tests = [g for g, n in counts.items() if n >= 100 and family(g)]
    fam_res = collections.defaultdict(lambda: [[], []])
    raw_res = [[], []]
    lines = []
    for g in sorted(tests):
        tr = grp != g
        anchors_left = any(x.startswith(ITG_ANCHORS) for x in set(grp[tr]))
        assert anchors_left
        c, w, ab = fit_latent(X[tr], y[tr], list(grp[tr]))
        D = c + X[~tr] @ w
        fam = family(g)
        scales = [ab[o] for o in ab if o != g and family(o) == fam and counts[o] >= 100]
        a = np.mean([s[0] for s in scales]); b = np.mean([s[1] for s in scales])
        p = a + b * D
        yt = y[~tr]
        fam_res[fam][0] += list(p); fam_res[fam][1] += list(yt)
        s = stats(p, yt)
        rho = spearman(D, yt)
        raw = ''
        if fam == 'classic':
            raw_res[0] += list(D); raw_res[1] += list(yt)
            rs = stats(D, yt)
            raw = f" raw mae={rs['mae']} within1={rs['within1']}"
        lines.append(f"{g[:46]:46} {fam:7} n={s['n']:5} mae={s['mae']:.2f} within1={s['within1']:.3f} rho={rho:.3f}{raw}")
    print('\n'.join(lines))
    print()
    for fam, (p, t) in fam_res.items():
        print('held-out packs,', fam, 'family scale:', stats(np.array(p), np.array(t)))
    print('held-out classic packs, raw ITG output:', stats(np.array(raw_res[0]), np.array(raw_res[1])))


if __name__ == '__main__':
    main()
