"""Fit StepStream's chart rating on officially rated charts only.

Training data: In The Groove 1 and 2 (the ITG scale itself), DDR A-era songs
on the modern 1-19 scale (Pack 1148) and DDR SuperNOVA (old 1-10 scale).
Community packs are not used for training (their meters are unreliable); they
can be scored as an out-of-sample check.

The model, in three layers:

1. Every row of steps gets a cost (a single step costs 1):
       + J0 + J * exp(-gap_since_last_jump / TAU)   for a jump
       + H                                           for a hand (3+ panels)
       + X  crossover, + K jack, + S step while a hold is down,
       + Q  12th/24th/32nd+ rhythm.
   Spaced-out jumps cost about 1 + J0; jumps close together cost up to 1 + J0 + J.
2. The chart's load per second is measured like step density: busiest 2, 8
   and 32 seconds, 50th/90th percentile over 4-second windows, average; plus
   length and a few timing measures. All densities are logs.
3. A linear formula maps those to the ITG scale.

The costs (layer 1) are learned by Nelder-Mead on cross-validated error, the
formula (layer 3) by ridge regression inside each evaluation. DDR A meters are
mapped to ITG by a monotone table learned jointly (each DDR level gets the ITG
value that fits its charts best); SuperNOVA by a straight line. ITG charts are
used as they are, so the output scale is ITG's.

A gradient-boosted tree model over the same and older measurements is trained
as a benchmark: if it does much better, the formula is leaving accuracy on the
table.

Usage: official.py official-rows.jsonl [--style dance-single|dance-double]
                   [--eval ziv-rows.jsonl ziv-catalog.json] [--out params.json]
"""
import sys, json, math, collections, re, argparse, time
import numpy as np
import warnings
warnings.simplefilter("ignore", np.exceptions.RankWarning) if hasattr(np, "exceptions") else None

ITG = ('In The Groove', 'In The Groove 2')
DDRA = 'Pack 1148'
SN = 'DDR SuperNOVA'
SAME_ROW = 0.004
WINDOWS = (2.0, 8.0, 32.0)


# ---------------------------------------------------------------- loading

def quant(beat):
    frac = beat % 1.0
    for d, name in ((1, 4), (2, 8), (3, 12), (4, 16), (6, 24), (8, 32)):
        x = frac * d
        if abs(x - round(x)) < 0.02:
            return name
    return 64


def popcount(x):
    return bin(x).count('1')


def feet(t, cols, ncol):
    """Port of rating::feet: per-row crossover and jack flags."""
    n = len(t)
    cross = np.zeros(n); jack = np.zeros(n)
    last_foot = None; last_col = None; last_t = -10.0
    pos_l, pos_r = 0, ncol - 1
    half = ncol / 2
    for i in range(n):
        gap = t[i] - last_t
        c = cols[i]
        if popcount(c) >= 2:
            last_foot = None; last_col = None; last_t = t[i]
            pos_l = (c & -c).bit_length() - 1
            pos_r = c.bit_length() - 1
            continue
        c = c.bit_length() - 1
        if last_foot is not None and gap <= 0.6:
            if c == last_col:
                jack[i] = 1; left = last_foot
            else:
                left = not last_foot
                other = pos_r if left else pos_l
                if ((left and c > other) or (not left and c < other)) and (ncol != 4 or c in (0, 3)):
                    cross[i] = 1
        else:
            if c == last_col and gap <= 0.6:
                jack[i] = 1
            if c < half - 0.5:
                left = True
            elif c > half - 0.5:
                left = False
            else:
                left = pos_l != c
        if left:
            pos_l = c
        else:
            pos_r = c
        last_foot = left; last_col = c; last_t = t[i]
    return cross, jack


def chart_arrays(j):
    rows = j['rows']
    t = np.array([r[0] for r in rows]); cols = [int(r[2]) for r in rows]
    beat = [r[1] for r in rows]
    np_ = np.array([popcount(c) for c in cols])
    cross, jack = feet(t, cols, j['columns'])
    holdstep = np.zeros(len(t))
    active = []
    for i, r in enumerate(rows):
        active = [(c, te) for c, te in active if te > r[0] + SAME_ROW]
        held = 0
        for c, _ in active:
            held |= 1 << c
        if active and cols[i] & ~held:
            holdstep[i] = 1
        active += [(c, te) for c, te in r[3]]
    q = np.array([quant(b) for b in beat])
    odd = ((q == 12) | (q == 24) | (q >= 32)).astype(float)
    # time since the previous jump (rows of 2+ panels), for jump rows
    djump = np.full(len(t), 99.0)
    last = None
    for i in range(len(t)):
        if np_[i] >= 2:
            if last is not None:
                djump[i] = t[i] - last
            last = t[i]
    gaps = np.diff(t)
    gaps = gaps[gaps > 0]
    if len(gaps) > 2:
        lg = np.log(np.clip(gaps, 0.03, 2.0))
        gap_change = float(np.mean(np.abs(np.diff(lg)) > 0.3))
    else:
        gap_change = 0.0
    dur = max(t[-1] - t[0], 1.0)
    if len(gaps):
        speed = [math.log(max(np.percentile(gaps, 5), 0.02)), float(np.mean(gaps < 0.150))]
        run = best = 0.0
        for g in gaps:
            run = run + g if g < 0.2 else 0.0
            best = max(best, run)
        speed.append(math.log(max(best, 1.0)))
    else:
        speed = [0.0, 0.0, 0.0]
    return dict(speed=speed, t=t, jump=(np_ == 2).astype(float), hand=(np_ >= 3).astype(float), cross=cross, jack=jack,
                holdstep=holdstep, odd=odd, djump=djump, dur=dur, mines=len(j['mines']) / dur,
                bpm=j['bpm_changes'], stops=j['stops'], warps=j['warps'], gap_change=gap_change)


SYNTH = [  # name, bpm, rows per measure, pattern (bit per panel)
    ('quarters 120', 120, 4, [1, 8, 2, 4]), ('8ths 120', 120, 8, [1, 8, 2, 4]), ('8ths 150', 150, 8, [1, 8, 2, 4]),
    ('8ths 150 jump/2 measures', 150, 8, [9] + [8, 2, 4, 1, 8, 2, 4] * 2 + [8]), ('8ths 150 jump/beat', 150, 8, [9, 2, 6, 1]),
    ('8ths 150 all jumps', 150, 8, [9, 6]), ('8ths 150 crossovers', 150, 8, [1, 2, 8, 2]),
    ('16ths 120', 120, 16, [1, 8, 2, 4]), ('16ths 140', 140, 16, [1, 8, 2, 4]), ('16ths 160', 160, 16, [1, 8, 2, 4]),
    ('16ths 180', 180, 16, [1, 8, 2, 4]), ('16ths 200', 200, 16, [1, 8, 2, 4]),
    ('16ths 160 jump/beat', 160, 16, [9, 2, 4, 8, 3, 4, 8, 1, 12, 1, 2, 8, 6, 1, 8, 2]),
]


def synth_charts(breaks):
    """Made-up 100 s charts. breaks: play 8 measures, rest 4 (like a real chart) instead of nonstop."""
    out = []
    for name, bpm, per, pat in SYNTH:
        rows, k, beat = [], 0, 0.0
        measures = int(100 * bpm / 240)
        for m in range(measures):
            rest = breaks and m % 12 >= 8
            for i in range(per):
                b = m * 4 + i * 4 / per
                if not rest:
                    rows.append([b * 60 / bpm, b, pat[k % len(pat)], []]); k += 1
        a = chart_arrays(dict(rows=rows, columns=4, mines=[], bpm_changes=0, stops=0, warps=0))
        a.update(pack='synthetic', song=name, diff='x', meter=1, file=name + (' (breaks)' if breaks else ''))
        out.append(a)
    return out


def song_key(file):
    return re.split(r'[\\/]', file)[0].strip().lower()


def load(path, style, catalog=None):
    cat = {}
    if catalog:
        cat = {str(r['id']): r['contest'] for r in json.load(open(catalog, encoding='utf-8-sig'))}
    charts = []
    seen = set()
    for line in open(path, encoding='utf-8'):
        j = json.loads(line)
        if j['style'] != style or not (1 <= j['meter'] <= 25):
            continue
        src = j['src'].replace('\\', '/').rstrip('/').rsplit('/', 1)[-1]
        sid = re.split(r'[\\/]', j['file'])[-1].split('.')[0]
        pack = cat.get(sid, src)
        key = (pack, song_key(j['file']), j['diff'], j['meter'])
        if key in seen:
            continue
        seen.add(key)
        a = chart_arrays(j)
        a.update(pack=pack, song=song_key(j['file']) if not cat else sid, diff=j['diff'], meter=j['meter'], file=j['file'])
        charts.append(a)
    return charts


class Bank:
    """All charts' rows concatenated, so costs and windows are vectorised."""

    def __init__(self, charts):
        self.charts = charts
        self.n = np.array([len(c['t']) for c in charts])
        self.start = np.concatenate([[0], np.cumsum(self.n)[:-1]])
        off = np.repeat(np.arange(len(charts)) * 1e5, self.n)
        cat = lambda k: np.concatenate([c[k] for c in charts])
        self.t_local = cat('t')
        self.t = self.t_local + off
        for k in ('jump', 'hand', 'cross', 'jack', 'holdstep', 'odd', 'djump'):
            setattr(self, k, cat(k))
        self.dur = np.array([c['dur'] for c in charts])
        self.t0 = np.array([c['t'][0] for c in charts])
        # 1 s bins
        self.nb = np.ceil(self.dur).astype(int) + 1
        self.bstart = np.concatenate([[0], np.cumsum(self.nb)[:-1]])
        cid = np.repeat(np.arange(len(charts)), self.n)
        self.cid = cid
        self.bin = self.bstart[cid] + np.minimum((self.t_local - self.t0[cid]).astype(int), self.nb[cid] - 1)
        self.win_j = {w: np.searchsorted(self.t, self.t - w - 1e-9, 'left') for w in WINDOWS}
        # 4 s smoothed bins: valid where the window stays inside the chart
        nbt = self.nb.sum()
        bcid = np.repeat(np.arange(len(charts)), self.nb)
        bpos = np.arange(nbt) - self.bstart[bcid]
        self.bvalid = (bpos + 4 <= self.nb[bcid]) | (self.nb[bcid] < 4)
        self.bcid = bcid
        self.extra = np.array([c['speed'] + [math.log1p(10 * c['mines']), c['gap_change'], math.log1p(c['bpm']), math.log1p(c['stops'])] for c in charts])

    def cost(self, th):
        J0, J, TAU, H, X, K, S, Q = th
        return (1 + self.jump * (J0 + J * np.exp(-self.djump / TAU)) + self.hand * H
                + self.cross * X + self.jack * K + self.holdstep * S + self.odd * Q)

    def load_features(self, c):
        C = np.concatenate([[0], np.cumsum(c)])
        out = []
        idx = np.arange(len(c))
        for w in WINDOWS:
            s = C[idx + 1] - C[self.win_j[w]]
            out.append(np.maximum.reduceat(s, self.start) / w)
        bins = np.bincount(self.bin, weights=c, minlength=self.nb.sum())
        B = np.concatenate([[0], np.cumsum(bins)])
        nbt = len(bins)
        i = np.arange(nbt)
        sm = (B[np.minimum(i + 4, nbt)] - B[i]) / 4
        sm = np.where(self.nb[self.bcid] < 4, bins, sm)
        v = sm[self.bvalid]; vc = self.bcid[self.bvalid]
        order = np.lexsort((v, vc))
        v = v[order]
        cnt = np.bincount(vc, minlength=len(self.n)); st = np.concatenate([[0], np.cumsum(cnt)[:-1]])
        for p in (0.5, 0.9):
            pos = st + p * (cnt - 1)
            lo = np.floor(pos).astype(int); hi = np.ceil(pos).astype(int)
            out.append(v[lo] + (v[hi] - v[lo]) * (pos - lo))
        tot = np.add.reduceat(c, self.start)
        out.append(tot / self.dur)
        F = np.log(np.maximum(np.array(out).T, 0.05))
        return F

    def busiest(self, c, secs):
        """Most load in any `secs` seconds, per second."""
        C = np.concatenate([[0], np.cumsum(c)])
        j = np.searchsorted(self.t, self.t - secs - 1e-9, 'left')
        return np.maximum.reduceat(C[1:] - C[j], self.start) / secs

    def features(self, th, cols=None):
        F = self.load_features(self.cost(th))
        # curvature: difficulty is not linear in log density at both ends
        F = np.hstack([F, F ** 2, np.log(self.dur)[:, None], self.extra,
                       (F[:, 5] - F[:, 4])[:, None], (F[:, 0] - F[:, 4])[:, None]])
        return F if cols is None else F[:, cols]

    def pattern_share(self, th):
        """Share of the chart's load that comes from patterns (not plain steps), and of off-beat rows."""
        c = self.cost(th)
        tot = np.add.reduceat(c, self.start)
        return np.column_stack([1 - self.n / tot, np.add.reduceat(self.odd, self.start) / self.n])


FEAT = ['log_peak2', 'log_peak8', 'log_peak32', 'log_p50', 'log_p90', 'log_avg', 'log_peak2_sq', 'log_peak8_sq', 'log_peak32_sq', 'log_p50_sq', 'log_p90_sq', 'log_avg_sq', 'log_dur', 'log_gap_p5', 'fast150', 'log_longest_stream', 'mines', 'gap_change', 'log_bpm_changes', 'log_stops', 'log_avg_rel', 'log_peak2_rel']


# ---------------------------------------------------------------- fitting

def ridge(X, y, lam, wt=None):
    mu, sd = X.mean(0), X.std(0) + 1e-9
    Z = np.hstack([(X - mu) / sd, np.ones((len(X), 1))])
    W = np.ones(len(y)) if wt is None else wt
    I = np.eye(Z.shape[1]); I[-1, -1] = 0
    w = np.linalg.solve((Z * W[:, None]).T @ Z + lam * I, (Z * W[:, None]).T @ y)
    raw = w[:-1] / sd
    return w[-1] - (raw * mu).sum(), raw


def pava(y, w):
    """Pool-adjacent-violators: increasing fit."""
    blocks = [[v, wt, 1] for v, wt in zip(y, w)]
    out = []
    for b in blocks:
        out.append(b)
        while len(out) > 1 and out[-2][0] > out[-1][0]:
            v2, w2, n2 = out.pop(); v1, w1, n1 = out.pop()
            out.append([(v1 * w1 + v2 * w2) / (w1 + w2), w1 + w2, n1 + n2])
    res = []
    for v, _, n in out:
        res += [v] * n
    return np.array(res)


class Targets:
    """Meters -> ITG-scale targets: ITG as is, DDR A by a monotone table, SuperNOVA linear."""

    def __init__(self, charts):
        self.pack = np.array([c['pack'] for c in charts])
        self.meter = np.array([float(c['meter']) for c in charts])
        self.is_itg = np.isin(self.pack, ITG)
        self.is_ddr = self.pack == DDRA
        self.is_sn = self.pack == SN
        self.table = {m: max(1.0, m / 1.5) for m in range(1, 26)}
        self.sn = (0.0, 1.0)  # meter = a + b * ITG

    def y(self):
        y = self.meter.copy()
        y[self.is_ddr] = [self.table[int(m)] for m in self.meter[self.is_ddr]]
        a, b = self.sn
        y[self.is_sn] = (self.meter[self.is_sn] - a) / b
        return y

    def update(self, D, mask):
        """Learn DDR A level -> ITG value in the calibration direction: the
        meter is regressed on the ITG prediction (binned, made monotone), then
        inverted. Regressing the other way would shrink the table a little on
        every pass."""
        m = mask & self.is_ddr
        d, y = D[m], self.meter[m]
        edges = np.quantile(d, np.linspace(0, 1, 21))
        b = np.clip(np.searchsorted(edges, d, 'right') - 1, 0, 19)
        xs = np.array([d[b == k].mean() for k in range(20) if (b == k).any()])
        ys = np.array([y[b == k].mean() for k in range(20) if (b == k).any()])
        ns = np.array([(b == k).sum() for k in range(20) if (b == k).any()])
        ys = pava(ys, ns)
        ys = ys + np.arange(len(ys)) * 1e-6
        slope = 1.5
        for L in range(1, 26):
            if L < ys[0]:
                self.table[L] = float(xs[0] - (ys[0] - L) / slope)
            elif L > ys[-1]:
                self.table[L] = float(xs[-1] + (L - ys[-1]) / slope)
            else:
                self.table[L] = float(np.interp(L, ys, xs))
        m = mask & self.is_sn
        if m.sum() >= 10:
            b, a = np.polyfit(D[m], self.meter[m], 1)
            self.sn = (a, max(b, 0.3))


def fit_formula(F, tg, mask, lam=1.0, iters=6):
    for _ in range(iters):
        y = tg.y()
        c, w = ridge(F[mask], y[mask], lam)
        D = c + F @ w
        tg.update(D, mask)
    y = tg.y()
    c, w = ridge(F[mask], y[mask], lam)
    return c, w


def folds_of(charts, k=5):
    songs = sorted(set(c['song'] for c in charts))
    rng = np.random.default_rng(7)
    perm = {s: i % k for i, s in enumerate(rng.permutation(songs))}
    return np.array([perm[c['song']] for c in charts])


def cv(F, charts, fold, lam=1.0, k=5):
    """Cross-validated predictions (ITG scale) and the final table."""
    D = np.zeros(len(charts))
    tg_all = Targets(charts)
    for f in range(k):
        tg = Targets(charts)
        tr = fold != f
        c, w = fit_formula(F, tg, tr, lam)
        D[~tr] = c + F[~tr] @ w
    tg_all = Targets(charts)
    fit_formula(F, tg_all, np.ones(len(charts), bool), lam)
    return D, tg_all


def score(D, tg, mask=None):
    """Per pack: mean error and within-1 against the meter in its own scale."""
    D = np.maximum(D, 1.0)
    out = {}
    y = tg.y()
    for name, m in (('ITG', tg.is_itg), ('DDR A', tg.is_ddr), ('SuperNOVA', tg.is_sn)):
        if mask is not None:
            m = m & mask
        if not m.any():
            continue
        if name == 'ITG':
            pm = D[m]
        elif name == 'DDR A':
            # predicted DDR level: nearest table level
            levels = np.array(sorted(tg.table)); vals = np.array([tg.table[L] for L in levels])
            pm = np.interp(D[m], vals, levels)
        else:
            a, b = tg.sn; pm = a + b * D[m]
        e = pm - tg.meter[m]
        out[name] = dict(n=int(m.sum()), mae=round(float(np.abs(e).mean()), 3), within1=round(float(np.mean(np.abs(np.round(pm) - tg.meter[m]) <= 1)), 3),
                         exact=round(float(np.mean(np.round(pm) == tg.meter[m])), 3), itg_mae=round(float(np.abs(D[m] - y[m]).mean()), 3))
    return out


def objective(D, tg):
    D = np.maximum(D, 1.0)
    y = np.maximum(tg.y(), 1.0)
    return float(np.mean([np.abs(D - y)[m].mean() for m in (tg.is_itg, tg.is_ddr) if m.any()]))


THETA0 = np.array([0.5, 1.0, 0.5, 1.0, 0.5, 0.5, 0.3, 0.3])
THETA_NAMES = ['J0', 'J', 'TAU', 'H', 'X', 'K', 'S', 'Q']


def nelder_mead(f, x0, step=0.4, iters=160):
    n = len(x0)
    pts = [x0] + [x0 + step * np.eye(n)[i] for i in range(n)]
    vals = [f(p) for p in pts]
    for it in range(iters):
        o = np.argsort(vals); pts = [pts[i] for i in o]; vals = [vals[i] for i in o]
        cen = np.mean(pts[:-1], 0)
        xr = cen + (cen - pts[-1]); fr = f(xr)
        if fr < vals[0]:
            xe = cen + 2 * (cen - pts[-1]); fe = f(xe)
            pts[-1], vals[-1] = (xe, fe) if fe < fr else (xr, fr)
        elif fr < vals[-2]:
            pts[-1], vals[-1] = xr, fr
        else:
            xc = cen + 0.5 * (pts[-1] - cen); fc = f(xc)
            if fc < vals[-1]:
                pts[-1], vals[-1] = xc, fc
            else:
                for i in range(1, n + 1):
                    pts[i] = pts[0] + 0.5 * (pts[i] - pts[0]); vals[i] = f(pts[i])
    i = int(np.argmin(vals))
    return pts[i], vals[i]


def to_theta(u):
    # log-parametrised so every cost stays positive
    return np.exp(u)


# ---------------------------------------------------------------- benchmark: gradient boosting

def gbm_fit(X, y, rounds=400, lr=0.04, depth=3, bins=24, sub=0.8, seed=1):
    rng = np.random.default_rng(seed)
    qs = [np.unique(np.quantile(X[:, j], np.linspace(0, 1, bins + 1)[1:-1])) for j in range(X.shape[1])]
    Xb = np.stack([np.searchsorted(q, X[:, j]) for j, q in enumerate(qs)], 1)
    base = y.mean(); pred = np.full(len(y), base); trees = []

    def grow(idx, r, d):
        if d == depth or len(idx) < 20:
            return ('leaf', r[idx].mean())
        best = None
        for j in range(X.shape[1]):
            xb = Xb[idx, j]
            s = np.bincount(xb, weights=r[idx], minlength=bins); n = np.bincount(xb, minlength=bins).astype(float)
            cs, cn = np.cumsum(s), np.cumsum(n)
            ts, tn = cs[-1], cn[-1]
            ok = (cn >= 8) & (tn - cn >= 8)
            gain = np.where(ok, cs ** 2 / np.maximum(cn, 1) + (ts - cs) ** 2 / np.maximum(tn - cn, 1), -1)
            k = int(np.argmax(gain))
            if gain[k] > 0 and (best is None or gain[k] > best[0]):
                best = (gain[k], j, k)
        if best is None:
            return ('leaf', r[idx].mean())
        _, j, k = best
        L = idx[Xb[idx, j] <= k]; R = idx[Xb[idx, j] > k]
        return ('split', j, k, grow(L, r, d + 1), grow(R, r, d + 1))

    def apply(tree, xb):
        out = np.zeros(len(xb))
        def go(node, idx):
            if node[0] == 'leaf':
                out[idx] = node[1]; return
            _, j, k, l, rr = node
            go(l, idx[xb[idx, j] <= k]); go(rr, idx[xb[idx, j] > k])
        go(tree, np.arange(len(xb)))
        return out

    for _ in range(rounds):
        r = y - pred
        idx = np.where(rng.random(len(y)) < sub)[0]
        tree = grow(idx, r, 0)
        pred += lr * apply(tree, Xb)
        trees.append(tree)

    def predict(Xn):
        xb = np.stack([np.searchsorted(q, Xn[:, j]) for j, q in enumerate(qs)], 1)
        return base + lr * sum(apply(t, xb) for t in trees)
    return predict


# ---------------------------------------------------------------- main

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('rows')
    ap.add_argument('--style', default='dance-single')
    ap.add_argument('--eval', nargs=2)
    ap.add_argument('--out')
    ap.add_argument('--iters', type=int, default=160)
    ap.add_argument('--theta')
    ap.add_argument('--fix', default='', help='costs held fixed, e.g. H=3 (hands are too rare in official charts to learn their cost)')
    ap.add_argument('--select', action='store_true', help='greedy forward feature selection under CV, then stop')
    ap.add_argument('--use', help='comma-separated feature names to keep (default: all)')
    ap.add_argument('--old', nargs='*', help='rate_dump CSVs of the same charts: old rater baseline and GBM inputs')
    a = ap.parse_args()
    t0 = time.time()
    cols = [FEAT.index(x) for x in a.use.split(',')] if a.use else None
    names = [FEAT[i] for i in cols] if cols else FEAT
    charts = load(a.rows, a.style)
    bank = Bank(charts)
    fold = folds_of(charts)
    print(f'{a.style}: {len(charts)} charts', collections.Counter(c["pack"] for c in charts), f'{time.time()-t0:.1f}s', flush=True)

    plain = np.array([0, 0, 1, 0, 0, 0, 0, 0.0])
    plain[2] = 1.0
    for name, th in (('plain steps (all costs 0)', np.array([0, 0, 1, 0, 0, 0, 0, 0.0])), ('start', THETA0)):
        D, tg = cv(bank.features(th), charts, fold)
        print(name, round(objective(D, tg), 3), score(D, tg), flush=True)

    if a.theta:
        th = np.array(json.loads(a.theta))
    else:
        evals = [0]
        fixed = {THETA_NAMES.index(k): float(v) for k, v in (x.split('=') for x in a.fix.split(',') if x)}

        def fix(th):
            for i, v in fixed.items():
                th[i] = v
            return th

        def f(u):
            evals[0] += 1
            th = fix(to_theta(u))
            if th[2] > 5:
                return 9.0
            D, tg = cv(bank.features(th, cols), charts, fold)
            return objective(D, tg)
        u, v = nelder_mead(f, np.log(THETA0), iters=a.iters)
        th = fix(to_theta(u))
        print(f'learned in {evals[0]} evaluations, {time.time()-t0:.0f}s', flush=True)
    print('costs', {k: round(float(x), 3) for k, x in zip(THETA_NAMES, th)})
    F = bank.features(th, cols)
    if a.select:
        chosen, left = [], list(range(len(FEAT)))
        while left:
            best = None
            for j in left:
                D, tg = cv(F[:, chosen + [j]], charts, fold)
                o = objective(D, tg)
                if best is None or o < best[0]:
                    best = (o, j, score(D, tg))
            chosen.append(best[1]); left.remove(best[1])
            print(f'+{FEAT[best[1]]:20} CV {best[0]:.3f}  ITG mae {best[2]["ITG"]["mae"]}  DDR mae {best[2]["DDR A"]["mae"]}', flush=True)
        return
    D, tg = cv(F, charts, fold)
    print('CV objective', round(objective(D, tg), 3))
    print('CV', json.dumps(score(D, tg)))
    c, w = fit_formula(F, tg, np.ones(len(charts), bool))
    print('formula: ITG =', round(float(c), 4), ' '.join(f'{x:+.4f}*{n}' for x, n in zip(w, names)))
    Dall = c + F @ w
    plain = np.array([0, 0, 1, 0, 0, 0, 0, 0.0])
    Ff = bank.features(plain, cols)
    fc, fw = ridge(Ff, Dall, 1.0)
    TECH = ['log_peak2', 'log_peak2_sq', 'log_gap_p5', 'mines', 'gap_change', 'log_bpm_changes', 'log_stops']
    # Technical: bursts and speed of the plain steps, plus how much of the load is patterns
    Ft = np.hstack([bank.features(plain, [FEAT.index(x) for x in TECH]), bank.pattern_share(th)])
    tc, tw = ridge(Ft, Dall, 1.0)
    Df, Dt = fc + Ff @ fw, tc + Ft @ tw
    print('fitness (plain steps, same terms): r vs overall %.3f, sd diff %.2f' % (np.corrcoef(Df, Dall)[0, 1], np.std(Df - Dall)))
    print('technical (bursts, speed, pattern share): r vs overall %.3f, sd diff %.2f' % (np.corrcoef(Dt, Dall)[0, 1], np.std(Dt - Dall)))
    print('DDR A -> ITG table', {k: round(v, 2) for k, v in sorted(tg.table.items()) if k <= 19})
    print('SuperNOVA meter = %.2f + %.2f * ITG' % tg.sn)

    # The rater's hard section bonus (rating::hard_section_bonus) sits on top of
    # the fit: how far the hardest 12 s, rated as a steady chart, stand above
    # the chart, and what the bonus does to the fit against official meters.
    if all(k in names for k in ('log_p90', 'log_p90_sq', 'log_gap_p5', 'mines')):
        wn = dict(zip(names, w))
        x = np.log(np.maximum(bank.busiest(bank.cost(th), 12.0), 0.05))
        sec = c + wn['log_p90'] * x + wn['log_p90_sq'] * x * x + F[:, names.index('log_gap_p5')] * wn['log_gap_p5'] + F[:, names.index('mines')] * wn['mines']
        gap = sec - np.maximum(Dall, 1.0)
        t0 = 1.2 if a.style == 'dance-double' else 0.7
        bonus = 0.8 * np.maximum(gap - t0, 0)
        print('hard section gap percentiles 50/90/95/99', np.percentile(gap, [50, 90, 95, 99]).round(2),
              f'bonus over {t0}: {np.mean(bonus > 0.1):.1%} of charts move by more than 0.1')
        print('CV with the bonus', json.dumps(score(np.maximum(D, 1.0) + bonus, tg)))

    # whole-pack holdouts: ITG 1 and ITG 2 each left out entirely
    for hold in ITG:
        tr = np.array([c['pack'] != hold for c in charts])
        tgh = Targets(charts)
        ch, wh = fit_formula(F, tgh, tr)
        Dh = ch + F @ wh
        m = ~tr
        e = Dh[m] - tgh.meter[m]
        print(f'held out {hold}: n={m.sum()} mae={np.abs(e).mean():.3f} within1={np.mean(np.abs(np.round(Dh[m]) - tgh.meter[m]) <= 1):.3f} bias={e.mean():+.2f}')

    # by level, binned by prediction (calibration) and by meter
    y = tg.y()
    for name, m in (('ITG', tg.is_itg), ('DDR A', tg.is_ddr)):
        bp = collections.defaultdict(list)
        for p, t in zip(D[m], y[m]):
            bp[int(round(p))].append(t)
        print(f' {name} mean target by rounded prediction:', ' '.join(f'{k}:{np.mean(v):.1f}({len(v)})' for k, v in sorted(bp.items())))

    # baseline: the current shipped rater (trained on ZIv contests) on the same charts, same mapping style
    Xg = np.hstack([bank.features(th), bank.features(np.array([0, 0, 1, 0, 0, 0, 0, 0.0]))[:, :6], bank.pattern_share(th)])
    if a.old:
        import csv
        old = {}
        for pth in a.old:
            for r in csv.DictReader(open(pth, encoding='utf-8')):
                src = r['src'].replace('\\', '/').rstrip('/').rsplit('/', 1)[-1]
                old[(src, r['file'], r['style'], r['diff'], int(r['meter']))] = r
        keys = [(ch['pack'], ch['file'], a.style, ch['diff'], ch['meter']) for ch in charts]
        hit = [k in old for k in keys]
        print('old rater rows matched', sum(hit), 'of', len(keys))
        hit = np.array(hit)
        Do = np.array([float(old[k]['overall']) if h else 0.0 for k, h in zip(keys, hit)])
        tgo = Targets(charts)
        for _ in range(3):
            tgo.update(Do, hit)
        print('OLD rater on matched charts (trained on ZIv, not these packs)', json.dumps(score(Do, tgo, hit)))
        print('NEW formula on the same charts (CV)', json.dumps(score(D, tg, hit)))
    Dg = np.zeros(len(charts))
    for k in range(5):
        tr = fold != k
        pred = gbm_fit(Xg[tr], y[tr])
        Dg[~tr] = pred(Xg[~tr])
    print('GBM benchmark CV', round(objective(Dg, tg), 3), json.dumps(score(Dg, tg)))

    # residual check: which patterns are still mispriced
    res = y - D
    pats = {k: np.add.reduceat(getattr(bank, k), bank.start) / bank.dur for k in ('jump', 'hand', 'cross', 'jack', 'holdstep', 'odd')}
    print('residual corr', {k: round(float(np.corrcoef(v, res)[0, 1]), 3) for k, v in pats.items()})
    worst = np.argsort(-np.abs(res))[:12]
    for i in worst:
        ch = charts[i]
        print(f'  {res[i]:+.2f} {ch["pack"][:14]:14} {ch["diff"]:9} m={ch["meter"]:2} pred={D[i]:.1f} {ch["file"][:50]}')

    if a.eval:
        ev = load(a.eval[0], a.style, a.eval[1])
        eb = Bank(ev)
        De = c + eb.features(th, cols) @ w
        groups = collections.defaultdict(list)
        for d, ch in zip(De, ev):
            groups[ch['pack']].append((d, ch['meter']))
        tot = []
        for g in sorted(groups):
            if not re.search(r'Battle Royale 201[789]', g):
                continue
            p = np.array([x for x, _ in groups[g]]); m = np.array([x for _, x in groups[g]])
            tot += list(zip(p, m))
            print(f' eval {g}: n={len(m)} mae={np.abs(p - m).mean():.2f} within1={np.mean(np.abs(np.round(p) - m) <= 1):.3f} bias={np.mean(p - m):+.2f}')
        if tot:
            p = np.array([x for x, _ in tot]); m = np.array([x for _, x in tot])
            print(f' eval classic-scale BR 2017-19 total: n={len(m)} mae={np.abs(p - m).mean():.2f} within1={np.mean(np.abs(np.round(p) - m) <= 1):.3f}')

    for breaks in (False, True):
        sc = synth_charts(breaks)
        sb = Bank(sc)
        Ds = c + sb.features(th, cols) @ w
        print('synthetic' + (' with breaks (8 measures on, 4 off)' if breaks else ' nonstop') + ': ' + '; '.join(f'{ch["song"]} {d:.1f}' for ch, d in zip(sc, Ds)))

    if a.out:
        json.dump(dict(style=a.style, theta=dict(zip(THETA_NAMES, map(float, th))), c=float(c), w=dict(zip(names, map(float, w))),
                       fitness_c=float(fc), fitness=dict(zip(names, map(float, fw))),
                       technical_c=float(tc), technical=dict(zip(TECH + ['pattern_share', 'odd_share'], map(float, tw))),
                       ddr_table={int(k): v for k, v in tg.table.items()}, sn=tg.sn, cv=score(D, tg)), open(a.out, 'w'), indent=1)


if __name__ == '__main__':
    main()
