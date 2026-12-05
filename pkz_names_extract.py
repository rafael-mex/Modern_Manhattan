#!/usr/bin/env python3
"""Solo-lectura: descomprime la tabla de nombres de los .pkz y lista extensiones."""
import os, struct, zlib, re, collections, sys

GAME = os.path.expanduser(
    "~/Applications/Sikarugir/The Amazing Spiderman.app/Contents/SharedSupport/prefix/"
    "drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man"
)
def u32(b,o): return struct.unpack_from("<I", b, o)[0]

def extract(rel):
    p=os.path.join(GAME,rel)
    with open(p,"rb") as f:
        head=f.read(0x20); count=u32(head,0x10)
        f.seek(0x20); offs=list(struct.unpack("<%dI"%count, f.read(4*count)))
        first=offs[0]
        # probar desde cada frontera de 64KB hasta first
        best=None
        for start in range(0x8000, first, 0x8000):
            for delta in (0, -16, 16, -32, 32):
                pos=start+delta
                if pos<0: continue
                f.seek(pos)
                blob=f.read(min(first-pos, 8_000_000))
                if blob[:1] != b"\x78": continue
                try:
                    d=zlib.decompressobj()
                    out=d.decompress(blob)
                    out += d.flush()
                    if len(out) > 1000:
                        consumed = len(blob) - len(d.unused_data)
                        best=(pos, len(out), consumed, out)
                        break
                except Exception:
                    pass
            if best: break
        if not best:
            print(rel, "NO se pudo descomprimir tabla de nombres")
            return None
    pos, outlen, consumed, out = best
    print("="*78)
    print(rel, f"count={count} first_data=0x{first:x}")
    print(f"  zlib names @0x{pos:x}, comprimido={consumed}, descomprimido={outlen}, termina en 0x{pos+consumed:x}")
    print("  primeros 512 bytes descomprimidos:")
    for i in range(0, min(512,len(out)), 64):
        c=out[i:i+64]
        print("   ", "".join(chr(x) if 32<=x<127 else "." for x in c))
    # cadenas
    strs=[s.decode("latin-1") for s in re.findall(rb"[\x20-\x7e]{3,}", out)]
    print(f"  cadenas ASCII: {len(strs)}, muestra: {strs[:15]}")
    ext=collections.Counter()
    for s in strs:
        m=re.search(r"\.([A-Za-z0-9]{1,6})$", s)
        if m: ext[m.group(1).lower()] += 1
    print("  extensiones en nombres:", ext.most_common(30))
    return out

if __name__ == "__main__":
    for rel in ["Data/Common.pkz","Data/Manhattan.pkz","Data/ExtraScreen.pkz",
                "Data/01_Tower_030_BiodomeRoom.pkz","Data/BaseSpiderMan.pkz"]:
        if os.path.isfile(os.path.join(GAME,rel)):
            extract(rel)
