"""Dà un nome ai campioni del profilatore (feature `samples` di fw/system).

Il sistema stampa, alla chiusura di un'app, righe come `campione cinema 0x1a2b0 core 0 123`: gruppi di 16 byte di
codice contati dall'inizio del programma. Qui si cercano nella tabella dei simboli del file dell'app compilato senza
`strip`, e si sommano per funzione.

    python tools/campioni.py registro.txt apps/target/riscv32imafc-unknown-none-elf/release/cinema [nome] [funzione]

Con `funzione` (un pezzo del nome) mostra anche i gruppi di codice più caldi dentro di lei, disassemblati con le righe
del sorgente: l'ELF va compilato anche con `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`.
"""

import os
import re
import struct
import sys


def symbols(path):
    """Le funzioni dell'ELF a 32 bit: (inizio, fine, nome), in ordine."""
    d = open(path, "rb").read()
    assert d[:4] == b"\x7fELF" and d[4] == 1, "serve un ELF a 32 bit"
    shoff, = struct.unpack_from("<I", d, 0x20)
    shentsize, shnum = struct.unpack_from("<HH", d, 0x2E)
    sections = [struct.unpack_from("<IIIIIIIIII", d, shoff + i * shentsize) for i in range(shnum)]
    out = []
    for s in sections:
        if s[1] != 2:  # SHT_SYMTAB
            continue
        strtab = sections[s[6]]
        for k in range(s[5] // 16):
            name, value, size, info, _, _ = struct.unpack_from("<IIIBBH", d, s[4] + k * 16)
            if info & 15 != 2 or size == 0:  # STT_FUNC
                continue
            end = d.index(b"\0", strtab[4] + name)
            out.append((value & ~1, (value & ~1) + size, d[strtab[4] + name:end].decode("utf-8", "replace")))
    assert out, "nessun simbolo: va compilato con CARGO_PROFILE_RELEASE_STRIP=false"
    return sorted(out)


def demangle(name):
    """I nomi di Rust: alla vecchia maniera (_ZN...E) senza l'hash, o v0 (_R...) ridotti agli identificatori."""
    if name.startswith("_R"):
        ids, k = [], 2
        while k < len(name):
            m = re.match(r"(\d+)_?", name[k:])
            if m and not name[k - 1].isdigit():
                n, at = int(m.group(1)), k + m.end()
                word = name[at:at + n]
                if len(word) == n and re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", word):
                    ids.append(word)
                    k = at + n
                    continue
            k += 1
        # Via gli hash dei crate (Cs...), restano i nomi veri.
        ids = [i for i in ids if not re.fullmatch(r"[0-9A-Za-z]{11,}", i) or "_" in i]
        return "::".join(ids[-3:]) if ids else name
    m = re.match(r"_ZN(.*)E$", name)
    if not m:
        return name
    rest, parts = m.group(1), []
    while rest and rest[0].isdigit():
        n = int(re.match(r"\d+", rest).group())
        rest = rest[len(str(n)):]
        parts.append(rest[:n])
        rest = rest[n:]
    if parts and re.fullmatch(r"h[0-9a-f]{16}", parts[-1]):
        parts.pop()
    text = "::".join(parts)
    for a, b in (("$LT$", "<"), ("$GT$", ">"), ("$u20$", " "), ("$RF$", "&"), ("$C$", ","), ("..", "::"), ("$u7b$", "{"), ("$u7d$", "}")):
        text = text.replace(a, b)
    return text


def main():
    log, elf = sys.argv[1], sys.argv[2]
    app = sys.argv[3] if len(sys.argv) > 3 else r"\S+"
    syms = symbols(elf)
    starts = [s[0] for s in syms]
    import bisect

    per_fn, cores, total = {}, [0, 0], 0
    for line in open(log, encoding="utf-8", errors="replace"):
        m = re.search(r"campione (%s) (0x[0-9a-f]+) core (\d) (\d+)" % app, line)
        if not m:
            continue
        off, core, n = int(m.group(2), 16), int(m.group(3)), int(m.group(4))
        i = bisect.bisect_right(starts, off + 8) - 1
        name = demangle(syms[i][2]) if i >= 0 and off < syms[i][1] else "?"
        per_fn[(name, core)] = per_fn.get((name, core), 0) + n
        cores[core] += n
        total += n
    print(f"{total} campioni nella classifica (core 0: {cores[0]}, core 1: {cores[1]})")
    # `CAMPIONI_RIGHE`: quante funzioni mostrare (40).
    for (name, core), n in sorted(per_fn.items(), key=lambda t: -t[1])[: int(os.environ.get("CAMPIONI_RIGHE", 40))]:
        print(f"{100 * n / max(1, cores[core]):5.1f}%  core {core}  {n:6}  {name}")

    def fn(off):
        i = bisect.bisect_right(starts, off + 8) - 1
        return demangle(syms[i][2]) if i >= 0 and off < syms[i][1] + 16 else "?"

    edges = {}
    for line in open(log, encoding="utf-8", errors="replace"):
        m = re.search(r"chiamata (%s) (0x[0-9a-f]+) da (0x[0-9a-f]+) (\d+)" % app, line)
        if m:
            # A gruppi di 64 byte: il punto di mezzo.
            key = (fn(int(m.group(2), 16) + 32), fn(int(m.group(3), 16) + 32))
            edges[key] = edges.get(key, 0) + int(m.group(4))
    if len(sys.argv) > 4:
        inside(log, elf, app, syms, starts, sys.argv[4])
    if edges:
        print("\nchi chiama (funzione <- chiamante):")
        for (callee, caller), n in sorted(edges.items(), key=lambda t: -t[1])[:30]:
            print(f"{n:6}  {callee}  <-  {caller}")


def inside(log, elf, app, syms, starts, want):
    """I 12 gruppi da 16 byte più contati nelle funzioni il cui nome contiene `want`, con il loro codice."""
    import bisect
    import glob
    import os
    import subprocess

    hot = {}
    for line in open(log, encoding="utf-8", errors="replace"):
        m = re.search(r"campione (%s) (0x[0-9a-f]+) core (\d) (\d+)" % app, line)
        if not m:
            continue
        off = int(m.group(2), 16)
        i = bisect.bisect_right(starts, off + 8) - 1
        if i >= 0 and off < syms[i][1] and want in demangle(syms[i][2]):
            hot[off] = hot.get(off, 0) + int(m.group(4))
    tool = (glob.glob(os.path.expanduser("~/.rustup/toolchains/*/lib/rustlib/*/bin/llvm-objdump*")) or ["llvm-objdump"])[0]
    total = sum(hot.values())
    print(f"\ndentro {want}: {total} campioni")
    for off, n in sorted(hot.items(), key=lambda t: -t[1])[:12]:
        print(f"\n--- {off:#x}: {n} campioni ({100 * n / max(1, total):.1f}%)")
        out = subprocess.run([tool, "-d", "-l", "--no-show-raw-insn", f"--start-address={off:#x}", f"--stop-address={off + 16:#x}", elf],
                             capture_output=True, text=True).stdout
        for l in out.splitlines():
            if l.startswith(";") or re.match(r"\s+[0-9a-f]+:", l):
                print("   ", l.strip()[:150])


if __name__ == "__main__":
    main()
