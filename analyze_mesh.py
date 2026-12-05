import os, sys, struct, math, collections
sys.path.insert(0, '.')
from pkz_extract import PkzArchive

G = os.path.expanduser("~/Applications/Sikarugir/The Amazing Spiderman.app/Contents/SharedSupport/prefix/drive_c/Program Files (x86)/Copia de The-Amazing-Spider-man-SteamRIP.com/The Amazing Spider-Man")

def read_pkz(rel):
    a = PkzArchive(os.path.join(G, rel))
    return a.read_until(a.header.total_uncompressed)

def mesh_payload(buf, p):
    size = struct.unpack_from('<I', buf, p + 8)[0]
    return buf[p + 12:p + 12 + size]

def find_geom_records(buf):
    SIG = b'\x26\x00\x00\x00\x01\x00\x01\x00'
    poss = []
    i = 0
    while True:
        i = buf.find(SIG, i)
        if i < 0:
            break
        poss.append(i); i += 1
    out = []
    for p in poss:
        size = struct.unpack_from('<I', buf, p + 8)[0]
        name = buf[p + 48:p + 112].split(b'\0')[0].decode('latin1', 'replace')
        isdds = buf[p + 152:p + 156] == b'DDS '
        out.append((p, size, name, isdds))
    return out

def parse_geom_record(pay, st):
    """Parse a 0x139d record at payload offset st. Returns dict."""
    typ = struct.unpack_from('<I', pay, st)[0]
    sz = struct.unpack_from('<I', pay, st + 8)[0]
    d = st + 12
    v12 = struct.unpack_from('<I', pay, d + 12)[0]
    v16 = struct.unpack_from('<I', pay, d + 16)[0]
    stride = (v12 >> 16) & 0xFFFF
    idx_count = v12 & 0xFFFF
    vtx_count = (v16 >> 16) & 0xFFFF
    extra = v16 & 0xFFFF
    idx_bytes = struct.unpack_from('<I', pay, d + 28)[0]
    idx_off = d + 36
    vdesc_off = idx_off + idx_bytes
    stream_n = struct.unpack_from('<I', pay, vdesc_off)[0]
    vbytes = struct.unpack_from('<I', pay, vdesc_off + 4)[0]
    vtx_off = vdesc_off + 8
    return dict(type=typ, size=sz, stride=stride, idx_count=idx_count,
                vtx_count=vtx_count, extra=extra, idx_bytes=idx_bytes,
                idx_off=idx_off, vdesc_off=vdesc_off, vbytes=vbytes,
                vtx_off=vtx_off, end=st + 12 + sz, stream_n=stream_n)

def analyze(name, buf, p):
    pay = mesh_payload(buf, p)
    print("=" * 100)
    print(name, "payload", len(pay))
    # find 0x139d records
    recs = []
    for st in range(0, len(pay) - 12, 4):
        if struct.unpack_from('<I', pay, st)[0] == 0x139d and pay[st + 4:st + 8] == b'\x01\x00\x01\x00':
            recs.append(st)
    print("geom records:", len(recs))
    for j, st in enumerate(recs):
        r = parse_geom_record(pay, st)
        calc = r['vtx_off'] + r['vtx_count'] * r['stride']
        print(f"\n rec{j} @{st} size={r['size']} stride={r['stride']} idx={r['idx_count']} vtx={r['vtx_count']} extra={r['extra']} idx_bytes={r['idx_bytes']} vbytes={r['vbytes']} streamN={r['stream_n']} vtx_off={r['vtx_off']} endCalc={calc} recEnd={r['end']}")
        # validate vertex layout: try common offsets for unit normals
        V = r['vtx_count']; S = r['stride']; base = r['vtx_off']
        best = []
        for n in range(0, S - 8, 4):
            good = tot = 0
            for v in range(min(V, 400)):
                off = base + v * S + n
                if off + 12 > len(pay):
                    break
                x, y, z = struct.unpack_from('<3f', pay, off)
                if all(math.isfinite(a) for a in (x, y, z)):
                    tot += 1
                    L = math.sqrt(x*x + y*y + z*z)
                    if 0.9 < L < 1.1:
                        good += 1
            if tot > 50:
                best.append((good / tot, n, good, tot))
        best.sort(reverse=True)
        print("   best unit-vector offsets:", [(round(f,2), n, f"{g}/{t}") for f, n, g, t in best[:5]])
        # position finite fraction at offset 0
        fin = 0
        for v in range(V):
            off = base + v * S
            if off + 12 > len(pay):
                break
            x, y, z = struct.unpack_from('<3f', pay, off)
            if all(math.isfinite(a) for a in (x, y, z)):
                fin += 1
        print(f"   finite positions: {fin}/{V}")

if __name__ == '__main__':
    buf = read_pkz("Data/Manhattan.pkz")
    for name, p in [("Sbox_WaterTowerA", 547580605), ("SBox_ParkStatueA", 552076351), ("Sbox_GiantCrane", 552653868), ("Sbox_Donut", 553971070), ("SBox_AntennaB", 557972558)]:
        analyze(name, buf, p)
