"""G.726 codewords packed from the most significant bit (AAL2, as ffmpeg writes them)
packed again from the least (RFC 3551 section 4.5.4).

Usage: python3 -I repack.py bits in.raw out.raw
"""

import sys


def main(bits, source, out):
    bits = int(bits)
    data = open(source, "rb").read()
    total = len(data) * 8 // bits
    value = int.from_bytes(data, "big")
    width = len(data) * 8
    words = [(value >> (width - (i + 1) * bits)) & ((1 << bits) - 1) for i in range(total)]
    packed = 0
    for i, word in enumerate(words):
        packed |= word << (i * bits)
    with open(out, "wb") as f:
        f.write(packed.to_bytes((total * bits + 7) // 8, "little"))


if __name__ == "__main__":
    main(*sys.argv[1:])
