#!/usr/bin/env python3
"""Busca firmas de compresion en payloads .pkz y analiza la zona de nombres/hashes."""
import os, struct, zlib, collections, math

GAME = os.path.expanduser(
    "~/Applications/Sikarugir/The Amazing Spiderman.app/Contents/SharedSupport/prefix/"
    "drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man"
)

def u32(b,o): return struct.unpack_from("<I", b, o)[0]
def entropy(data):
    if not data: return 0
    c=collections.Counter(data); n=len(data)
    return -sum((v/n)*math.log2(v/n) for v in c.values())
def hd(data, base=0, n=128):
    for i in range(0,min(len(data),n),16):
        c=data[i:i+16]
        print(f"  {base+i:08x}  "+" ".join(f"{x:02x}" for x in c)+"  "+"".join(chr(x) if 32<=x<127 else "." for x in c))

SIGS = {
    "zlib-78": None,
    "gzip": b"\x1f\x8b",
    "lz4-frame": b"\x04\x22\x4d\x18",
    "zstd": b"\x28\xb5\x2f\xfd",
    "xz": b"\xfd7zXZ\x00",
    "bzip2": b"BZh",
    "7z": b"7z\xbc\xaf\x27\x1c",
}

def scan_entry(path, idx=0):
    with open(path,"rb") as f:
        head=f.read(0x20); count=u32(head,0x10)
        f.seek(0x20); offs=list(struct.unpack("<%dI"%count, f.read(4*count)))
        start,end=offs[idx],offs[idx+1]
        f.seek(start); data=f.read(end-start)
    print("="*78)
    print(os.path.basename(path), f"entry[{idx}] off=0x{start:x} size={len(data)} entropy={entropy(data):.3f}")
    for name,sig in SIGS.items():
        if sig is None:
            positions=[i for i in range(len(data)-1) if data[i]==0x78 and data[i+1] in (1,0x5e,0x9c,0xda)]
        else:
            positions=[]; p=0
            while True:
                i=data.find(sig,p)
                if i<0: break
                positions.append(i); p=i+1
                if len(positions)>10: break
        print(f"  {name}: {len(positions)} pos {positions[:8]}")
        for i in positions[:4]:
            for fn,label in [(lambda d: zlib.decompress(d),"zlib"),(lambda d: zlib.decompressobj(-15).decompress(d),"raw")]:
                try:
                    out=fn(data[i:])
                    if len(out)>64:
                        print(f"     -> {label} @+{i} OK {len(out)} bytes head={out[:16].hex()}")
                except Exception: pass
    # bloques de 0x8000
    for o in (0x8000, 0x10000, 0x18000, 0x20000):
        if o+32 < len(data):
            print(f"  bloque @0x{o:x}: entropy={entropy(data[o:o+4096]):.2f} head={data[o:o+16].hex()}")
    print("  primeros 32 bytes:", data[:32].hex())

def names_region(rel):
    p=os.path.join(GAME,rel)
    with open(p,"rb") as f:
        head=f.read(0x20); count=u32(head,0x10)
        f.seek(0x20); offs=list(struct.unpack("<%dI"%count, f.read(4*count)))
        table_end=0x20+4*count; first=offs[0]
        f.seek(table_end); meta=f.read(first-table_end)
    # localizar inicio de zona de alta entropia con ventanas de 512
    jump=None
    for i in range(0,len(meta)-512,256):
        e=entropy(meta[i:i+512])
        if e>7.0:
            jump=i; break
    print("="*78)
    print(rel, f"meta={len(meta)} jump_high_entropy={jump} (abs 0x{table_end+(jump or 0):x})")
    if jump is not None:
        region=meta[jump:]
        print(f"  zona alta entropia: {len(region)} bytes ({len(region)/count:.2f}/entrada)")
        for rs in (16,20,24,28,32):
            print(f"   /{rs} = {len(region)/rs:.2f}")
        hd(region, table_end+jump, 160)
        # probar zlib en la zona
        for i in range(0,min(len(region)-2,4096)):
            if region[i]==0x78 and region[i+1] in (1,0x5e,0x9c,0xda):
                try:
                    out=zlib.decompress(region[i:])
                    print(f"   zlib en zona nombres @+{i} OK {len(out)} bytes")
                except Exception: pass

for rel in ["Data/Manhattan.pkz","Data/Common.pkz"]:
    names_region(rel)
for rel in ["Data/Manhattan.pkz","Data/Common.pkz"]:
    scan_entry(os.path.join(GAME,rel),0)
