#!/usr/bin/env python3
"""Sonda profunda (solo lectura) de la estructura interna de .pkz y Streams2.dat."""
import struct, os, zlib, sys, re

GAME = os.path.expanduser(
    "~/Applications/Sikarugir/The Amazing Spiderman.app/Contents/SharedSupport/prefix/"
    "drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man"
)

def u32(b,o): return struct.unpack_from("<I", b, o)[0]

def try_decompress(data):
    res = []
    for name, fn in [
        ("zlib", lambda d: zlib.decompress(d)),
        ("raw-deflate", lambda d: zlib.decompress(d, -15)),
        ("gzip", lambda d: zlib.decompress(d, 16+15)),
    ]:
        try:
            out = fn(data)
            if out:
                res.append((name, len(out), out[:16].hex()))
        except Exception:
            pass
    return res

def probe_pkz(path):
    size = os.path.getsize(path)
    with open(path, "rb") as f:
        head = f.read(0x40)
        count = u32(head, 0x10)
        f.seek(0x20)
        offs = list(struct.unpack("<%dI" % count, f.read(4*count)))
        first = offs[0]
        table_end = 0x20 + 4*count
        gap = first - table_end
        print("="*78)
        print(os.path.basename(path), f"size={size} count={count}")
        print(f"tabla offsets: 0x20..0x{table_end:x}; gap={gap}; gap/count={gap/count:.2f}")
        print("header dwords:", [hex(u32(head,i)) for i in range(0,0x20,4)])
        f.seek(table_end)
        meta = f.read(min(gap, 512))
        print("meta primeros 256 bytes:")
        for i in range(0, min(len(meta),256), 16):
            c = meta[i:i+16]
            print(f"  {table_end+i:08x}  " + " ".join(f"{x:02x}" for x in c) +
                  "  " + "".join(chr(x) if 32<=x<127 else "." for x in c))
        # interpretar como registros de tamano fijo
        if count and gap % count == 0:
            rs = gap // count
            print(f"registro candidato: {rs} bytes/entrada")
            if rs in (16,20,24,28,32,36,40):
                for i in range(min(6,count)):
                    rec = meta[i*rs:(i+1)*rs] if (i+1)*rs <= len(meta) else b""
                    if len(rec) >= rs:
                        dw = [hex(u32(rec,j)) for j in range(0,rs,4)]
                        print(f"   entry[{i}] {dw}")
        # probar descompresion en las primeras entradas
        print("pruebas de descompresion (primeras 6 entradas):")
        for i in range(min(6, count-1)):
            start, end = offs[i], offs[i+1]
            n = end - start
            f.seek(start)
            data = f.read(min(n, 1<<20))
            hits = try_decompress(data)
            print(f"   [{i}] off=0x{start:x} csize={n} head={data[:8].hex()} "
                  f"decomp={hits if hits else 'NO'}")
        # buscar firmas conocidas en los primeros 2MB
        f.seek(0)
        chunk = f.read(min(size, 2_000_000))
        for sig, label in [(b"RIFF","RIFF"),(b"RIFX","RIFX"),(b"DDS ","DDS"),
                           (b"BKHD","Wwise BKHD"),(b"WEM","WEM"),(b"\x00\x00\x00\x00","zeros")]:
            idx = chunk.find(sig)
            if idx >= 0:
                print(f"   firma {label} en 0x{idx:x}")

def probe_streams(path):
    size = os.path.getsize(path)
    with open(path, "rb") as f:
        head = f.read(0x100)
    print("="*78)
    print(os.path.basename(path), f"size={size} (0x{size:x})")
    print("primeros 256 bytes:")
    for i in range(0, 0x100, 16):
        c = head[i:i+16]
        print(f"  {i:08x}  " + " ".join(f"{x:02x}" for x in c) +
              "  " + "".join(chr(x) if 32<=x<127 else "." for x in c))
    n = u32(head,0)
    print("posible count @0 =", n, "(0x%x)" % n)
    # modos: dwords hasta offset 0x100
    print("dwords:", [hex(u32(head,i)) for i in range(0,0x80,4)])
    # buscar firmas en todo el archivo por muestreo
    for sig in [b"RIFF", b"RIFX", b"BKHD", b"WEM", b"OggS", b"ID3", b"ftyp"]:
        found = []
        with open(path,"rb") as f:
            pos = 0
            while len(found) < 5:
                f.seek(pos)
                blk = f.read(8_000_000)
                if not blk: break
                i = blk.find(sig)
                if i >= 0:
                    found.append(pos+i)
                    pos = pos+i+1
                else:
                    pos += len(blk)
        if found:
            print(f"firma {sig!r}: {[hex(x) for x in found]}")

def main():
    for rel in ["Data/Manhattan.pkz", "Data/ExtraScreen.pkz",
                "Data/01_Tower_030_BiodomeRoom.pkz", "Data/Common.pkz"]:
        p = os.path.join(GAME, rel)
        if os.path.isfile(p): probe_pkz(p)
    p = os.path.join(GAME, "Data/Streams2.dat")
    if os.path.isfile(p): probe_streams(p)

if __name__ == "__main__":
    main()
