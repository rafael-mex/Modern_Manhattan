#!/usr/bin/env python3
"""Valida el formato PKZ PC: cabecera 28B + tabla acumulada + slots zlib de 0x8000."""
import os, struct, zlib, sys

GAME = os.path.expanduser(
    "~/Applications/Sikarugir/The Amazing Spiderman.app/Contents/SharedSupport/prefix/"
    "drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man"
)
def u32(b,o): return struct.unpack_from("<I", b, o)[0]

def probe(rel, nshow=8):
    p=os.path.join(GAME,rel); size=os.path.getsize(p)
    with open(p,"rb") as f:
        h=f.read(0x1c)
        magic,chunk,base,unk,files,tcomp,tdec = struct.unpack("<7I", h)
        table=list(struct.unpack("<%dI"%files, f.read(4*files)))
    print("="*78)
    print(rel)
    print(f"  magic=0x{magic:08x} chunk=0x{chunk:x} base=0x{base:x} unk=0x{unk:x}")
    print(f"  files={files} total_comp={tcomp} total_dec={tdec} size={size}")
    expect=base+files*chunk
    print(f"  base+files*chunk = {expect} (size {size}, diff {size-expect})")
    print(f"  tabla[0..4]={[hex(x) for x in table[:5]]} table[-1]=0x{table[-1]:x} (total_dec=0x{tdec:x})")
    ok=0; bad=0; sizes=[]
    with open(p,"rb") as f:
        for i in range(min(nshow,files)):
            f.seek(base+i*chunk)
            blob=f.read(chunk)
            try:
                out=zlib.decompress(blob)
                d=zlib.decompressobj(); out2=d.decompress(blob); out2+=d.flush()
                expected=table[i]-(table[i-1] if i>0 else 0)
                print(f"  chunk[{i}] @0x{base+i*chunk:x}: zlib OK out={len(out2)} esperado={expected} "
                      f"delta={len(out2)-expected} head={out2[:8].hex()}")
                sizes.append(len(out2))
            except Exception as e:
                print(f"  chunk[{i}] @0x{base+i*chunk:x}: FALLO {e} head={blob[:8].hex()}")
    # comprobar todos los tamanos de la tabla (sin descomprimir) y coherencia
    deltas=[table[i]-(table[i-1] if i>0 else 0) for i in range(files)]
    print(f"  deltas: min={min(deltas)} max={max(deltas)} suma={sum(deltas)} total_dec={tdec}")
    print(f"  deltas>0x8000: {sum(1 for d in deltas if d>chunk)}  deltas==0: {sum(1 for d in deltas if d==0)}")

for rel in ["Data/Common.pkz","Data/Manhattan.pkz","Data/01_Tower_030_BiodomeRoom.pkz","Data/BaseSpiderMan.pkz"]:
    probe(rel, 6)
