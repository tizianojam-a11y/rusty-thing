"""splashgen.py: dal logo dell'utente alla schermata di apertura animata.

    python tools/splashgen.py                  scrive crates/rusty-ui/assets/splash.bin e assets/logo.png
    python tools/splashgen.py --look CARTELLA  salva anche un'animazione e alcuni fotogrammi

Vuole numpy e Pillow. Il logo originale è un'immagine con quadretti irregolari: qui diventa una griglia
esatta, che sullo schermo si mostra a quadretti da 3 pixel. Si toglie la R, marchio di Rust, si divide in
pezzi e i pezzi si muovono.
"""
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
FPS = 30
# Il quadro, in quadretti: 340x200 da 3 pixel. Il logo ci sta dentro a partire da (LX, LY).
W, H, LX, LY = 340, 200, 52, 8
LW, LH = 236, 184

COLORS = dict(
    ink="000000", rim="5D3B36", main="E8501A", shade="B53216", deep="941D0C", under="6E2011", dark="471006", light="F9A03F",
    bun="ED8F28", cup="E08050", cupdark="B4553A", pale="F9CE7F", crust="C16D28", brown="844420", cream="FBEBD3", chip="303036",
    pcb="0F562A", pcb2="1C7C40", dim="A9B8D8", white="FFFFFF", glow1="08302E", glow2="0E5A55", glow3="14A098", glow4="3CE6D8", glow5="C8FFFA",
)
NAMES = list(COLORS)
ID = {k: i for i, k in enumerate(NAMES)}
RGB = np.array([[int(h[i:i + 2], 16) for i in (0, 2, 4)] for h in COLORS.values()])
GLOW = [ID[f"glow{i}"] for i in range(1, 6)]
INK, MAIN, RIM = ID["ink"], ID["main"], ID["rim"]
y_, x_ = np.mgrid[0:LH, 0:LW]


def poly(points):
    im = Image.new("1", (LW, LH))
    ImageDraw.Draw(im).polygon(points, fill=1)
    return np.array(im)


def spread(mask, n=1):
    for _ in range(n):
        m = mask.copy()
        m[1:] |= mask[:-1]; m[:-1] |= mask[1:]; m[:, 1:] |= mask[:, :-1]; m[:, :-1] |= mask[:, 1:]
        mask = m
    return mask


def pieces(mask):
    """Le zone collegate di una maschera."""
    left, out = mask.copy(), []
    while left.any():
        seed = np.zeros_like(left)
        seed[np.unravel_index(left.argmax(), left.shape)] = True
        while True:
            more = spread(seed) & left
            if (more == seed).all():
                break
            seed = more
        out.append(seed)
        left &= ~seed
    return out


# --- 1. Dal logo alla griglia ------------------------------------------------------------------------
def to_grid():
    a = np.asarray(Image.open(ROOT / "assets/logo-originale.webp").convert("RGB")).astype(int)
    step, x0, y0 = 5.6, 44, 26
    out = np.zeros((LH, LW, 3), int)
    for j in range(LH):
        for i in range(LW):
            x, y = x0 + (i + .5) * step, y0 + (j + .5) * step
            p = a[int(y - 1.5):int(y + 2.5), int(x - 1.5):int(x + 2.5)].reshape(-1, 3)
            if len(p):
                # Il colore più vicino a tutti gli altri: una media sporcherebbe i bordi.
                out[j, i] = p[np.abs(p[:, None] - p[None]).sum((1, 2)).argmin()]
    return out


def nearest(px, *allowed):
    ids = np.array([ID[k] for k in allowed])
    return ids[(np.abs(px[..., None, :] - RGB[ids]) * np.array([0.9, 1.1, 0.8])).sum(-1).argmin(-1)]


BOARD = poly([(105, 74), (116, 72), (124, 71), (135, 77), (150, 80), (162, 87), (166, 92), (161, 105), (140, 98), (124, 92), (116, 86)])
CHIP = poly([(133, 78), (149, 84), (146, 92), (130, 87)])
WORD = poly([(0, LH), (0, 135), (3, 130), (8, 127), (29, 127), (34, 134), (70, 135), (74, 131), (86, 131), (90, 134), (109, 134), (114, 140), (124, 139),
             (126, 132), (131, 127), (161, 127), (167, 134), (171, 134), (175, 128), (188, 129), (190, 134), (236, 134), (236, LH)]) & (y_ < 171)
LOW_BUN = poly([(105, 74), (113, 77), (122, 89), (160, 106), (168, 108), (167, 115), (161, 118), (114, 101), (110, 96), (113, 90)])


def turn_behind(q):
    """Il tentacolo che regge il panino, a sinistra, finiva a punta: ora fa la curva e torna dietro all'altro.

    Si ridipinge solo la curva. Coordinate locali: l'angolo della zona è (16, 52) nel logo."""
    u, v = x_ + .5 - 16, y_ + .5 - 52
    path = np.array([(36, 33), (27, 32.6), (19, 33.2), (12.6, 36.8), (10.6, 42.4), (14.6, 47), (22, 50.4), (28, 56)], float)
    p = np.vstack([2 * path[0] - path[1], path, 2 * path[-1] - path[-2]])
    t = np.linspace(0, 1, 24, endpoint=False)[:, None]
    line = np.vstack([.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t**2 + (3 * b - a - 3 * c + d) * t**3) for a, b, c, d in zip(p, p[1:], p[2:], p[3:])])
    du, dv = u[..., None] - line[:, 0], v[..., None] - line[:, 1]
    k = np.hypot(du, dv).argmin(-1)
    away = np.hypot(du, dv).min(-1)
    step = np.gradient(line, axis=0)[k]
    # Positivo = verso l'interno della curva.
    side = (np.take_along_axis(du, k[..., None], -1)[..., 0] * -step[..., 1] + np.take_along_axis(dv, k[..., None], -1)[..., 0] * step[..., 0]) / -np.hypot(step[..., 0], step[..., 1])
    zone = (u > 0) & (u < 31) & (v > 23) & (v < 46) | (u > 0) & (u < 18) & (v >= 46) & (v < 54)
    cups = np.isin(q, [ID[c] for c in ("cup", "cupdark", "light", "pale", "crust", "bun", "brown")]) & (v > 45.5) & (np.hypot(u - 11, v - 49.8) < 4.8)
    paint = zone & ~cups
    q[paint] = INK
    tube = (away < 6.3) & (u < 30)
    upper = k < 60
    color = np.full(q.shape, MAIN)
    # Sopra: luce piena, più scuro in basso e nell'ombra del tentacolo davanti. Sotto: il lato delle ventose.
    color[upper & (side > 3)] = ID["shade"]
    color[upper & (u > 23.5 + (v - 33) * .2)] = ID["shade"]
    color[upper & (u > 26.5 + (v - 33) * .2)] = ID["deep"]
    color[~upper & (side > 3.4)] = ID["shade"]
    low = ~upper & (v > 43)
    color[low & (side < 1)] = ID["shade"]
    color[low & (side < -1)] = ID["under"]
    q[paint & tube] = color[paint & tube]
    q[paint & ~tube & (away > 7.9) & (away < 9.7) & ((v < 34) | (u < 10)) & (u < 28)] = RIM


def clean():
    c = to_grid()
    body = ["ink", "rim", "main", "shade", "deep", "under", "dark", "light", "bun", "cup", "cupdark", "pale", "crust", "brown", "cream"]
    q = nearest(c, *body)
    green = (c[..., 1] > c[..., 0] * 1.15) & (c[..., 1] > 45) & spread(BOARD, 3)
    q[green] = nearest(c, "pcb", "pcb2")[green]
    # La crosta sotto resta pane, non pelle.
    warm = LOW_BUN & np.isin(q, [MAIN, ID["shade"], ID["deep"]])
    q[warm] = nearest(c, "bun", "crust", "brown")[warm]
    # Il chip: tinta unita, e la sua scritta la farà la luce.
    q[CHIP & (c.max(-1) < 120)] = ID["chip"]
    # La scritta ha tre colori; i grigi dei bordi vanno al più vicino tra avorio e nero.
    vivid = c.max(-1) - c.min(-1) > 110
    q[WORD] = np.where(vivid, MAIN, np.where(c.sum(-1) > 380, ID["cream"], INK))[WORD]
    q[y_ >= 171] = INK
    # Via la R, marchio di Rust.
    q[np.hypot(x_ + .5 - 98.5, y_ + .5 - 27.2) < 19.5] = MAIN
    turn_behind(q)
    # Puntini isolati: prendono il colore che hanno attorno.
    for _ in range(2):
        pad = np.pad(q, 1, mode="edge")
        around = np.stack([pad[1 + dy:LH + 1 + dy, 1 + dx:LW + 1 + dx] for dy in (-1, 0, 1) for dx in (-1, 0, 1) if dx or dy])
        count = np.stack([(around == k).sum(0) for k in range(len(NAMES))])
        lonely = (np.take_along_axis(count, q[None], 0)[0] <= 0) & (count.max(0) >= 5) & ~spread(BOARD, 2) & (y_ < 171)
        lonely &= ~WORD | (q == MAIN)
        q[lonely] = count.argmax(0)[lonely]
    return q


# --- 2. I pezzi ---------------------------------------------------------------------------------------
FONT = {
    "R": "1111 1001 1001 1111 101 1001 1001", "u": "0 0 1001 1001 1001 1001 0111", "s": "0 0 0111 1 011 0001 111", "t": "01 01 111 01 01 01 001",
    "O": "011 1001 1001 1001 1001 1001 011", "S": "0111 1 1 011 0001 0001 111", "f": "001 01 111 01 01 01 01", "o": "0 0 011 1001 1001 1001 011",
    "r": "0 0 101 11 1 1 1", "E": "1111 1 1 111 1 1 1111", "P": "111 1001 1001 111 1 1 1", "3": "111 0001 0001 011 0001 0001 111",
    "2": "111 0001 0001 011 1 1 1111", "T": "11111 001 001 001 001 001 001", "a": "0 0 011 0001 0111 1001 0111", "b": "1 1 111 1001 1001 1001 111",
    "l": "1 1 1 1 1 1 01", "e": "0 0 011 1001 1111 1 011",
}
TAGLINE = "Rust OS for ESP32 Tablet"


def tagline():
    """I quadretti del sottotitolo, e a quale lettera appartengono. Alto 7, scritto a mano."""
    on = np.full((LH, LW), -1)
    glyph = lambda c: [r for r in FONT[c].split()] if c != " " else ["000"]
    widths = [max(map(len, glyph(c))) + 1 for c in TAGLINE]
    x = (LW - sum(widths)) // 2
    on[177, x - 26:x - 8] = 0
    for i, c in enumerate(TAGLINE):
        for j, r in enumerate(glyph(c)):
            for k, b in enumerate(r):
                if b == "1":
                    on[174 + j, x + k] = i
        x += widths[i]
    on[177, x + 7:x + 25] = len(TAGLINE) - 1
    return on


def wordmark(q):
    """La scritta com'è nel logo. Il nero fuori dal suo bordo è trasparente: lì dietro si vede il polpo."""
    free = (WORD | (y_ >= 171) | (y_ < 140)) & ~(WORD & (q == MAIN))
    seed = (y_ == LH - 1) | (y_ == 120)
    while True:
        more = (spread(seed) & free) | seed
        if (more == seed).all():
            return np.where(WORD & ~((q == INK) & seed), q, -1)
        seed = more


class Logo:
    def __init__(self):
        q = clean()
        self.word = wordmark(q)
        self.tag = tagline()
        rest = np.where(WORD | (y_ >= 171), INK, q)
        for b in pieces(rest != INK):
            # Puntini rimasti fuori dalla sagoma: sporco dell'immagine, non briciole.
            if b.sum() < 4 or (b.sum() < 30 and np.nonzero(b)[0].min() > 126):
                rest[b] = INK
        bits = pieces((rest != INK) & (rest != RIM))
        biggest = max(bits, key=np.sum)
        loose = np.zeros_like(biggest)
        self.crumbs, self.rays = [], []
        for b in bits:
            ys, xs = np.nonzero(b)
            if xs.min() > 155 and ys.max() < 80 and ys.min() > 20:
                (self.rays if b.sum() > 40 else self.crumbs).append((b, np.where(b, q, -1)))
                loose |= b
        # L'alone attorno a raggi e briciole, ma non il bordo del polpo, che lì accanto è un tratto lungo.
        border = sum((b for b in pieces(rest == RIM) if b.sum() > 12), np.zeros_like(biggest))
        rest[spread(loose, 2) & ~biggest & ~border & (x_ > 155)] = INK
        # Occhi e bocca si tolgono dalla testa, e si rimettono come servono.
        dark = pieces((rest == INK) & poly([(76, 36), (146, 36), (146, 70), (76, 70)]))
        in_box = lambda b, x0, y0, x1, y1: (b & (x_ >= x0) & (x_ <= x1) & (y_ >= y0) & (y_ <= y1)).sum() == b.sum()
        self.eyes = [b for b in dark if b.sum() > 40 and (in_box(b, 78, 47, 103, 68) or in_box(b, 121, 37, 144, 54))]
        assert len(self.eyes) == 2, [int(b.sum()) for b in dark]
        for e in self.eyes:
            # Anche l'alone scuro attorno al tratto.
            rest[spread(e, 2)] = MAIN
        self.body = rest
        food = np.isin(rest, [ID[k] for k in ("pcb", "pcb2", "pale", "bun", "light", "crust", "brown", "cream")])
        mouth = poly([(100, 61), (112, 60), (120, 55), (131, 54), (130, 63), (126, 67), (124, 73), (102, 75)])
        self.shut = mouth & ~food & ~(spread(food) & (rest == INK))
        self.gold = BOARD & np.isin(rest, [ID[k] for k in ("bun", "crust")]) & ~spread(CHIP, 3)
        self.chip = rest == ID["chip"]


# --- 3. Il movimento ----------------------------------------------------------------------------------
CX, CY = 140.0, 85.0  # il centro del chip: da lì parte la scarica
BITE = 22  # il fotogramma del morso
FRAMES = 84


def ease_back(t, over=1.9):
    t = np.clip(t, 0, 1) - 1
    return 1 + t * t * ((over + 1) * t + over)


def eyes(px, logo, kind):
    if kind == "happy":
        for e in logo.eyes:
            px[e] = INK
        return
    for (cx, cy), s in (((90.5, 57.5), 1), ((133, 46.5), -1)):
        if kind == "open":
            d = ((x_ + .5 - cx) / 6.6)**2 + ((y_ + .5 - cy) / 8.4)**2
            px[d <= 1] = INK
            px[np.hypot(x_ + .5 - cx - 2.2, y_ + .5 - cy + 3) < 2.7] = ID["white"]
            px[np.hypot(x_ + .5 - cx + 2, y_ + .5 - cy - 3.4) < 1.4] = ID["cream"]
        elif kind == "half":
            px[(np.abs(y_ + .5 - cy - 2) < 1.6) & (np.abs(x_ + .5 - cx) < 7)] = INK
        else:  # strizzati: > <
            for k in np.linspace(0, 1, 40):
                for end in (-1, 1):
                    x, y = cx + s * (4.5 - 9 * k), cy + end * 5.5 * k
                    px[np.hypot(x_ + .5 - x, y_ + .5 - y) < 1.7] = INK


def traces(seed=7):
    """Piste di circuito dal polpo ai bordi dello schermo, coi gomiti a 45 gradi."""
    rng = np.random.default_rng(seed)
    on = np.zeros((H, W), bool)
    cx, cy = LX + CX - 22, LY + 75.0
    for a in np.linspace(0, 2 * np.pi, 44, endpoint=False):
        a += rng.uniform(-0.05, 0.05)
        x, y = cx + 60 * np.cos(a), cy + 52 * np.sin(a)
        x, y = round(x), round(y)
        main = (int(np.sign(np.cos(a))), 0) if abs(np.cos(a)) > 0.6 else (0, int(np.sign(np.sin(a))))
        side = (main[0] or rng.choice([-1, 1]), main[1] or rng.choice([-1, 1]))
        go, left = main, rng.integers(6, 22)
        for _ in range(260):
            x, y = x + go[0], y + go[1]
            if not (0 <= x < W and 0 <= y < H):
                break
            on[y, x] = True
            left -= 1
            if left <= 0:
                go = side if go == main else main
                left = rng.integers(4, 12) if go == side else rng.integers(10, 34)
                if rng.random() < 0.16:
                    on[max(0, y - 1):y + 2, max(0, x - 1):x + 2] = True
                    on[y, x] = False
                    break
    return on


def frame(logo, lines, n):
    """Il fotogramma `n`."""
    t = n - BITE
    out = np.full((H, W), INK)
    # Quanto è schiacciato: il salto d'ingresso, l'attesa, il morso, tre masticate che si spengono.
    rise = ease_back(n / 11)
    lift = round((1 - rise) * 175)
    squash = 0.0
    if n < 16:
        squash = 0.05 * np.sin(n * 0.75) * np.exp(-n / 9)
    elif t < 0:
        squash = -0.045 * np.sin((n - 16) / (BITE - 16) * np.pi / 2)
    elif t < 40:
        squash = 0.085 * np.cos(t * 0.62) * np.exp(-t / 11)
    chewing = 0 <= t < 34
    kind = "open" if n < BITE else "squeeze" if t < 8 else "happy"
    if n in (12, 13):
        kind = "half"
    px = logo.body.copy()
    eyes(px, logo, kind)
    if chewing and np.cos(t * 0.62) > -0.15:
        px[logo.shut] = MAIN
        for x in range(102, 121):
            y = 66 + round(2.6 * np.sin((x - 102) / 18 * np.pi))
            px[y:y + 2, x] = np.where(logo.shut[y:y + 2, x], INK, px[y:y + 2, x])
    front = t * 8.5
    dist = np.hypot(x_ - CX, y_ - CY)
    if t >= 0:
        power = 4 if t < 6 else 3 + (np.sin(t * 0.35) > 0.2)
        px[logo.chip] = GLOW[1]
        core = logo.chip & (np.abs((x_ - CX) * 0.36 - (y_ - CY)) < 3.2) & (np.abs(x_ - CX) < 6.5)
        px[core] = GLOW[power - 1]
        px[core & (np.abs((x_ - CX) * 0.36 - (y_ - CY)) < 1.4) & (np.abs(x_ - CX) < 4)] = GLOW[4]
        # La corrente corre sulle piste del panino verso l'esterno, a ondate.
        wave = (dist - t * 1.6) % 22
        px[logo.gold & (wave < 5) & (dist < front)] = GLOW[3]
        px[logo.gold & (wave < 2) & (dist < front)] = GLOW[4]
        rim = (px == RIM) & (np.abs(dist - front) < 11)
        px[rim] = GLOW[3]
    # Deformazione: si schiaccia sui piedi, e le punte dei tentacoli ondeggiano.
    ys, xs = y_.astype(float), x_.astype(float)
    foot = 131
    ys = foot - (foot - ys) / (1 - squash)
    xs = 108 + (xs - 108) / (1 + squash * 0.7)
    tip = np.clip((66 - x_) / 50, 0, 1)**1.4 + np.clip((x_ - 182) / 26, 0, 1)**1.4
    ys += np.round(tip * 2.6 * np.sin(n * 0.24 + x_ * 0.045))
    sx, sy = np.round(xs).astype(int), np.round(ys).astype(int)
    ok = (sx >= 0) & (sx < LW) & (sy >= 0) & (sy < LH)
    moved = np.where(ok, px[sy.clip(0, LH - 1), sx.clip(0, LW - 1)], INK)
    place = np.full((H, W), -1)
    put(place, np.where(moved != INK, moved, -1), 0, lift)
    # Dentro la sagoma il nero è contorno: copre ciò che passa dietro.
    solid = filled(place >= 0)
    if 0 <= t < 46:
        gy, gx = np.mgrid[0:H, 0:W]
        late = front - np.hypot(gx - LX - CX, gy - LY - CY)
        for level, (lo, hi) in enumerate(((26, 54), (14, 26), (6, 14), (2, 6), (0, 2))):
            out[lines & (late >= lo) & (late < hi)] = GLOW[level]
    out[solid] = INK
    out[place >= 0] = place[place >= 0]
    # Raggi e briciole: schizzano dalla bocca al loro posto nel logo.
    if t >= 0:
        for i, (mask, color) in enumerate(logo.rays):
            if t >= 1 and not (t < 12 and (t + i) % 4 == 3):
                put(out, color, 0, 0)
        for i, (mask, color) in enumerate(logo.crumbs):
            my, mx = np.argwhere(mask).mean(0)
            go = 1 - (1 - min(1, t / (7 + i % 4 * 2)))**2.2
            hop = -10 * np.sin(np.pi * go) * (1 + i % 3 * 0.4)
            put(out, color, round((132 - mx) * (1 - go)), round((66 - my) * (1 - go) + hop))
    # La scritta sale da sotto e rimbalza, poi la attraversa un riflesso; il sottotitolo si scrive.
    if t >= 5:
        drop = round((1 - ease_back((t - 5) / 11, 2.2)) * 74)
        word = logo.word.copy()
        sweep = (t - 20) * 11.0 - 10
        band = np.abs(x_ + (y_ - 150) * 0.6 - sweep)
        word[(word == ID["cream"]) & (band < 9)] = ID["pale"]
        word[(word == ID["cream"]) | (word == ID["pale"])] = np.where(band < 5, ID["white"], word)[(word == ID["cream"]) | (word == ID["pale"])]
        near = np.abs(np.hypot(x_ - CX, y_ - CY) - front) < 12
        word[(word == MAIN) & near] = GLOW[3]
        put(out, word, 0, drop)
    if t >= 22:
        put(out, np.where((logo.tag >= 0) & (logo.tag <= (t - 22) * 1.3), ID["dim"], -1), 0, 0)
    return out


def put(out, layer, dx, dy):
    """Mette un pezzo del logo nel quadro, spostato; -1 = trasparente."""
    ys, xs = np.nonzero(layer >= 0)
    y, x = ys + LY + dy, xs + LX + dx
    ok = (y >= 0) & (y < H) & (x >= 0) & (x < W)
    out[y[ok], x[ok]] = layer[ys[ok], xs[ok]]


def filled(mask):
    """La sagoma con i buchi chiusi: ciò che non si raggiunge dal bordo."""
    free = ~mask
    out = np.zeros_like(mask)
    out[0] = out[-1] = out[:, 0] = out[:, -1] = True
    out &= free
    while True:
        more = out.copy()
        for axis in (0, 1):
            for flip in (False, True):
                a = np.flip(more, axis) if flip else more
                f = np.flip(free, axis) if flip else free
                # Una passata per verso arriva in fondo alle zone diritte in un colpo solo.
                block = np.maximum.accumulate(np.where(~f, np.indices(f.shape)[axis], -1), axis)
                seen = np.maximum.accumulate(np.where(a, np.indices(f.shape)[axis], -1), axis)
                a = a | (f & (seen > block))
                more = np.flip(a, axis) if flip else a
        if (more == out).all():
            return ~out
        out = more



# --- 4. Il file -----------------------------------------------------------------------------------------
def pack(frames):
    """Ogni fotogramma dice solo cosa cambia dal precedente (il primo, dal nero). Un byte di comando, n = 1 + i
    bit bassi: 0nnnnnnn salta n quadretti; 10nnnnnn n quadretti del colore che segue; 11nnnnnn n colori."""
    chunks, old = [], np.zeros(W * H, int)
    for f in frames:
        new, out, i = f.ravel(), bytearray(), 0
        same = new == old
        end = 0 if same.all() else len(new) - same[::-1].argmin()
        run = lambda a, i: int((a[i:] != a[i]).argmax()) or len(a) - i
        while i < end:
            if same[i]:
                n = min(128, run(same, i))
                out.append(n - 1)
            elif (n := min(64, run(new, i))) >= 3:
                out += bytes([0x80 | n - 1, new[i]])
            else:
                n = 1
                while n < 64 and i + n < end and not same[i + n:i + n + 2].all() and not (new[i + n:i + n + 3] == new[i + n]).all():
                    n += 1
                out += bytes([0xC0 | n - 1]) + bytes(new[i:i + n].astype(np.uint8))
            i += n
        chunks.append(bytes(out))
        old = new
    rgb565 = [(r >> 3) << 11 | (g >> 2) << 5 | b >> 3 for r, g, b in RGB.tolist()]
    words = lambda values, size: b"".join(v.to_bytes(size, "little") for v in values)
    return words([W, H, len(frames), len(rgb565)], 2) + words(rgb565, 2) + words([len(c) for c in chunks], 4) + b"".join(chunks)


if __name__ == "__main__":
    logo = Logo()
    lines = traces()
    frames = [frame(logo, lines, n) for n in range(FRAMES)]
    rgb = RGB.astype(np.uint8)
    data = pack(frames)
    (ROOT / "crates/rusty-ui/assets/splash.bin").write_bytes(data)
    Image.fromarray(rgb[frames[-1]]).resize((W * 3, H * 3), 0).save(ROOT / "assets/logo.png")
    print(f"{len(frames)} fotogrammi, {len(data) / 1024:.0f} KB; il più grande {max(int((a != b).sum()) for a, b in zip(frames, frames[1:]))} quadretti cambiati")
    if "--look" in sys.argv:
        out = Path(sys.argv[sys.argv.index("--look") + 1])
        out.mkdir(parents=True, exist_ok=True)
        ims = [Image.fromarray(rgb[f]) for f in frames]
        big = [i.resize((W * 2, H * 2), 0) for i in ims]
        big[0].save(out / "splash.gif", save_all=True, append_images=big[1:], duration=[33] * (FRAMES - 1) + [1500], loop=0)
        picks = [5, 10, 19, BITE, BITE + 3, BITE + 7, BITE + 12, BITE + 17, BITE + 25, BITE + 32, BITE + 44, FRAMES - 1]
        sheet = Image.new("RGB", (W * 4, H * 3))
        for k, n in enumerate(picks):
            sheet.paste(ims[min(n, FRAMES - 1)], (k % 4 * W, k // 4 * H))
        sheet.save(out / "sheet.png")
        ims[-1].resize((W * 3, H * 3), 0).save(out / "last.png")
