"""Mette file del PC nella radice della microSD del tablet, e toglie le cartelle delle prove.

    python tools/sdload.py --port COM3 file1 file2 ...

Non c'è ancora un modo diretto (docs/piano.md, B5): i file entrano nel programma `apps/src/carico`, si compila un sistema che
lo apre una volta all'avvio (`--features carico`) e lo si installa come fa `sdimage.py install`. Il tablet li scrive, lo dice
nel registro ("carico: finito"), e poi va reinstallato il sistema normale: questo, a ogni avvio, li riscriverebbe.
Un file con lo stesso nome viene sostituito.
"""
import argparse, os, shutil, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
CARICO = os.path.join(ROOT, "apps", "src", "carico")
# Il sistema sta in PSRAM insieme ai programmi delle app: non di più.
MOST = 8 << 20


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("files", nargs="*")
    a.add_argument("--port", default="COM3")
    a = a.parse_args()
    data = os.path.join(CARICO, "data")
    shutil.rmtree(data, ignore_errors=True)
    os.makedirs(data)
    total, rows, names = 0, [], set()
    for i, path in enumerate(a.files):
        name = os.path.basename(path)
        assert name.lower() not in names, f"due file si chiamano {name}"
        names.add(name.lower())
        ext = os.path.splitext(name)[1]
        shutil.copyfile(path, os.path.join(data, f"{i}{ext}"))
        total += os.path.getsize(path)
    assert total <= MOST, f"{total >> 20} MB: troppi per una volta"
    with open(os.path.join(CARICO, "src", "files.rs"), "w", encoding="utf-8") as f:
        f.write("// Lo riscrive `tools/sdload.py`: i file da mettere nella radice della microSD, col loro nome.\n")
        f.write("pub static FILES: &[(&str, &[u8])] = &[\n")
        for i, path in enumerate(a.files):
            ext = os.path.splitext(path)[1]
            name = os.path.basename(path).replace("\\", "\\\\").replace('"', '\\"')
            f.write(f'    ("{name}", include_bytes!("../data/{i}{ext}")),\n')
        f.write("];\n")
    print(f"{len(a.files)} file, {total // 1024} KB")
    try:
        subprocess.run(["cargo", "build", "--release", "--features", "usb-boot carico", "--target-dir", "target-carico"],
                       cwd=os.path.join(ROOT, "fw", "system"), check=True)
        elf = "fw/system/target-carico/riscv32imafc-unknown-none-elf/release/rusty-system"
        subprocess.run([sys.executable, "tools/sdimage.py", "install", "--port", a.port, "--seconds", "60", "--elf", elf], cwd=ROOT, check=True)
    finally:
        # Il programma torna vuoto: il sistema normale non porta file con sé.
        with open(os.path.join(CARICO, "src", "files.rs"), "w", encoding="utf-8") as f:
            f.write("// Lo riscrive `tools/sdload.py`: i file da mettere nella radice della microSD, col loro nome.\n")
            f.write("pub static FILES: &[(&str, &[u8])] = &[];\n")
        shutil.rmtree(data, ignore_errors=True)
        os.makedirs(data)


if __name__ == "__main__":
    main()
