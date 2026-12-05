#!/usr/bin/env python3
"""Sonda de solo-lectura de contenedores .pkz de Beenox.
No modifica nada: solo abre en 'rb' y lee cabeceras/muestras.
"""
import struct, sys, zlib, os

GAME = os.path.expanduser(
    "~/Applications/Sikarugir/The Amazing Spiderman.app/Contents/SharedSupport/prefix/"
    "drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man"
)

def u32(b, o):
    return struct.unpack_from("<I", b, o)[0]

def hexdump(b, n=48):
    b = b[:n]
    out = []
    for i in range(0, len(b), 16):
        chunk = b[i:i+16]
        hx = " ".join(f"{c:02x}" for c in chunk)
        asc = "".join(chr(c) if 32 <= c < 127 else "." for c in chunk)
        out.append(f"  {i:04x}  {hx:<47}  {asc}")
    return "\n".join(out)

def probe(path):
    size = os.path.getsize(path)
    with open(path, "rb") as f:
        head = f.read(0x40)
        magic = head[:4]
        f4, f8, fc, f10, f14, f18, f1c = (u32(head, x) for x in (4,8,0xc,0x10,0x14,0x18,0x1c))
        print("=" * 78)
        print(os.path.basename(path), f"size={size} (0x{size:x})")
        print("magic:", magic.hex(), "fields:",
              [hex(x) for x in (f4,f8,fc,f10,f14,f18,f1c)])
        # Interpretacion tentativa: f10 = numero de entradas
        count = f10
        plausible = 0 < count < 1_000_000
        print(f"posible count @0x10 = {count} ({plausible})")
        if not plausible:
            return
        # tabla de offsets desde 0x20
        n_show = min(8, count)
        f.seek(0x20)
        offs_raw = f.read(4 * n_show)
        offs = list(struct.unpack("<%dI" % n_show, offs_raw))
        print("primeros offsets @0x20:", [hex(x) for x in offs])
        # ultimo offset para estimar tabla
        f.seek(0x20 + 4 * (count - 1))
        last = u32(f.read(4), 0)
        print("ultimo offset:", hex(last), "-> count*4+0x20 =", hex(0x20 + 4*count))
        # campos entre fin de tabla y primer offset
        tab_end = 0x20 + 4 * count
        gap = offs[0] - tab_end if offs else 0
        print(f"gap tabla->primer dato = {gap} bytes")
        # heuristica: los offsets son relativos al inicio del archivo?
        if offs and 0 < offs[0] < size:
            for o in offs[:5]:
                if o + 16 <= size:
                    f.seek(o)
                    sample = f.read(64)
                    print(f"\n-- offset {hex(o)} (rel) --")
                    print(hexdump(sample, 48))
                    if sample[:2] in (b"\x78\x9c", b"\x78\x01", b"\x78\xda"):
                        try:
                            d = zlib.decompressobj().decompress(sample)
                            print("   zlib OK, primeros bytes:", d[:16].hex())
                        except Exception as e:
                            print("   zlib intento:", e)
                    if sample[:4] == b"\x04\x22\x4d\x18":
                        print("   LZ4 frame magic")
                    if sample[:4] in (b"DDS ",):
                        print("   DDS texture")
                    if sample[:4] == b"RIFF":
                        print("   RIFF/WAVE")
        # buscar nombres ASCII en la zona de directorio
        f.seek(0)
        chunk = f.read(min(size, 4_000_000))
        import re
        names = re.findall(rb"[ -~]{6,}", chunk)
        interesting = [n for n in names if b"." in n][:25]
        if interesting:
            print("\n-- cadenas con punto (primeras 25) --")
            for n in interesting:
                print("  ", n[:90].decode("latin-1"))

def main():
    files = sys.argv[1:]
    if not files:
        files = ["Data/Manhattan.pkz", "Data/ExtraScreen.pkz",
                 "Data/01_Tower_030_BiodomeRoom.pkz", "Data/Common.pkz"]
    for rel in files:
        p = rel if os.path.isabs(rel) else os.path.join(GAME, rel)
        if os.path.isfile(p):
            probe(p)
        else:
            print("NO EXISTE:", p)

if __name__ == "__main__":
    main()
