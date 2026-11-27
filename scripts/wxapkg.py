#!/usr/bin/env python3
"""Decrypt and unpack WeChat mini-program packages (V1MMWX / plain wxapkg).

Usage:
    python scripts/wxapkg.py decrypt <input.wxapkg> <output.wxapkg> --appid wx...
    python scripts/wxapkg.py unpack  <input.wxapkg> <output-dir>
    python scripts/wxapkg.py all     <input.wxapkg> <output-dir> --appid wx...

The V1MMWX container used by PC WeChat is laid out as:

    "V1MMWX" | AES-256-CBC(1024 bytes) | XOR(rest)

with the AES key derived from the AppID and a fixed IV, and the tail XORed
with a single byte taken from the AppID.  See docs/reverse-engineering.md for
the full derivation.
"""

from __future__ import annotations

import argparse
import hashlib
import struct
from pathlib import Path

MAGIC = b"V1MMWX"
SALT = b"saltiest"
IV = b"the iv: 16 bytes"


def decrypt(data: bytes, appid: str) -> bytes:
    """Return the decrypted wxapkg bytes."""
    if data[:6] != MAGIC:
        return data

    from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes

    key = hashlib.pbkdf2_hmac("sha1", appid.encode(), SALT, 1000, 32)
    decryptor = Cipher(algorithms.AES(key), modes.CBC(IV)).decryptor()
    head = decryptor.update(data[6:1030]) + decryptor.finalize()

    xor_key = ord(appid[-2])
    tail = bytes(b ^ xor_key for b in data[1030:])

    # The reference implementation writes 1023 of the 1024 decrypted bytes.
    return head[:1023] + tail


def unpack(data: bytes, outdir: Path) -> int:
    """Extract a plain wxapkg into outdir; return the number of files."""
    if data[:1] != b"\xbe":
        raise ValueError(f"not a wxapkg (first byte {data[:1]!r})")

    index_len = struct.unpack_from(">I", data, 5)[0]
    body_len = struct.unpack_from(">I", data, 9)[0]
    if data[13] != 0xED:
        raise ValueError("bad wxapkg marker at offset 13")

    count = struct.unpack_from(">I", data, 14)[0]
    off = 18
    files = []
    for _ in range(count):
        name_len = struct.unpack_from(">I", data, off)[0]
        off += 4
        name = data[off : off + name_len].decode("utf-8")
        off += name_len
        file_off, file_size = struct.unpack_from(">II", data, off)
        off += 8
        if file_off + file_size > len(data):
            raise ValueError(f"truncated entry: {name}")
        files.append((name, file_off, file_size))

    outdir.mkdir(parents=True, exist_ok=True)
    for name, file_off, file_size in files:
        target = outdir / name.lstrip("/")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data[file_off : file_off + file_size])

    print(f"unpacked {count} files (index={index_len}B, body={body_len}B) -> {outdir}")
    return count


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_dec = sub.add_parser("decrypt", help="decrypt a V1MMWX package")
    p_dec.add_argument("input", type=Path)
    p_dec.add_argument("output", type=Path)
    p_dec.add_argument("--appid", required=True)

    p_unp = sub.add_parser("unpack", help="extract a plain package")
    p_unp.add_argument("input", type=Path)
    p_unp.add_argument("output", type=Path)

    p_all = sub.add_parser("all", help="decrypt then extract")
    p_all.add_argument("input", type=Path)
    p_all.add_argument("output", type=Path)
    p_all.add_argument("--appid", required=True)

    args = parser.parse_args()

    if args.cmd == "decrypt":
        raw = args.input.read_bytes()
        args.output.write_bytes(decrypt(raw, args.appid))
        print(f"{args.input} -> {args.output}")
    elif args.cmd == "unpack":
        unpack(args.input.read_bytes(), args.output)
    else:
        raw = decrypt(args.input.read_bytes(), args.appid)
        unpack(raw, args.output)


if __name__ == "__main__":
    main()
