"""Il sistema sulla microSD, e il programma che lo avvia da lì.

    python tools/sdimage.py file sistema.bin      scrive il file da copiare in `rusty-thing/` sulla microSD
    python tools/sdimage.py loader avvio.bin      scrive l'immagine del programma d'avvio per la flash (160 KB)
    python tools/sdimage.py install [--port COM3] manda tutto al tablet via USB: lui salva il file sulla microSD e riparte
    python tools/sdimage.py try [--port COM3]     fa partire l'immagine per la flash dalla RAM, come farebbe la ROM

Prima si compilano `fw/system` (come dice `usbboot.py`) e `fw/boot`: `cargo build --release`, e per `install`
`cargo build --release --features save --target-dir target-save`.
Formato del file: `crates/rusty-boot`. Salto iniziale dell'immagine: `fw/boot/src/hop.rs`.
"""

import argparse, struct, sys, time
import usbboot
from usbboot import PSRAM, checksum

BOOT = "fw/boot/target/riscv32imafc-unknown-none-elf/release/rusty-starter"
SAVER = BOOT.replace("target", "target-save", 1)
BLOCK, MOST = 512, 8
RAM = range(0x4FF40000, 0x4FFA0000)
DESK = range(0x48800000, 0x49400000)
NOTE = 0x49FFFF00
# Dove la ROM copia l'immagine, e quanto ne copia (docs/avvio-sd.md). Parte dal primo byte.
PLACE, SIZE = 0x4FF80000, 160 * 1024


def inside(to):
    assert to in RAM or to in PSRAM, hex(to)
    return to in RAM


def system(path=usbboot.ELF):
    """Il file per la microSD."""
    parts, symbols = usbboot.load(path)
    assert 0 < len(parts) <= MOST
    words, body = [], b""
    for to, d in parts:
        space = RAM if inside(to) else range(PSRAM.start, DESK.start) if to < DESK.start else range(DESK.stop, 0x4A000000)
        assert to in space and to + -(-len(d) // BLOCK) * BLOCK <= space.stop, f"{to:#x}: non ci sta"
        words += [to, len(d), checksum(d), BLOCK + len(body)]
        body += d + bytes(-len(d) % BLOCK)
    head = b"RUSTYSYS" + struct.pack("<III", 1, symbols["_usb_boot_entry"], len(parts))
    rest = struct.pack(f"<{len(words)}I", *words)
    rest += bytes(BLOCK - len(head) - 4 - len(rest))
    return head + struct.pack("<I", checksum(head + rest)) + rest + body


def loader(path=BOOT):
    """L'immagine per la flash: il salto, la sua tabella, e il programma d'avvio a pezzi."""
    parts, symbols = usbboot.load(path)
    code = next(d[symbols["_hop"] - to :][: symbols["_hop_table"] - symbols["_hop"]] for to, d in parts if to <= symbols["_hop"] < to + len(d))
    ram = [p for p in parts if inside(p[0])]
    psram = [p for p in parts if not inside(p[0])]
    table = len(code)
    listing = table + 4 * (3 + 3 * (len(ram) + 1))
    at = listing + 4 * (1 + 4 * len(psram))
    body, where = b"", {}
    for to, d in ram + psram:
        where[to] = PLACE + at + len(body)
        body += d
    words = [symbols["_usb_boot_entry"], PLACE + listing, 0]
    for to, d in ram:
        words += [where[to], to, len(d)]
    words += [0, 0, 0, len(psram)]
    for to, d in psram:
        words += [to, len(d), checksum(d), where[to]]
    image = code + struct.pack(f"<{len(words)}I", *words) + body
    print(f"programma d'avvio: {len(image)} byte, ce ne stanno {SIZE}")
    assert len(image) <= SIZE
    return image


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("what", choices=["file", "loader", "install", "try"])
    a.add_argument("to", nargs="?")
    a.add_argument("--port", default="COM3")
    a.add_argument("--seconds", type=float, default=30, help="quanto mostrare il registro")
    a.add_argument("--elf", default=usbboot.ELF, help="il sistema da installare")
    a = a.parse_args()
    if a.what in ("file", "loader"):
        open(a.to, "wb").write(system() if a.what == "file" else loader())
    elif a.what == "install":
        data, t = system(a.elf), time.localtime()
        stamp = (t.tm_year - 1980) << 25 | t.tm_mon << 21 | t.tm_mday << 16 | t.tm_hour << 11 | t.tm_min << 5 | t.tm_sec // 2
        assert DESK.start + len(data) <= NOTE
        note = struct.pack("<4sII", b"SAVE", len(data), stamp)
        usbboot.show(usbboot.boot(a.port, SAVER, [(DESK.start, data), (NOTE, note)]), a.seconds)
    else:
        image = loader()
        image += bytes(-len(image) % 4)
        esp = usbboot.catch(a.port)
        block = esp.ESP_RAM_BLOCK
        esp.mem_begin(len(image), -(-len(image) // block), block, PLACE)
        for n in range(0, len(image), block):
            esp.mem_block(image[n : n + block], n // block)
        esp.mem_finish(PLACE)
        usbboot.show(esp._port, a.seconds)


if __name__ == "__main__":
    main()
