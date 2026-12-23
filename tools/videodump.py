"""Rimette in file i video che la prova `scarica` scrive nel registro in base64.

Uso: python tools/videodump.py cartella registro.txt [altri registri...]
Se il PC perde qualche riga, si rifà la prova e si danno tutti i registri: i pezzi si mettono insieme.
Per ogni video (A il più vecchio, B il più nuovo) scrive `<lettera>.avi`, e controlla che non manchi nessuna riga e che il
CRC-32 sia quello calcolato sul tablet.
"""
import base64
import re
import sys
import zlib
from pathlib import Path

out = Path(sys.argv[1])
log = "\n".join(Path(p).read_text(encoding="utf-8", errors="replace") for p in sys.argv[2:])
out.mkdir(parents=True, exist_ok=True)
files = {}
bad = 0
for letter, at, data in re.findall(r"VID ([AB]) ([0-9a-f]{8}) ([A-Za-z0-9+/=]+)$", log, re.M):
    try:
        piece = base64.b64decode(data, validate=True)
        # Una riga tagliata dal filo può essere base64 valido ma corto: vince il pezzo più lungo.
        old = files.setdefault(letter, {}).get(int(at, 16), b"")
        files[letter][int(at, 16)] = max(old, piece, key=len)
    except ValueError:
        bad += 1
print(f"righe rovinate dal filo: {bad}")
ends = {l: (int(n), c) for l, n, c in re.findall(r"VID ([AB]) fine (\d+) ([0-9a-f]{8})", log)}
for letter, pieces in sorted(files.items()):
    body = bytearray()
    holes = 0
    for at in sorted(pieces):
        if at < len(body):
            continue
        if at > len(body):
            holes += 1
            print(f"{letter}: mancano i byte da {len(body)} a {at}")
            body += bytes(at - len(body))
        body += pieces[at]
    size, crc = ends.get(letter, (None, None))
    mine = f"{zlib.crc32(body):08x}"
    (out / f"{letter}.avi").write_bytes(body)
    verdict = "giusto" if (size == len(body) and crc == mine and holes == 0) else "SBAGLIATO"
    print(f"{letter}: {len(body)} byte (il tablet ne dice {size}), buchi {holes}, crc {mine} contro {crc}: {verdict}")
