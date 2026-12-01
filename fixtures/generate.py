"""Build the golden files directly from the wire tables using Python's stdlib."""

from pathlib import Path
from struct import pack
from zlib import crc32


def geometry(z, attributes):
    positions = pack("<9f", 0, 0, z, 1, 0, z, 0, 1, z)
    streams = (
        pack("<9f", *(0, 0, 1) * 3) + pack("<6f", 0, 0, 1, 0, 0, 1)
        if attributes
        else b""
    )
    header = pack("<IIIBBHIIII", 3, 3, 7 if attributes else 1, 0, 0, 0,
                  32, 68 if attributes else 0, 104 if attributes else 0,
                  128 if attributes else 68)
    return header + positions + streams + pack("<3H2x", 0, 1, 2)


def fixture(name, multi):
    meta = ('{"profile":"static-v1","name":"' + name + '"}').encode("ascii")
    chunks = [(b"META", meta), (b"GEOM", geometry(0, True))]
    if multi:
        chunks.append((b"GEOM", geometry(1, False)))
    offset = 32 + 48 * len(chunks)
    directory = bytearray()
    payload = bytearray()
    for index, (kind, block) in enumerate(chunks, 1):
        padding = -offset % 16
        offset += padding
        payload.extend(bytes(padding))
        directory.extend(pack("<4sIHBBIQQQII", kind, index, 1, 0, 1, crc32(block),
                              offset, len(block), len(block), 0, 0))
        payload.extend(block)
        offset += len(block)
    return pack("<4sHHIIQQ", b"ECHR", 1, 0, 0, len(chunks), 32, offset) + directory + payload


if __name__ == "__main__":
    root = Path(__file__).parent
    for name, multi in [("triangle", False), ("multi-primitive", True)]:
        (root / (name + ".echar")).write_bytes(fixture(name, multi))
