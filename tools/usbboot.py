"""Avvia il tablet dal PC via USB, senza usare la flash: il sistema va nella RAM e parte da lì.

    python tools/usbboot.py [programma.elf] [--port COM3] [--seconds 60]

Il programma si compila con `cargo build --release --features usb-boot --target-dir target-usb` in fw/system.
La parte nella RAM interna la mette la ROM del chip; il resto lo riceve `vendor/esp-hal/src/psram/usb_boot.rs`.
Alla fine mostra il registro del tablet. Serve `pip install esptool`.
"""

import argparse, contextlib, io, re, struct, sys, time
from esptool.cmds import detect_chip

ELF = "fw/system/target-usb/riscv32imafc-unknown-none-elf/release/rusty-system"
PSRAM = range(0x48000000, 0x4C000000)


def load(path):
    """I pezzi da caricare, uniti se vicini, e gli indirizzi dei simboli."""
    b = open(path, "rb").read()
    assert b[:4] == b"\x7fELF", "non è un ELF"
    _, ph, sh, _, _, phs, phn, shs, shn, _ = struct.unpack("<IIIIHHHHHH", b[24:52])
    parts = []
    for i in range(phn):
        kind, at, _, to, size = struct.unpack("<5I", b[ph + phs * i :][:20])
        if kind == 1 and size:
            parts.append((to, b[at : at + size]))
    parts.sort()
    out = []
    for to, data in parts:
        if out and 0 <= to - (out[-1][0] + len(out[-1][1])) < 4096 and (to in PSRAM) == (out[-1][0] in PSRAM):
            start, before = out[-1]
            out[-1] = (start, before + bytes(to - start - len(before)) + data)
        else:
            assert to % 4 == 0, hex(to)
            out.append((to, data))
    symbols = {}
    for i in range(shn):
        _, kind, _, _, at, size, link = struct.unpack("<7I", b[sh + shs * i :][:28])
        if kind == 2:
            names = struct.unpack("<5I", b[sh + shs * link :][:20])[4]
            for k in range(at, at + size, 16):
                name, value = struct.unpack("<II", b[k : k + 8])
                symbols[b[names + name : b.index(b"\0", names + name)].decode()] = value
    return [(to, d + bytes(-len(d) % 4)) for to, d in out], symbols


def checksum(data):
    s = 0
    for (w,) in struct.iter_unpack("<I", data):
        s = ((s << 1 | s >> 31) & 0xFFFFFFFF) ^ w
    return s


def catch(port, patience=40):
    """Aggancia la ROM. Con la flash rotta il chip si riavvia di continuo e la porta va e viene: si insiste."""
    end = time.time() + patience
    while True:
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                return detect_chip(port, connect_attempts=1)
        except Exception as e:  # esptool e pyserial ne lanciano di ogni tipo
            if time.time() > end:
                sys.exit(f"il tablet non si aggancia: {e}\nStacca la corrente per 5 secondi e riprova.")
            time.sleep(0.05)


def boot(port, path, more=()):
    """Carica e fa partire, con altri pezzi di PSRAM se ce ne sono. Restituisce la porta seriale aperta."""
    parts, symbols = load(path)
    parts += more
    inside = [p for p in parts if p[0] not in PSRAM]
    outside = [p for p in parts if p[0] in PSRAM]
    # Pezzi da 1 MB: se uno arriva rovinato si sa quale.
    outside = [(to + i, d[i : i + (1 << 20)]) for to, d in outside for i in range(0, len(d), 1 << 20)]
    sums = [checksum(d) for _, d in outside]
    esp = catch(port)
    t = time.time()
    for to, data in inside:
        block = esp.ESP_RAM_BLOCK
        esp.mem_begin(len(data), -(-len(data) // block), block, to)
        for n in range(0, len(data), block):
            esp.mem_block(data[n : n + block], n // block)
    print(f"RAM interna: {sum(len(d) for _, d in inside) // 1024} KB in {time.time() - t:.1f} s", flush=True)
    esp.mem_finish(symbols["_usb_boot_entry"])
    com = esp._port
    com.timeout = 5
    com.write_timeout = 20

    def expect(mark):
        seen = b""
        while mark not in seen:
            c = com.read(1)
            if not c:
                sys.exit(f"il tablet non risponde: aspettavo {mark}, ho letto {seen[-200:]}")
            seen += c
        return struct.unpack("<I", com.read(4))[0]

    print(f"PSRAM: {expect(b'RDY1') >> 20} MB", flush=True)
    com.write(b"GO!1" + struct.pack("<I", len(outside)))
    t = time.time()
    for (to, data), want in zip(outside, sums):
        com.write(struct.pack("<III", to, len(data), want))
        for i in range(0, len(data), 1 << 14):
            com.write(data[i : i + (1 << 14)])
        got = expect(b"OK!1")
        if got != want:
            sys.exit(f"{to:#x}: arrivato rovinato, {got:#010x} invece di {want:#010x}")
    total = sum(len(d) for _, d in outside)
    print(f"sistema e app: {total >> 10} KB in {time.time() - t:.1f} s", flush=True)
    return com


def show(com, seconds):
    """Il registro del tablet, per un po'."""
    print(flush=True)
    com.timeout = 0.2
    end = time.time() + seconds
    while time.time() < end:
        try:
            if not com.is_open:
                com.open()
            got = com.read(4096)
        except OSError:
            # Il chip si è riavviato, o ha staccato la porta per un momento.
            print(f"\n--- porta sparita, {end - time.time():.1f} s alla fine ---", flush=True)
            com.close()
            time.sleep(0.3)
            continue
        text = re.sub(rb"\x1b\[[0-9;]*m", b"", got)
        if text:
            print(text.decode("utf-8", "replace"), end="", flush=True)


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("elf", nargs="?", default=ELF)
    a.add_argument("--port", default="COM3")
    a.add_argument("--seconds", type=float, default=60, help="quanto mostrare il registro")
    a = a.parse_args()
    show(boot(a.port, a.elf), a.seconds)


if __name__ == "__main__":
    main()
