"""Quanto possono scendere le pile dei task, calcolato dal programma compilato.

    python tools/stacks.py [elf]

Legge il codice macchina: quanto spazio prende ogni funzione e chi chiama chi. Per ogni task trova la strada
piu' profonda e la confronta con la sua pila. Le chiamate attraverso un puntatore (`dyn`, `Waker`) non si
possono seguire: se ce ne sono lo dice, e li' vale la misura sulla scheda (`rt::usage`, "pila libera").
"""
import glob, os, re, subprocess, sys

sys.setrecursionlimit(10000)
sys.stdout.reconfigure(encoding="utf-8")
elf = sys.argv[1] if len(sys.argv) > 1 else "fw/system/target/riscv32imafc-unknown-none-elf/release/rusty-system"
home = os.environ.get("RUSTUP_HOME") or os.path.expanduser("~/.rustup")
if not glob.glob(f"{home}/toolchains/*/lib/rustlib/*/bin/llvm-objdump*"):
    sys.exit("manca llvm-objdump: rustup component add llvm-tools")
def tool(name, *args):
    exe = glob.glob(f"{home}/toolchains/*/lib/rustlib/*/bin/llvm-{name}*")[0]
    return subprocess.run([exe, *args, elf], capture_output=True, text=True, encoding="utf-8").stdout.splitlines()

head = re.compile(r"^([0-9a-f]{8}) <(.*)>:$")
line = re.compile(r"^\s*([0-9a-f]+):\s+(\S+)\s*(.*)$")
names = {int(r.split()[0], 16): r.split(None, 2)[2] for r in tool("nm", "-C", "--defined-only") if r[:1] != " "}
frames, calls, blind, where = {}, {}, {}, {}
me, regs, strange = None, {}, []
# Senza `--mattr` le istruzioni Zba restano "<unknown>", e sono quelle delle cornici piu' grandi.
for row in tool("objdump", "-d", "--no-show-raw-insn", "--mattr=+zba,+zbb,+zbs,+zbc"):
    if m := head.match(row):
        # Le etichette interne non sono funzioni.
        if not m[2].startswith(".L"):
            me = int(m[1], 16)
            where[m[2]] = me
            frames[me], calls[me], blind[me], regs = 0, set(), 0, {}
        continue
    m = line.match(row)
    if not m or me is None:
        continue
    op, rest = m[2], m[3]
    args = [a.strip() for a in rest.split("<")[0].split(",")]
    if args[0] == "sp" and not op.startswith(("sw", "sb", "sh ", "fsw", "b")):
        n = 0
        if op == "addi" and args[1] == "sp":
            n = int(args[2], 0)
        elif m := re.fullmatch(r"sh([123])add", op):
            n = regs[args[1]] << int(m[1]) if args[2] == "sp" and args[1] in regs else None
        elif op == "andi" and args[1] == "sp":
            # La pila si riallinea a 2^k byte: nel caso peggiore se ne perdono quasi tanti.
            n = int(args[2], 0)
        elif op in ("sub", "add") and args[1] == "sp":
            n = regs.get(args[2]) if op == "add" else -regs[args[2]] if args[2] in regs else None
        elif names.get(me, "").startswith(("rusty_rt::user::", "rusty_user_trap")):
            # Qui si passa dalla pila del kernel a quella dell'app, e ritorno.
            n = 0
        elif names.get(me, "").startswith(("rusty_", "<rusty_")):
            n = None
        if n is None:
            strange.append((names.get(me, hex(me)), row.strip()))
        elif n < 0:
            frames[me] -= n
    elif op == "lui":
        v = int(args[1], 0)
        regs[args[0]] = (v - (1 << 20) if v >= 1 << 19 else v) << 12
    elif op == "li":
        regs[args[0]] = int(args[1], 0)
    elif op == "addi" and args[0] in regs and args[1] == args[0]:
        regs[args[0]] += int(args[2], 0)
    if op in ("jal", "j", "jalr", "jr", "call", "tail"):
        target = re.search(r"<(.*)>$", rest)
        if target:
            if "+0x" not in target[1] and not target[1].startswith(".L"):
                calls[me].add(target[1])
        elif op == "jalr":
            blind[me] += 1
# Un panico ferma tutto: quanto scende lui non conta.
fatal = {f for f in frames if re.search(r"core::panicking|rust_begin_unwind|(unwrap|expect|slice_index|copy_from_slice\w*|len_mismatch)\w*_fail|rust_panic|slice::index::\w*fail|report_overflow|guard::rescue|handle_alloc_error", names.get(f, ""))}
calls = {f: {where[c] for c in to if c in where and where[c] != f and where[c] not in fatal} for f, to in calls.items()}

depth = {}
def deepest(f, open_=()):
    """(byte, strada, ricorsione)"""
    if f in depth:
        return depth[f]
    if f in open_:
        return 0, (), True
    best, loops = (0, ()), False
    for c in calls.get(f, ()):
        n, way, loop = deepest(c, open_ + (f,))
        loops |= loop
        if n > best[0]:
            best = (n, way)
    r = frames.get(f, 0) + best[0], (f,) + best[1], loops
    if not loops or not open_:
        depth[f] = r
    return r

def short(n):
    n = re.sub(r"<[^<>]*>", "", re.sub(r"<[^<>]*>", "", re.sub(r"<[^<>]*>", "", n)))
    return n[:90]

if strange := [(f, row) for f, row in strange if not re.search(r"switch|guard|_start|abort", f)]:
    # Meglio nessuna risposta che una sbagliata: e' gia' successo (2026-12-15).
    sys.exit("Istruzioni sulla pila che non so leggere:\n" + "\n".join(f"  {f[:80]}: {row}" for f, row in strange[:20]))

print("Le cornici piu' grandi:")
for f in sorted(frames, key=frames.get, reverse=True)[:14]:
    print(f"  {frames[f]:6}  {short(names.get(f, hex(f)))}")
# Ogni task: il suo nome, la sua pila e la funzione che esegue stanno nella riga che lo crea.
source = "".join(open(f, encoding="utf-8").read() for f in glob.glob("fw/system/src/*.rs"))
sizes = {n: eval(v.strip("{} ")) for n, v in re.findall(r"static (\w+): ConstStaticCell<Stack<(\{[^}]*\}|\d+)>>", source)}
tasks = re.findall(r'rt::spawn\("(\w+)",[^;]*?(\w+)(?:\[i\])?\.take\(\), (?:move )?\|\| (?:\{\s*)?([^;]*)', source)
# Prima di chiamare il task c'e' la sua cornice d'ingresso, e un'interruzione puo' arrivare nel punto piu' basso:
# il cambio di contesto salva li' i registri (`switch::MAX_FRAME`), e un gestore ci lavora sopra.
RESERVE = 1024
entries = [f for f in frames if "rusty_rt::prepare::entry::<" in names.get(f, "")]
print(f"\nI task, con {RESERVE} byte lasciati alle interruzioni:")
bad = 0
for f in entries:
    n, way, loop = deepest(f)
    reach, todo = set(), [f]
    while todo:
        g = todo.pop()
        if g not in reach:
            reach.add(g)
            todo += calls.get(g, ())
    unseen = sum(blind[g] for g in reach)
    known = " ".join(names.get(g, "") for g in [f, *calls[f], *(h for g in calls[f] for h in calls.get(g, ()))])
    task = next(((t, s) for t, s, body in tasks for c in re.findall(r"([\w:]+)\(", body)
                 if c != "rt::block_on" and re.search(rf"\b{c}\b", known)), None)
    # Questi il compilatore li fonde con la funzione che li crea: si riconoscono da ciò che chiamano.
    for name, sign in (("aiuto", "rusty_gfx::work"), ("rete", "rusty_net::service::run"), ("lampo", "rusty_system::lampo::spawn::{closure")):
        if not task and any(sign in names.get(g, "") for g in reach):
            task = next((t, s) for t, s, _ in tasks if t == name)
    if not task:
        continue
    size = sizes.get(task[1], 0)
    left = size - RESERVE - n
    verdict = "" if not size else "TROPPO POCO" if left < 0 else f"ne avanzano {left}"
    bad += bool(size) and left < 0
    print(f"  {task[0] if task else '?':>9}: {n:6} su {size:6}  {verdict}{'  (ricorsione)' if loop else ''}, {unseen} chiamate non seguite")
    for w in way:
        if frames[w] >= 256:
            print(f"               {frames[w]:6}  {short(names.get(w, hex(w)))}")
# `main` non ha una pila sua: usa cio' che resta della RAM interna.
symbols = {r.split()[2]: int(r.split()[0], 16) for r in tool("nm", "--defined-only")}
if {"_stack_start_cpu0", "_stack_end_cpu0"} <= symbols.keys() and "main" in where:
    n, size = deepest(where["main"])[0], symbols["_stack_start_cpu0"] - symbols["_stack_end_cpu0"]
    # Il sistema la accorcia con `rt::spare`: il resto e' delle app.
    if len(sys.argv) < 2 and (m := re.search(r"const MAIN_STACK: usize = (\d+) \* 1024", open("fw/system/src/main.rs", encoding="utf-8").read())):
        size = int(m[1]) * 1024
    bad += n + RESERVE > size
    print(f"       main: {n:6} su {size:6}  ne avanzano {size - RESERVE - n}")
# Un'app (`python tools/stacks.py <programma con i nomi> <scheda app.toml>`): i due fili hanno la pila `stack` della scheda,
# il secondo `stack.helper` se c'e'.
# Il quadro si dipinge attraverso `&dyn Picture`, che qui non si segue: alla strada di ogni filo si somma il `paint` piu' profondo.
if "_start" in where and len(sys.argv) > 2:
    card = open(sys.argv[2], encoding="utf-8").read()
    size = int(m[1]) * 1024 if (m := re.search(r"^stack = (\d+)", card, re.M)) else 16 * 1024
    paints = [f for f in frames if re.search(r"as rusty_compose::Picture>::paint$", names.get(f, ""))]
    paint = max((deepest(f) for f in paints), default=(0, (), False), key=lambda d: d[0])
    print(f"\nL'app, con pile da {size} byte e {RESERVE} lasciati alle interruzioni:")
    helper = next((f for f in frames if re.search(r"rusty_sdk::helper$", names.get(f, ""))), None)
    # Il secondo filo ha `stack.helper`, se la scheda lo dice.
    size_2 = int(m[1]) * 1024 if (m := re.search(r"^stack\.helper = (\d+)", card, re.M)) else size
    for label, f, size in (("filo 1", where["_start"], size), ("filo 2", helper, size_2)):
        if f is None:
            continue
        n = deepest(f)[0] + paint[0]
        bad += n + RESERVE > size
        print(f"  {label}: {n:6} su {size:6}  {'TROPPO POCO' if n + RESERVE > size else f'ne avanzano {size - RESERVE - n}'}")
    for w in paint[1]:
        if frames[w] >= 256:
            print(f"   paint {frames[w]:6}  {short(names.get(w, hex(w)))}")
sys.exit(bad > 0)
