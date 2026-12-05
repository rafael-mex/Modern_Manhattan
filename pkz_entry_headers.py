#!/usr/bin/env python3
"""Analiza cabeceras repetidas de entradas .pkz y busca firmas por entrada."""
import os, struct, collections, math

GAME = os.path.expanduser(
    "~/Applications/Sikarugir/The Amazing Spiderman.app/Contents/SharedSupport/prefix/"
    "drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man"
)
def u32(b,o): return struct.unpack_from("<I", b, o)[0]
def entropy(data):
    if not data: return 0
    c=collections.Counter(data); n=len(data)
    return -sum((v/n)*math.log2(v/n) for v in c.values())

def probe(rel, limit=6739):
    p=os.path.join(GAME,rel)
    with open(p,"rb") as f:
        head=f.read(0x20); count=u32(head,0x10); n=min(count,limit)
        f.seek(0x20); offs=list(struct.unpack("<%dI"%count, f.read(4*count)))
        first4=collections.Counter(); first8=collections.Counter(); first16=collections.Counter()
        heads=[]
        sigs=collections.Counter()
        for i in range(n):
            f.seek(offs[i])
            h=f.read(16)
            heads.append(h)
            first4[h[:4]] += 1
            first8[h[:8]] += 1
            first16[h] += 1
            for sig,label in [(b"DDS ","DDS"),(b"RIFF","RIFF"),(b"CRID","CRID"),
                              (b"\x89PNG","PNG"),(b"\x78\x9c","zlib9c"),(b"\x78\x01","zlib01"),
                              (b"\x78\xda","zlibda"),(b"TEX","TEX"),(b"GO3","GO3"),(b"GRM","GRM")]:
                if h.startswith(sig): sigs[label]+=1
    print("="*78)
    print(rel, f"n={n} entropia_cabeceras={entropy(b''.join(heads)):.3f}")
    print("  first4 mas comunes:", [(k.hex(),v) for k,v in first4.most_common(6)])
    print("  first8 mas comunes:", [(k.hex(),v) for k,v in first8.most_common(6)])
    print("  first16 repetidos:", [(k.hex(),v) for k,v in first16.most_common(3)])
    print("  firmas conocidas:", dict(sigs))

for rel in ["Data/Manhattan.pkz","Data/Common.pkz","Data/01_Tower_030_BiodomeRoom.pkz","Data/BaseSpiderMan.pkz"]:
    probe(rel, 3000)
