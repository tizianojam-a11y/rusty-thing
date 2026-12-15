"""netspeed.py <indirizzo> [secondi]: velocità TCP fra questo PC e la scheda (firmware con --features speed-test)."""
import socket, sys, time

host, secs = sys.argv[1], float(sys.argv[2]) if len(sys.argv) > 2 else 8


def run(letter):
    s = socket.create_connection((host, 5001), 5)
    s.settimeout(5)
    s.sendall(letter)
    data, n, worst = bytes(65536), 0, 0.0
    t = last = time.perf_counter()
    while (now := time.perf_counter()) - t < secs:
        worst = max(worst, now - last)
        last = now
        n += len(s.recv(65536)) if letter == b"D" else s.send(data)
    if letter == b"U":
        s.shutdown(socket.SHUT_WR)
        s.recv(1)  # la scheda chiude quando ha letto tutto
    took = time.perf_counter() - t
    s.close()
    return n * 8 / took / 1e6, worst * 1000


def losses(gap_us, count):
    """Pacchetti da 1400 byte a passo fisso: quanti se ne perdono, in ogni verso."""
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4 << 20)
    s.settimeout(1.5)
    to = (host, 5001)
    s.sendto(b"G" + gap_us.to_bytes(4, "little") + count.to_bytes(4, "little"), to)
    seen, t = set(), None
    try:
        while len(seen) < count:
            data = s.recv(2048)
            last = time.perf_counter()
            t = t or last
            seen.add(int.from_bytes(data[:4], "little"))
    except TimeoutError:
        pass
    down = len(seen)
    down_rate = down * 11200 / max(last - t, 1e-6) / 1e6 if down > 1 else 0
    s.settimeout(12)  # la domanda fa la coda dietro ai pacchetti che il router trattiene
    s.sendto(b"Q", to)
    while len(s.recv(2048)) != 4:
        pass
    t = time.perf_counter()
    for i in range(count):
        while time.perf_counter() < t + i * gap_us / 1e6:
            pass
        s.sendto(b"X" + bytes(1399), to)
    s.sendto(b"Q", to)
    up = int.from_bytes(s.recv(2048)[:4], "little")
    took = time.perf_counter() - t
    print(f"a {11200 / gap_us:5.1f} Mbit/s: scheda -> PC persi {100 - 100 * down / count:5.1f}% ({down_rate:.1f} Mbit/s), "
          f"PC -> scheda persi {100 - 100 * up / count:5.1f}% ({up * 11200 / took / 1e6:.1f} Mbit/s)")


for gap, count in ((2240, 600), (560, 1500), (280, 2500)):
    try:
        losses(gap, count)
    except OSError:
        print(f"a {11200 / gap:5.1f} Mbit/s: nessuna risposta")
for name, letter in (("scheda -> PC", b"D"), ("PC -> scheda", b"U")):
    for _ in range(2):
        try:
            speed, worst = run(letter)
            print(f"{name}: {speed:.2f} Mbit/s, pausa più lunga {worst:.0f} ms")
        except OSError as e:
            print(f"{name}: si è fermata ({type(e).__name__})")
        time.sleep(1)
