#!/usr/bin/env python3
"""Solo-lectura: inventario de la instalacion del juego. No escribe en la carpeta del juego."""
import os, sys, collections

GAME = os.path.expanduser(
    "~/Applications/Sikarugir/The Amazing Spiderman.app/Contents/SharedSupport/prefix/"
    "drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man"
)

def human(n):
    for u in ["B","KB","MB","GB","TB"]:
        if n < 1024 or u == "TB":
            return f"{n:.2f} {u}" if u != "B" else f"{n} {u}"
        n /= 1024

def main():
    ext_count = collections.Counter()
    ext_size = collections.Counter()
    dir_size = collections.Counter()
    total = 0
    files = 0
    for root, dirs, names in os.walk(GAME):
        for fn in names:
            p = os.path.join(root, fn)
            try:
                st = os.stat(p)
                if not os.path.isfile(p):
                    continue
            except OSError:
                continue
            size = st.st_size
            total += size
            files += 1
            ext = os.path.splitext(fn)[1].lower() or "<sin_ext>"
            ext_count[ext] += 1
            ext_size[ext] += size
            rel = os.path.relpath(root, GAME)
            top = rel.split(os.sep)[0] if rel != "." else "<raiz>"
            dir_size[top] += size
    print(f"TOTAL: {files} archivos, {total} bytes ({human(total)})")
    print("\n== RESUMEN POR EXTENSION ==")
    print(f"{'EXT':<14}{'COUNT':>8}{'SIZE':>16}")
    for ext, _ in ext_size.most_common():
        print(f"{ext:<14}{ext_count[ext]:>8}{human(ext_size[ext]):>16}")
    print("\n== PESO POR CARPETA DE PRIMER NIVEL ==")
    for d, s in dir_size.most_common():
        print(f"{human(s):>14}  {d}")

if __name__ == "__main__":
    if not os.path.isdir(GAME):
        sys.exit("No existe GAME: " + GAME)
    main()
