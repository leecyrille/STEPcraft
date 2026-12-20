"""Fit the shipped model on rate_dump CSVs (transformed features from the Rust code).

Latent difficulty D with a per-contest meter scale (meter = a_c + b_c * D). The output
scale is anchored to contests that rate on the classic DDR/ITG scale (ZIv Battle Royale
2017-2019, whose rules say so). Writes model.rs and prints evaluation tables.
"""
import sys, csv, json, collections, math
import numpy as np

NAMES = ['peak1', 'peak2', 'peak4', 'peak8', 'peak16', 'peak32', 'p50', 'p75', 'p90', 'p95', 'nps_avg', 'dur', 'jump_rate', 'jump_frac', 'hand_rate', 'mine_rate', 'hold_rate', 'holdstep_rate', 'fast_150', 'fast_100', 'min_iv_p5', 'longest_stream', 'stream_time', 'q_odd', 'q_32', 'q_16', 'cross_rate', 'jack_rate', 'bpm_changes', 'stops', 'iv_change']
FITNESS = ['peak8', 'peak16', 'peak32', 'p50', 'p75', 'p90', 'p95', 'nps_avg', 'dur', 'fast_150', 'longest_stream', 'stream_time']
TECH = ['peak1', 'peak2', 'peak4', 'jump_rate', 'jump_frac', 'hand_rate', 'mine_rate', 'hold_rate', 'holdstep_rate', 'fast_100', 'min_iv_p5', 'q_odd', 'q_32', 'q_16', 'cross_rate', 'jack_rate', 'bpm_changes', 'stops', 'iv_change']
ITG_ANCHORS = ('Z-I-v Battle Royale 2017', 'Z-I-v Battle Royale 2018', 'Z-I-v Battle Royale 2019')
LAM = 3.0


def load(paths, catalog):
    cat = {str(r['id']): r for r in json.load(open(catalog, encoding='utf-8-sig'))}
    rows, seen = [], set()
    for p in paths:
        for r in csv.DictReader(open(p, encoding='utf-8')):
            f = r['file'].replace('\\', '/')
            sid = f.split('/')[-1].split('.')[0]
            if sid in cat:
                r['contest'] = cat[sid]['contest']
                r['song'] = sid
            else:
                r['contest'] = 'OutFox Serenity' if 'Serenity' in r['src'] else 'other'
                r['song'] = f.rsplit('/', 1)[0]
            key = (r['song'], r['style'], r['diff'], r['meter'])
            if key in seen:
                continue
            seen.add(key)
            m = int(r['meter'])
            if m < 1 or m > 25:
                continue
            rows.append(r)
    return rows


def ridge(X, y, lam):
    mu, sd = X.mean(0), X.std(0) + 1e-9
    Z = np.hstack([(X - mu) / sd, np.ones((len(X), 1))])
    I = np.eye(Z.shape[1]); I[-1, -1] = 0
    w = np.linalg.solve(Z.T @ Z + lam * I, Z.T @ y)
    # fold standardisation back into raw weights
    raw = w[:-1] / sd
    c = w[-1] - (raw * mu).sum()
    return c, raw


def fit_latent(X, y, grp, iters=10, min_n=40):
    c, w = ridge(X, y, LAM)
    for _ in range(iters):
        D = c + X @ w
        ab = {}
        for g in set(grp):
            idx = np.array([i for i, x in enumerate(grp) if x == g])
            if len(idx) < min_n:
                ab[g] = None
                continue
            A = np.vstack([np.ones(len(idx)), D[idx]]).T
            a, b = np.linalg.lstsq(A, y[idx], rcond=None)[0]
            ab[g] = (a, max(b, 0.3))
        # anchor: ITG contests pooled define the output scale
        anc = np.array([i for i, g in enumerate(grp) if g.startswith(ITG_ANCHORS)])
        A = np.vstack([np.ones(len(anc)), D[anc]]).T
        a0, b0 = np.linalg.lstsq(A, y[anc], rcond=None)[0]
        yt = y.copy()
        keep = np.ones(len(y), bool)
        for i, g in enumerate(grp):
            if ab[g] is None:
                keep[i] = False
            else:
                # contest meter -> latent -> ITG scale
                yt[i] = a0 + b0 * (y[i] - ab[g][0]) / ab[g][1]
        c, w = ridge(X[keep], yt[keep], LAM)
        # after this pass D is already on the ITG scale; re-express scales relative to it
    D = c + X @ w
    ab = {}
    for g in set(grp):
        idx = np.array([i for i, x in enumerate(grp) if x == g])
        A = np.vstack([np.ones(len(idx)), D[idx]]).T
        ab[g] = tuple(np.linalg.lstsq(A, y[idx], rcond=None)[0]) if len(idx) >= 10 else (0.0, 1.0)
    return c, w, ab


def fit_fixed(X, y, grp, ab):
    keep = np.array([g in ab and ab[g][1] > 0.3 for g in grp])
    yt = np.array([(v - ab[g][0]) / ab[g][1] if k else 0 for v, g, k in zip(y, grp, keep)])
    c, w = ridge(X[keep], yt[keep], LAM)
    return c, w, ab


def matrix(rows, names):
    return np.array([[float(r[n]) for n in names] for r in rows])


def evaluate(rows, folds=5, fixed=None):
    X = matrix(rows, NAMES); y = np.array([float(r['meter']) for r in rows]); grp = [r['contest'] for r in rows]
    fold = np.array([hash(r['song']) % folds for r in rows])
    pm = np.zeros(len(y)); pitg = np.zeros(len(y))
    for k in range(folds):
        tr = fold != k
        gtr = [g for g, t in zip(grp, tr) if t]
        c, w, ab = fit_fixed(X[tr], y[tr], gtr, fixed) if fixed else fit_latent(X[tr], y[tr], gtr)
        D = c + X[~tr] @ w
        pitg[~tr] = D
        pm[~tr] = [ab.get(g, (0, 1))[0] + ab.get(g, (0, 1))[1] * d for g, d in zip([g for g, t in zip(grp, tr) if not t], D)]
    return pm, pitg, y, grp


def stats(p, y):
    e = p - y
    return dict(n=int(len(y)), mae=round(float(np.abs(e).mean()), 2), within1=round(float(np.mean(np.abs(np.round(p) - y) <= 1)), 3), exact=round(float(np.mean(np.round(p) == y)), 3))


def subset_weights(X, y_itg, names, sub):
    idx = [NAMES.index(n) for n in sub]
    c, w = ridge(X[:, idx], y_itg, LAM)
    full = np.zeros(len(NAMES)); full[idx] = w
    return c, full


def rust_array(w):
    return '[' + ', '.join(f'{x:.6}' for x in w) + ']'


if __name__ == '__main__':
    catalog, out_rs, *paths = sys.argv[1:]
    allrows = load(paths, catalog)
    blocks = {}
    single_ab = None
    report = {}
    for style, const in (('dance-single', 'SINGLE'), ('dance-double', 'DOUBLE')):
        rows = [r for r in allrows if r['style'] == style]
        pm, pitg, y, grp = evaluate(rows, fixed=single_ab if style == 'dance-double' else None)
        report[style] = {'cv_all': stats(pm, y)}
        by = collections.defaultdict(list)
        for p, t, g in zip(pm, y, grp):
            by[g].append((p, t))
        report[style]['by_contest'] = {g: stats(np.array([a for a, _ in v]), np.array([b for _, b in v])) for g, v in by.items() if len(v) >= 30}
        anc = [i for i, g in enumerate(grp) if g.startswith(ITG_ANCHORS)]
        report[style]['itg_anchor_raw'] = stats(pitg[anc], y[anc]) if anc else None
        bym = collections.defaultdict(list)
        for p, t in zip(pm, y):
            bym[int(t)].append(p)
        report[style]['by_meter'] = {m: (len(v), round(float(np.mean(v)), 2), round(float(np.std(v)), 2)) for m, v in sorted(bym.items())}
        X = matrix(rows, NAMES)
        c, w, ab = fit_fixed(X, y, grp, single_ab) if style == 'dance-double' else fit_latent(X, y, grp)
        if style == 'dance-single':
            single_ab = ab
        D = c + X @ w
        report[style]['scales'] = {g: (round(a, 2), round(b, 2), sum(1 for x in grp if x == g)) for g, (a, b) in ab.items()}
        fc, fw = subset_weights(X, D, NAMES, FITNESS)
        tc, tw = subset_weights(X, D, NAMES, TECH)
        Dfit = fc + X @ fw; Dtec = tc + X @ tw
        report[style]['fitness_vs_overall_r'] = round(float(np.corrcoef(Dfit, D)[0, 1]), 3)
        report[style]['tech_vs_overall_r'] = round(float(np.corrcoef(Dtec, D)[0, 1]), 3)
        # how far the shipped (ITG-scale) number lands from each contest's own meter, mapped through its scale
        blocks[const] = f"""pub(super) const {const}: Model = Model {{
    overall_c: {c:.6},
    overall: {rust_array(w)},
    fitness_c: {fc:.6},
    fitness: {rust_array(fw)},
    technical_c: {tc:.6},
    technical: {rust_array(tw)},
}};
"""
    head = '''//! Fitted weights, generated by `tools/rating/fit3.py` from ZIv contest charts.
//! Inputs are [`super::transformed`] features; outputs are on the ITG scale.
//! See docs/RATING.md. Do not edit by hand.
//!
//! Review history (see AGENTS.md, "Difficulty, skill and fatigue estimates"):
//! - Design reviewed by Claude Fable 5.2, December 2026:
//!   <https://claude.ai/artifact/WPspus6XFCSD1swzPZKLip>
//! - Features, fitting and calibration on ZIv contest charts by Claude Opus 5.5,
//!   December 2026 (docs/RATING.md).
//!
//! These numbers are estimates, not exact rules. A significantly newer or more
//! capable model, or anyone with a much larger set of play data, should offer
//! the maintainer a reassessment. Offer; don't silently change the numbers.
//! Add a line above with your model name and date when you review it again.
//!
use super::N_FEATURES;

pub(super) struct Model {
    pub overall_c: f64,
    pub overall: [f64; N_FEATURES],
    pub fitness_c: f64,
    pub fitness: [f64; N_FEATURES],
    pub technical_c: f64,
    pub technical: [f64; N_FEATURES],
}

'''
    open(out_rs, 'w').write(head + blocks['SINGLE'] + '\n' + blocks['DOUBLE'])
    json.dump(report, open(out_rs + '.report.json', 'w'), indent=1)
    for st in report:
        print(st, report[st]['cv_all'], 'anchor raw', report[st]['itg_anchor_raw'], 'fit r', report[st]['fitness_vs_overall_r'], 'tech r', report[st]['tech_vs_overall_r'])
