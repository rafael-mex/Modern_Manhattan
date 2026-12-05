#!/usr/bin/env python3
"""Sondeo adicional: cola de .pkz, entropia y busqueda de streams zlib internos."""
import os, struct, zlib, math, collections

GAME = os.path.expanduser(
    "~/Applications/Sikarugir/The Amazing Spiderman.app/Contents/SharedSupport/prefix/"
    "drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man"
)

def u32(b,o): return struct.unpack_from("<I", b, o)[0]

def entropy(data):
    if not data: return 0
    c = collections.Counter(data)
    n = len(data)
    return -sum((v/n)*math.log2(v/n) for v in c.values())

def hexdump(data, base=0, n=256):
    for i in range(0, min(len(data),n), 16):
        c = data[i:i+16]
        print(f"  {base+i:08x}  " + " ".join(f"{x:02x}" for x in c) +
              "  " + "".join(chr(x) if 32<=x<127 else "." for x in c))

def tail(path):
    size = os.path.getsize(path)
    with open(path,"rb") as f:
        f.seek(max(0,size-512))
        d = f.read()
    print("="*78)
    print(os.path.basename(path), "tail 512 bytes:")
    hexdump(d, size-len(d), 512)
    # strings en la cola 4MB
    with open(path,"rb") as f:
        f.seek(max(0,size-4_000_000))
        d2 = f.read()
    import re
    s = [x for x in re.findall(rb"[ -~]{6,}", d2) if b"." in x or b"/" in x or b"\\" in x]
    print("cadenas con punto/barra en ultimos 4MB:", len(s))
    for x in s[:20]: print("   ", x[:100].decode("latin-1"))

def scan_zlib(path, off, length):
    with open(path,"rb") as f:
        f.seek(off); data = f.read(length)
    print("="*78)
    print(os.path.basename(path), f"entry@0x{off:x} len={len(data)} entropy={entropy(data):.3f}")
    found = False
    for i in range(0, min(len(data)-2, 8192)):
        if data[i] == 0x78 and data[i+1] in (0x01,0x5e,0x9c,0xda):
            try:
                out = zlib.decompress(data[i:])
                print(f"  zlib @+{i} (0x{data[i]:02x}{data[i+1]:02x}) OK -> {len(out)} bytes, head={out[:16].hex()}")
                found = True
            except Exception:
                pass
        # raw deflate: probar solo cada byte en primeros 512
        if i < 512:
            try:
                out = zlib.decompressobj(-15).decompress(data[i:])
                if len(out) > 256:
                    print(f"  raw-deflate @+{i} OK -> {len(out)} bytes, head={out[:16].hex()}")
                    found = True
            except Exception:
                pass
    if not found:
        print("  sin streams zlib/deflate reconocibles en primeros 8KB")
    print("  primeros 64 bytes:")
    hexdump(data[:64], off, 64)

def main():
    p = os.path.join(GAME, "Data/Manhattan.pkz")
    tail(p)
    p2 = os.path.join(GAME, "Data/Common.pkz")
    tail(p2)
    with open(p,"rb") as f:
        head = f.read(0x40)
        count = u32(head,0x10)
        f.seek(0x20); offs = struct.unpack("<2I", f.read(8))
    scan_zlib(p, offs[0], min(0x20000, offs[1]-offs[0]))
    # entrada 0 de Common
    with open(p2,"rb") as f:
        head = f.read(0x40); count = u32(head,0x10)
        f.seek(0x20); offs2 = struct.unpack("<2I", f.read(8))
    scan_zlib(p2, offs2[0], min(0x20000, offs2[1]-offs2[0]))

if __name__ == "__main__":
    # corregir llamada
    main()
