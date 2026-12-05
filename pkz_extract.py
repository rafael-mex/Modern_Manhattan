#!/usr/bin/env python3
"""Lector de solo lectura para contenedores PKZ de The Amazing Spider-Man (PC).

Formato validado sobre la instalación local:
  - Cabecera de 28 bytes, 7 uint32 little-endian.
  - Tabla de `file_count` offsets acumulados de tamano descomprimido.
  - Tabla secundaria de `file_count` uint32 (IDs no decrecientes; no necesaria
    para extraer).
  - Relleno hasta `data_offset`.
  - `page_count` paginas de `page_size` (0x8000) bytes. Cada pagina empieza por
    una cabecera zlib (78 01) seguida de deflate crudo, sin Adler32 final.
  - La concatenacion de las paginas es el flujo logico del archivo; cada
    entrada es una rebanada segun la tabla acumulada.

Uso:
  python3 pkz_extract.py info   "Data/Common.pkz"
  python3 pkz_extract.py list   "Data/Common.pkz" --limit 20 --names
  python3 pkz_extract.py verify "Data/Common.pkz"
  python3 pkz_extract.py extract "Data/Common.pkz" 0 --out extracted
  python3 pkz_extract.py extract "Data/01_Tower_030_BiodomeRoom.pkz" 365 --out extracted
"""

from __future__ import annotations

import argparse
import os
import re
import struct
import sys
import zlib
from dataclasses import dataclass
from typing import Iterator

MAGIC = 0xBABEB1B0
HEADER = struct.Struct("<7I")


def u32(data: bytes, off: int) -> int:
    return struct.unpack_from("<I", data, off)[0]


def zlib_header_ok(page: bytes) -> bool:
    if len(page) < 2:
        return False
    cmf, flg = page[0], page[1]
    return (cmf & 0x0F) == 8 and ((cmf << 8) | flg) % 31 == 0


@dataclass
class Header:
    magic: int
    page_size: int
    data_offset: int
    max_uncompressed: int
    file_count: int
    total_compressed: int
    total_uncompressed: int


class PkzArchive:
    def __init__(self, path: str):
        self.path = path
        self.size = os.path.getsize(path)
        with open(path, "rb") as f:
            raw = f.read(HEADER.size)
            if len(raw) != HEADER.size:
                raise ValueError(f"{path}: cabecera truncada")
            self.header = Header(*HEADER.unpack(raw))
            if self.header.magic != MAGIC:
                raise ValueError(
                    f"{path}: no es PKZ estandar (magic=0x{self.header.magic:08X})"
                )
            if self.header.page_size <= 0:
                raise ValueError(f"{path}: page_size invalido")
            self.cumulative = list(
                struct.unpack(f"<{self.header.file_count}I", f.read(4 * self.header.file_count))
            )
            self.groups = list(
                struct.unpack(f"<{self.header.file_count}I", f.read(4 * self.header.file_count))
            )
        self.page_count = (self.size - self.header.data_offset) // self.header.page_size
        if self.header.data_offset + self.page_count * self.header.page_size != self.size:
            raise ValueError(f"{path}: tamano no alineado con data_offset/page_size")

    def entry_size(self, index: int) -> int:
        if not 0 <= index < self.header.file_count:
            raise IndexError(index)
        start = 0 if index == 0 else self.cumulative[index - 1]
        return self.cumulative[index] - start

    def entry_offset(self, index: int) -> int:
        return 0 if index == 0 else self.cumulative[index - 1]

    def iter_entries(self) -> Iterator[tuple[int, int, int]]:
        for i in range(self.header.file_count):
            yield i, self.entry_offset(i), self.entry_size(i)

    def read_page(self, index: int) -> bytes:
        off = self.header.data_offset + index * self.header.page_size
        with open(self.path, "rb") as f:
            f.seek(off)
            page = f.read(self.header.page_size)
        if not page:
            return b""
        # Cabecera zlib + deflate crudo. Si no hay cabecera, intentamos zlib
        # completo y, como ultimo recurso, deflate crudo desde el inicio.
        candidates = []
        if zlib_header_ok(page):
            candidates.append((2, -15))
        candidates.append((0, 15))
        candidates.append((0, -15))
        last_error: Exception | None = None
        for skip, wbits in candidates:
            d = zlib.decompressobj(wbits)
            try:
                out = d.decompress(page[skip:])
                out += d.flush()
                if out:
                    return out
            except zlib.error as exc:
                last_error = exc
                # La ultima pagina puede llevar relleno. Recuperamos la salida
                # parcial alimentando en trozos pequenos.
                d = zlib.decompressobj(wbits)
                out = bytearray()
                for pos in range(skip, len(page), 512):
                    try:
                        out += d.decompress(page[pos : pos + 512])
                    except zlib.error:
                        break
                if out:
                    return bytes(out)
        if last_error:
            raise last_error
        return b""

    def read_until(self, needed: int) -> bytes:
        buf = bytearray()
        for page_index in range(self.page_count):
            if len(buf) >= needed:
                break
            buf += self.read_page(page_index)
            if len(buf) >= self.header.total_uncompressed:
                break
        return bytes(buf[: min(len(buf), self.header.total_uncompressed)])

    def read_entry(self, index: int) -> bytes:
        end = self.cumulative[index]
        start = self.entry_offset(index)
        buf = self.read_until(end)
        if len(buf) < end:
            raise ValueError(
                f"entrada {index}: se esperaban {end} bytes y solo hay {len(buf)}"
            )
        return buf[start:end]

    def verify(self) -> dict:
        total = 0
        failures = []
        for i in range(self.page_count):
            try:
                total += len(self.read_page(i))
            except Exception as exc:  # noqa: BLE001 - diagnostico
                failures.append((i, str(exc)))
        return {
            "pages": self.page_count,
            "expected": self.header.total_uncompressed,
            "produced": total,
            "delta": total - self.header.total_uncompressed,
            "failures": failures,
        }


def printable_strings(data: bytes, minimum: int = 4) -> list[str]:
    return [m.group(0).decode("latin-1") for m in re.finditer(rb"[ -~]{%d,}" % minimum, data)]


def cmd_info(args: argparse.Namespace) -> int:
    a = PkzArchive(args.pkz)
    h = a.header
    print(f"archivo       : {args.pkz}")
    print(f"tamano        : {a.size:,} bytes")
    print(f"magic         : 0x{h.magic:08X}")
    print(f"page_size     : 0x{h.page_size:X}")
    print(f"data_offset   : 0x{h.data_offset:X}")
    print(f"max_uncomp.   : {h.max_uncompressed:,} bytes")
    print(f"entradas      : {h.file_count:,}")
    print(f"paginas       : {a.page_count:,}")
    print(f"total comp.   : {h.total_compressed:,} bytes")
    print(f"total uncomp. : {h.total_uncompressed:,} bytes")
    print(f"ratio         : {h.total_uncompressed / max(1, h.total_compressed):.2f}x")
    print(f"layout ok     : {h.data_offset + a.page_count * h.page_size == a.size}")
    print(f"tabla ok      : {a.cumulative[-1] == h.total_uncompressed}")
    return 0


def cmd_list(args: argparse.Namespace) -> int:
    a = PkzArchive(args.pkz)
    limit = args.limit if args.limit is not None else a.header.file_count
    for i, start, size in a.iter_entries():
        if i >= limit:
            break
        line = f"[{i:5d}] off={start:10d} size={size:8d} group={a.groups[i]:6d}"
        if args.names:
            data = a.read_entry(i)[: args.name_bytes]
            strings = printable_strings(data)
            interesting = [s for s in strings if "." in s or "[" in s or " " in s]
            if interesting:
                line += "  " + " | ".join(interesting[:3])
        print(line)
    if limit < a.header.file_count:
        print(f"... ({a.header.file_count - limit} entradas mas)")
    return 0


def cmd_verify(args: argparse.Namespace) -> int:
    a = PkzArchive(args.pkz)
    result = a.verify()
    print(f"paginas        : {result['pages']}")
    print(f"esperado       : {result['expected']:,}")
    print(f"producido      : {result['produced']:,}")
    print(f"delta          : {result['delta']:+,}")
    print(f"fallos         : {len(result['failures'])}")
    for page, error in result["failures"][:10]:
        print(f"  pagina {page}: {error}")
    return 0 if not result["failures"] else 1


def cmd_extract(args: argparse.Namespace) -> int:
    a = PkzArchive(args.pkz)
    os.makedirs(args.out, exist_ok=True)
    indices = args.indices
    if not indices:
        indices = list(range(min(a.header.file_count, args.limit or a.header.file_count)))
    for index in indices:
        data = a.read_entry(index)
        name = f"{os.path.splitext(os.path.basename(args.pkz))[0]}_{index:05d}.bin"
        path = os.path.join(args.out, name)
        with open(path, "wb") as f:
            f.write(data)
        print(f"[{index:5d}] {len(data):8d} bytes -> {path}")
    return 0


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="command", required=True)

    q = sub.add_parser("info", help="Muestra la cabecera y valida el layout")
    q.add_argument("pkz")
    q.set_defaults(func=cmd_info)

    q = sub.add_parser("list", help="Lista entradas")
    q.add_argument("pkz")
    q.add_argument("--limit", type=int)
    q.add_argument("--names", action="store_true", help="Escanea cadenas en la cabecera de cada entrada")
    q.add_argument("--name-bytes", type=int, default=4096)
    q.set_defaults(func=cmd_list)

    q = sub.add_parser("verify", help="Descomprime todas las paginas y comprueba el total")
    q.add_argument("pkz")
    q.set_defaults(func=cmd_verify)

    q = sub.add_parser("extract", help="Extrae una o varias entradas")
    q.add_argument("pkz")
    q.add_argument("indices", nargs="*", type=int)
    q.add_argument("--out", default="extracted")
    q.add_argument("--limit", type=int, help="Si no se indican indices, extrae las primeras N")
    q.set_defaults(func=cmd_extract)
    return p


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        return args.func(args)
    except (OSError, ValueError, zlib.error) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
