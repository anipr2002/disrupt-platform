"""The packets of an Ogg Opus file after its two header packets, each written as a
little-endian u32 length and its bytes; and the pre-skip its OpusHead says, as text.

Usage: python3 -I ogg_packets.py in.ogg out.packets out.preskip
"""

import struct
import sys


def packets(data):
    at = 0
    partial = b""
    while at < len(data):
        assert data[at : at + 4] == b"OggS", "not an Ogg page"
        segments = data[at + 26]
        table = data[at + 27 : at + 27 + segments]
        at += 27 + segments
        for size in table:
            partial += data[at : at + size]
            at += size
            if size < 255:
                yield partial
                partial = b""


def main(source, out, preskip):
    with open(source, "rb") as f:
        all_packets = list(packets(f.read()))
    head = all_packets[0]
    assert head[:8] == b"OpusHead"
    with open(preskip, "w") as f:
        f.write(str(struct.unpack_from("<H", head, 10)[0]))
    with open(out, "wb") as f:
        for packet in all_packets[2:]:
            f.write(struct.pack("<I", len(packet)))
            f.write(packet)


if __name__ == "__main__":
    main(*sys.argv[1:])
