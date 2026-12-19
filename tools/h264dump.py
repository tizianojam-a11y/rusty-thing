"""Rimette in file il flusso H.264 che la prova `h264-test` scrive nel log in esadecimale.

Uso: python tools/h264dump.py log.txt cartella
Per ogni quadro scrive `<nome>.raw` (il flusso del chip così com'è) e `<nome>.h264` (SPS, PPS, codice d'inizio e
intestazione NAL nostri, poi il flusso del chip, che comincia dall'intestazione di fetta),
e prova a darli a ffprobe se c'è.
"""
import re
import shutil
import subprocess
import sys
from pathlib import Path

log = Path(sys.argv[1]).read_text(encoding="utf-8", errors="replace")
out = Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=True)
parts = {}
for name, at, data in re.findall(r"H264 (\w+) ([0-9a-f]{6}) ([0-9a-f]+)", log):
    # Ogni quadro ha due pezzi che ripartono da zero: prima le intestazioni, poi il flusso del chip.
    pieces = parts.setdefault(name, [])
    if int(at, 16) == 0:
        pieces.append(bytearray())
    pieces[-1] += bytes.fromhex(data)
for name, pieces in parts.items():
    if len(pieces) < 2:
        print(name, "incompleto")
        continue
    head, raw = pieces[0], pieces[1]
    (out / f"{name}.raw").write_bytes(raw)
    (out / f"{name}.h264").write_bytes(head + raw)
    print(f"{name}: intestazioni {len(head)} byte, flusso {len(raw)} byte, inizio {raw[:24].hex(' ')}")
    if shutil.which("ffprobe"):
        r = subprocess.run(["ffprobe", "-v", "error", "-show_entries", "stream=width,height,profile,level", "-of", "compact", str(out / f"{name}.h264")], capture_output=True, text=True)
        print(r.stdout.strip(), r.stderr.strip()[:400])
