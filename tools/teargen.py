"""Disegna lo sfondo della schermata iniziale: il nero strappato attorno ai due corpi nel
fuoco, e il chip verde che c'è sotto.

    python tools/teargen.py

Scrive in crates/rusty-ui/assets, sempre uguali:
- tear.bin: due strappi tondi, sinistro e destro, SIDE x SIDE pixel da 4 bit, due per byte, senza
  i bordi vuoti di ogni riga. Prima, per ogni riga, 4 byte: dove comincia (16 bit), quanti byte vuoti ha a
  sinistra, quanti ne seguono. 0 pelle nera; 1..3 luce verde sulla pelle; 4..8 il bordo
  strappato, dal buio alla luce; 9..12 il buco, dall'ombra alla luce piena.
- circuit.bin: piastrella TW x TH da 8 bit che si ripete. 0..63 tinte ferme, dal buio alla luce;
  64..255 piste: il numero è il punto lungo la pista, così spostando i colori la corrente scorre.

Servono numpy e Pillow. Nessuna immagine altrui.
"""
import os
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

SIDE = 288               # lato del riquadro di uno strappo
HOLE = 84                # raggio medio del buco
TW, TH = 256, 256
OUT = os.path.join(os.path.dirname(__file__), '..', 'crates', 'rusty-ui', 'assets')
rng = np.random.default_rng(1060)


def circuit():
    t = np.full((TH, TW), 40, np.int32)

    def put(x, y, v):
        t[y % TH, x % TW] = v

    def rect(x, y, w, h, v):
        for j in range(h):
            for i in range(w):
                put(x + i, y + j, v)

    # Il fondo: verde pieno, a riquadri appena diversi.
    for y in range(0, TH, 8):
        for x in range(0, TW, 8):
            rect(x, y, 7, 7, int(rng.integers(41, 48)))
    used = np.zeros((TH, TW), bool)

    def free(x, y, w, h):
        return not used[np.ix_([(y + j) % TH for j in range(h)], [(x + i) % TW for i in range(w)])].any()

    def take(x, y, w, h):
        used[np.ix_([(y + j) % TH for j in range(h)], [(x + i) % TW for i in range(w)])] = True

    # Chip con i piedini e il loro disegno interno.
    chips = []
    for w, h in [(88, 64), (56, 56), (48, 40), (40, 32)]:
        for _ in range(400):
            x, y = int(rng.integers(TW)) // 8 * 8, int(rng.integers(TH)) // 8 * 8
            if free(x - 16, y - 16, w + 32, h + 32):
                break
        else:
            continue
        take(x - 8, y - 8, w + 16, h + 16)
        chips.append((x, y, w, h))
        for i in range(4, w - 3, 8):
            rect(x + i, y - 6, 3, h + 12, 60)
        for j in range(4, h - 3, 8):
            rect(x - 6, y + j, w + 12, 3, 60)
        rect(x - 1, y - 1, w + 3, h + 3, 12)
        rect(x, y, w, h, 1)
        rect(x + 3, y + 3, w - 6, h - 6, 14)
        rect(x + 4, y + 4, w - 8, h - 8, 2)
        # Blocchi di memoria e logica dentro il chip.
        for by in range(y + 8, y + h - 12, 12):
            bx = x + 8
            while bx < x + w - 12:
                bw = min(int(rng.integers(1, 5)) * 6, x + w - 8 - bx)
                v = int(rng.integers(8, 26))
                for j in range(9):
                    for i in range(bw - 2):
                        put(bx + i, by + j, v if (i % 3 and j % 3) else v // 3)
                bx += bw
        rect(x + 6, y + 6, 4, 4, 60)

    # Piste a fasci: dritte, con qualche piega a 45 gradi, e una piazzola in fondo.
    heads = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)]
    for _ in range(90):
        x, y = int(rng.integers(TW)) // 8 * 8 + 4, int(rng.integers(TH)) // 8 * 8 + 4
        d = int(rng.integers(4)) * 2
        wires = int(rng.integers(1, 5))
        phase = int(rng.integers(192))
        path = []
        for _ in range(int(rng.integers(2, 6))):
            for _ in range(int(rng.integers(2, 9)) * 8):
                path.append((x, y, d))
                x, y = x + heads[d][0], y + heads[d][1]
            d = (d + int(rng.choice([-1, 1]))) % 8
        for k in range(wires):
            # Ogni filo sta di fianco al primo; nelle pieghe il fascio resta parallelo.
            px, py = 6 * k * (1 if path[0][2] % 4 == 0 else 0), 6 * k * (0 if path[0][2] % 4 == 0 else 1)
            px, py = (0, 6 * k) if path[0][2] % 4 == 0 else (6 * k, 0)
            run = []
            for a, b, _ in path:
                if used[(b + py) % TH, (a + px) % TW]:
                    break
                run.append((a + px, b + py))
            if len(run) < 24:
                continue
            for n, (a, b) in enumerate(run):
                v = 64 + (phase + n) % 192
                for j in range(2):
                    for i in range(2):
                        put(a + i, b + j, v)
            for a, b in (run[0], run[-1]):
                for j in range(-3, 5):
                    for i in range(-3, 5):
                        r = (i - 0.5) ** 2 + (j - 0.5) ** 2
                        if r < 14:
                            put(a + i, b + j, 2 if r < 3 else 58)
    return t.astype(np.uint8)


def jagged(points, rough, steps):
    """Spezza ogni lato a metà, più volte, spostando il mezzo a caso: il profilo di una carta strappata."""
    for _ in range(steps):
        out = []
        for (x0, y0), (x1, y1) in zip(points, points[1:]):
            n = np.hypot(x1 - x0, y1 - y0)
            push = rng.normal() * rough * n
            out += [(x0, y0), ((x0 + x1) / 2 - (y1 - y0) / max(n, 1) * push, (y0 + y1) / 2 + (x1 - x0) / max(n, 1) * push)]
        points = out + [points[-1]]
        rough *= 0.85
    return points


def ragged(n, octaves):
    """Un giro di rumore che si richiude: gobbe larghe, poi dentini sempre più fini."""
    out = np.zeros(n)
    for k, size in octaves:
        knots = rng.normal(0, size, k)
        at = np.arange(n) * k / n
        i = at.astype(int)
        out += knots[i % k] * (1 - at + i) + knots[(i + 1) % k] * (at - i)
    return out


def tear(cracks_at):
    """Uno strappo tondo. `cracks_at`: gli angoli delle crepe, in gradi."""
    S, N, C = 3, 720, SIDE / 2     # si disegna più grande e si riduce: bordi morbidi
    turn = np.arange(N) * 2 * np.pi / N
    edge = HOLE + ragged(N, [(7, 1.4), (19, 2.0), (53, 2.2), (170, 1.5)])
    for a in cracks_at:            # la pelle cede dove parte una crepa
        edge += 5 * np.exp(-(((np.degrees(turn) - a + 180) % 360 - 180) / 7) ** 2)
    width = np.clip(7 + ragged(N, [(9, 3.0), (31, 2.4), (120, 1.4)]), 2.5, 15)

    def mask(radius, extra):
        im = Image.new('L', (SIDE * S, SIDE * S), 0)
        d = ImageDraw.Draw(im)
        d.polygon([((C + r * np.cos(t)) * S, (C + r * np.sin(t)) * S) for r, t in zip(radius, turn)], fill=255)
        for path, w0 in cracks:
            n = len(path) - 1
            for i in range(n):
                w = max(1, int(S * ((w0 + extra) * (1 - i / n))))
                d.line([(path[i][0] * S, path[i][1] * S), (path[i + 1][0] * S, path[i + 1][1] * S)], fill=255, width=w)
        return im

    cracks = []
    for a in cracks_at:
        far, bend = rng.uniform(126, 140), rng.uniform(-9, 9)
        point = lambda r, deg: (C + r * np.cos(np.radians(deg)), C + r * np.sin(np.radians(deg)))
        cracks.append((jagged([point(HOLE, a), point((HOLE + far) / 2, a + bend), point(far, a)], 0.13, 4), 6))
    inner, outer = mask(edge, 0), mask(edge + width, 3)
    size = lambda im: im.resize((SIDE, SIDE), Image.LANCZOS)
    soft = lambda im, r: np.asarray(size(im).filter(ImageFilter.GaussianBlur(r)), np.float32) / 255
    i, o = (np.asarray(size(m), np.float32) / 255 for m in (inner, outer))
    # Ombra dei lembi sul chip: cade verso il basso a destra.
    drop = np.roll(np.roll(soft(inner, 7), 7, 0), 5, 1)
    leak = soft(outer, 13)
    bayer = np.array([[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]) / 16
    dots = np.tile(bayer, (SIDE // 4, SIDE // 4))
    far = np.hypot(*(np.mgrid[:SIDE, :SIDE] - C + 0.5))
    fade = np.clip((C - far) / 24, 0, 1)

    out = np.clip(leak * 4.2 * fade + dots - 0.5, 0, 3).astype(np.uint8)
    # Fibre del bordo: luce dall'alto a sinistra, e grana.
    gy, gx = np.gradient(soft(outer, 2))
    light = 0.55 - 2.6 * (gy + gx * 0.6) + rng.normal(0, 0.13, (SIDE, SIDE))
    rim = (o > 0.5) & (i <= 0.5)
    out[rim] = 4 + np.clip(light[rim] * 5, 0, 4).astype(np.uint8)
    inside = i > 0.5
    out[inside] = 9 + np.clip((drop[inside] - 0.3) * 5.2 + dots[inside] - 0.5, 0, 3).astype(np.uint8)
    return out


c = circuit()
# Le crepe non vanno verso il centro dello schermo: lì si legge.
t = np.concatenate([tear([62, 128, 215, 287]), tear([118, 52, 325, 253])])
c.tofile(os.path.join(OUT, 'circuit.bin'))
heads, data = bytearray(), bytearray()
for row in (t[:, ::2] << 4 | t[:, 1::2]).astype(np.uint8):
    full = np.flatnonzero(row)
    a, b = (full[0], full[-1] + 1) if len(full) else (0, 0)
    heads += len(data).to_bytes(2, 'little') + bytes([a, b - a])
    data += row[a:b].tobytes()
assert len(data) < 65536
with open(os.path.join(OUT, 'tear.bin'), 'wb') as f:
    f.write(heads + data)
print(f'circuit.bin {c.size} byte, tear.bin {len(heads) + len(data)} byte invece di {t.size // 2}, buco {np.mean(t >= 9):.0%} dei riquadri')
