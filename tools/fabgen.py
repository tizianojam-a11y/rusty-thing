"""Disegna la megafab dietro la schermata iniziale: il corridoio di una camera bianca, coi macchinari ai
lati, il pavimento forato e i binari del trasporto wafer sul soffitto.

- fab.bin: metà sinistra dello schermo (la destra è il suo specchio), riga per riga, a tratti di colore
  uguale. Prima dove comincia ogni riga (H + 1 numeri da 16 bit), poi i tratti: 4 bit di colore e 4 di
  lunghezza; se la lunghezza è 0, sta nel byte dopo, meno 16.

Ogni pixel è un raggio contro le quattro pareti di un corridoio. 0 è il nero dello schermo, 15 le lampade
di stato dei macchinari, gli altri numeri il verde.
"""
import os
import numpy as np

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'crates', 'rusty-ui', 'assets')
W, H = 1024, 600
EYE = (512, 300)         # il punto di fuga
FOCAL = 420.0
HALF, TOP, FLOOR = 3.1, 2.1, 1.9   # larghezza a metà, soffitto e pavimento, in metri dagli occhi
SS = 3                   # campioni per lato di ogni pixel
BAY = 2.4                # passo dei macchinari
LAMP = 100.0             # segna le lampade: hanno un colore loro

rng = np.random.default_rng(300)
kinds = rng.random((64, 6))


def box(a, lo, hi):
    return (a >= lo) & (a < hi)


def machine(z, y):
    """Il fronte dei macchinari: `z` lungo il corridoio, `y` in giù dagli occhi."""
    n = np.floor(z / BAY).astype(int) % 64
    u = (z / BAY) % 1.0
    k = kinds[n]
    v = np.zeros(z.shape)
    top = -0.85 - 0.5 * k[..., 0]
    body = box(u, 0.03, 0.97) & (y > top)
    v[body] = 0.11
    v[body & (y < top + 0.06)] = 0.75                      # spigolo illuminato
    v[box(u, 0.03, 0.045) & (y > top)] = 0.6
    seam = body & ((np.abs(u - 0.5) < 0.006) | (np.abs(y - 0.95) < 0.012))
    v[seam] = 0.0
    glass = box(u, 0.12, 0.44) & box(y, top + 0.25, top + 0.75)
    v[glass] = 0.55 + 0.35 * ((u[glass] - 0.12) / 0.32)     # la finestra del processo
    v[glass & (np.abs((u * 18) % 1 - 0.5) < 0.06)] = 0.3
    screen = box(u, 0.60, 0.76) & box(y, -0.25, 0.10) & (k[..., 1] > 0.3)
    v[screen] = 0.85
    v[screen & (((y * 30) % 1) < 0.4)] = 0.4
    for i in (0, 1):                                       # porte di carico, col contenitore dei wafer
        c = 0.60 + 0.22 * i
        port = box(u, c, c + 0.16) & box(y, 0.32, 0.75)
        v[port] = 0.0
        pod = box(u, c + 0.02, c + 0.14) & box(y, 0.42, 0.72) & (k[..., 2 + i] > 0.35)
        v[pod] = 0.5
        v[pod & (((y * 28) % 1) < 0.35)] = 0.8             # i wafer impilati
    lamp = box(u, 0.88, 0.92) & box(y, top - 0.22, top)
    v[lamp] = LAMP                                        # la colonnina di stato
    vent = body & (y > 1.2) & (((y * 14) % 1) < 0.4) & box(u, 0.08, 0.46)
    v[vent] = 0.0
    return v


def floor(x, z):
    u, w = (x / 0.6) % 1.0, (z / 0.6) % 1.0
    v = np.full(x.shape, 0.09)
    v[(np.hypot((u * 6) % 1 - 0.5, (w * 6) % 1 - 0.5) < 0.24) & box(u, 0.1, 0.9) & box(w, 0.1, 0.9)] = 0.0
    v[(u < 0.035) | (w < 0.035)] = 0.36
    v[np.abs(np.abs(x) - 1.75) < 0.035] = 0.95             # le strisce di corsia
    return v


def ceiling(x, z):
    u, w = (x / 1.2) % 1.0, (z / 1.2) % 1.0
    v = np.zeros(x.shape)
    v[(u < 0.03) | (w < 0.03)] = 0.22                      # il telaio dei filtri
    v[box(np.abs(x), 1.28, 1.33) | box(np.abs(x), 1.63, 1.68)] = 0.95   # i binari
    v[box(np.abs(x), 1.33, 1.63)] = 0.0
    v[box(np.abs(x), 1.33, 1.63) & (w * 2 % 1 < 0.12)] = 0.5
    v[box(np.abs(x), 2.40, 2.68) & box(w, 0.12, 0.88)] = 0.85           # le luci
    return v


def render():
    ys, xs = (np.mgrid[:H * SS, :W // 2 * SS] + 0.5) / SS
    dx, dy = (xs - EYE[0]) / FOCAL, (ys - EYE[1]) / FOCAL
    side = HALF / np.abs(dx).clip(1e-6)
    up = np.where(dy < 0, TOP / np.abs(dy).clip(1e-6), FLOOR / np.abs(dy).clip(1e-6))
    t = np.minimum(side, up)
    x, y = dx * t, dy * t
    v = np.where(side <= up, machine(t, y), np.where(dy < 0, ceiling(x, t), floor(x, t)))
    # La nebbia verso il fondo, e la luce che cala vicino: si legge sopra senza fatica.
    lamp = (v == LAMP).reshape(H, SS, W // 2, SS).mean((1, 3)) > 0.4
    v = np.where(v == LAMP, 0, v) * np.clip(1.25 * np.exp(-t / 7.5), 0, 1) * np.clip((t - 0.6) / 2.2, 0.35, 1)
    v = v.reshape(H, SS, W // 2, SS).mean((1, 3))
    out = np.clip(v * 15, 0, 14).round().astype(np.uint8)
    out[lamp] = 15
    return out


if __name__ == '__main__':
    f = render()
    starts, runs = [], bytearray()
    for row in f:
        starts.append(len(runs))
        x = 0
        while x < len(row):
            n = 1
            while x + n < len(row) and row[x + n] == row[x] and n < 16 + 255:
                n += 1
            runs += bytes([row[x] << 4 | n]) if n < 16 else bytes([row[x] << 4, n - 16])
            x += n
    starts.append(len(runs))
    assert len(runs) < 65536
    with open(os.path.join(OUT, 'fab.bin'), 'wb') as out:
        out.write(np.array(starts, '<u2').tobytes() + runs)
    print(f'fab.bin {2 * len(starts) + len(runs)} byte invece di {f.size // 2}, nero {100 * np.mean(f == 0):.0f}%')
