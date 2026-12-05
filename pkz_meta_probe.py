#!/usr/bin/env python3
"""Analiza la zona de metadatos (entre tabla de offsets y primer dato) de un .pkz."""
import os, struct, collections, math

GAME = os.path.expanduser(
    "~/Applications/Sikarugir/The Amazing Spiderman.app/Contents/SharedSupport/prefix/"
    "drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man"
)

def u32(b,o): return struct.unpack_from("<I", b, o)[0]
def entropy(data):
    c = collections.Counter(data); n=len(data)
    return -sum((v/n)*math.log2(v/n) for v in c.values())
def hd(data, base=0, n=128):
    for i in range(0,min(len(data),n),16):
        c=data[i:i+16]
        print(f"  {base+i:08x}  "+" ".join(f"{x:02x}" for x in c)+"  "+"".join(chr(x) if 32<=x<127 else "." for x in c))

def probe(rel):
    p=os.path.join(GAME,rel); size=os.path.getsize(p)
    with open(p,"rb") as f:
        head=f.read(0x20); count=u32(head,0x10)
        f.seek(0x20); offs=list(struct.unpack("<%dI"%count, f.read(4*count)))
        table_end=0x20+4*count; first=offs[0]; gap=first-table_end
        f.seek(table_end); meta=f.read(gap)
    print("="*78)
    print(rel, f"count={count} gap={gap}")
    a=list(struct.unpack("<%dI"%count, meta[:4*count]))
    print(f"array A (count u32): min={min(a)} max={max(a)} distintos={len(set(a))}")
    print("  mas comunes:", collections.Counter(a).most_common(6))
    print("  primeros 24:", a[:24])
    rest=meta[4*count:]
    print(f"resto tras A: {len(rest)} bytes ({len(rest)/count:.2f}/entrada)")
    print("  primeros 160 bytes del resto:")
    hd(rest, table_end+4*count, 160)
    print(f"  entropia resto: {entropy(rest):.3f}")
    # interpretar como registros de 24, 16, 12, 8
    for rs in (24,16,12,8):
        if len(rest) % rs == 0:
            print(f"  divisible en registros de {rs} bytes: {len(rest)//rs}")
    for rs in (24,16):
        print(f"  primeros 6 registros de {rs} bytes:")
        for i in range(6):
            rec=rest[i*rs:(i+1)*rs]
            print("    ", " ".join(f"{x:02x}" for x in rec))
    # buscar zona final del gap con estructura distinta
    print("  ultimos 160 bytes del gap:")
    hd(rest[-160:], first-160, 160)
    # entropia por bloques de 4KB
    print("  entropia por bloques 4KB (primeros 12):",
          [round(entropy(rest[i*4096:(i+1)*4096]),2) for i in range(min(12,len(rest)//4096))])

for rel in ["Data/Manhattan.pkz","Data/Common.pkz","Data/ExtraScreen.pkz"]:
    probe(rel)
