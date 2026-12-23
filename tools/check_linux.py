"""Cross-build twice and check the generated Linux x86-64 ELF files."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import struct
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
LINUX = "x86_64-unknown-linux-musl"


def check_elf(data):
    # The musl static PIE has PT_DYNAMIC relocations but needs no dynamic loader.
    if data[:7] != b"\x7fELF\x02\x01\x01" or struct.unpack_from("<HH", data, 16) != (3, 62):
        raise ValueError("expected an ELF64 little-endian x86-64 PIE")
    offset, = struct.unpack_from("<Q", data, 32)
    size, count = struct.unpack_from("<HH", data, 54)
    if size != 56 or not count or offset + count * size > len(data):
        raise ValueError("invalid program header table")
    executable = False
    for index in range(count):
        kind, flags, pos, _, _, length, _, _ = struct.unpack_from("<IIQQQQQQ", data, offset + index * size)
        if pos + length > len(data):
            raise ValueError("invalid segment size")
        if kind == 1 and flags & 1:  # PT_LOAD + PF_X
            executable = True
        if kind == 3:  # PT_INTERP
            raise ValueError("unexpected dynamic loader")
        if kind == 2:  # PT_DYNAMIC
            for tag, _ in struct.iter_unpack("<QQ", data[pos:pos + length]):
                if tag == 0:
                    break
                if tag == 1:  # DT_NEEDED
                    raise ValueError("unexpected shared library dependency")
    if not executable:
        raise ValueError("no executable segment")


def build(cli, folder, name):
    folder.mkdir()
    src = folder / f"{name}.paca"
    shutil.copyfile(ROOT / "examples" / src.name, src)
    exe = folder / name
    subprocess.run([cli, "build", src, "--target", LINUX, "--release", "-o", exe], check=True)
    data = exe.read_bytes()
    check_elf(data)
    cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")).resolve()
    for path in (folder, ROOT, cargo):
        if os.fsencode(path) in data:
            raise ValueError(f"{name}: local build path embedded in output")
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--web", action="store_true", help="include the prepared Linux web SDK")
    args = parser.parse_args()
    cli = args.compiler.resolve(strict=True)
    cases = ["hello", "order", "borrow", "arithmetic"]
    if args.web:
        cases += ["catalog", "echo", "stock"]
    with TemporaryDirectory(prefix="paca Linux ") as tmp:
        for name in cases:
            first = build(cli, Path(tmp) / f"first {name}", name)
            second = build(cli, Path(tmp) / f"second {name}", name)
            if first != second:
                raise SystemExit(f"{name}: output changed across build directories")
            print(f"{name} {len(first)} bytes, static PIE, two builds match, "
                  f"sha256={hashlib.sha256(first).hexdigest()}")


if __name__ == "__main__":
    main()
