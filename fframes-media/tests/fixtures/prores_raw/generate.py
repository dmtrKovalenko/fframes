"""Rebuild both MOV fixtures with Python 3. No external tools or source media.

Original synthetic data for FFmpeg's decoder, not camera or conformance data.
Packet fields follow https://github.com/FFmpeg/FFmpeg/blob/n9.1/libavcodec/prores_raw.c
"""
from pathlib import Path
from struct import pack

W, H, FPS = 30, 14, 25
# Linear sRGB to XYZ D65. The inverse transform should recover linear sRGB.
MATRIX = (0.4123908, 0.3575843, 0.1804808, 0.2126390, 0.7151687,
          0.0721923, 0.0193308, 0.1191948, 0.9505322)


def box(tag, *parts):
    data = b"".join(parts)
    return pack(">I4s", 8 + len(data), tag) + data


def dc(code):
    # One signed DC, then a zero AC count (100) and a final run of 63
    # zeros (code 62). Ending the block explicitly works on FFmpeg 9.0 too.
    value = (code - 32768) // 16
    coefficient = 4096 + 2 * abs(value) - (value < 0)
    return pack(">HH", (coefficient << 3) | 4, 62 << 4)


def tile(r, g1, g2, b):
    return pack(">BB3H", 64, 16, 4, 4, 4) + dc(g2) + dc(g1) + dc(b) + dc(r)


def frame(margins, white, red, blue, gain, matrix=MATRIX, cct=6500):
    # Recommended crop in left/right/top/bottom order. Sensor black is 256.
    header = pack(">Hxx4sHH4B2xH", 88, b"TEST", W, H, *margins, white - 256)
    header += pack(">12fHH8H", red, blue, *matrix, gain, cct, 16, *range(0, 65536, 8192))
    # Two 16x16 tiles. Distinct greens reveal incorrect Bayer phase.
    left = tile(16384, 24576, 40960, 49152)
    right = tile(272, 288, 320, 368)
    return box(b"prrf", header, pack(">HH", len(left), len(right)), left, right, box(b"eomd"))


def movie(shifted=False):
    # Swap red and blue on the third frame, then use a signed camera matrix.
    swapped = tuple(MATRIX[i] for i in (2, 1, 0, 5, 4, 3, 8, 7, 6))
    camera = (0.580, 0.337, 0.033, 0.251, 0.849, -0.100, -0.044, -0.191, 1.324)
    frames = [frame((0, 0, 0, 0), 65535, 1, 1, 1),
              frame((1, 2, 1, 2), 32768, 0.5, 2, 0.25),
              frame((2, 1, 2, 1), 32768, 0.5, 2, 0.25, swapped),
              frame((15, 1, 6, 2), 32768, 1.25, 1.5, 0.25, camera, 0),
              frame((14, 2, 7, 1), 32768, 1.25, 1.5, 0.25, camera, 0)]
    n = len(frames)
    # One video track with all frames in a single chunk.
    ftyp = box(b"ftyp", b"qt  ", bytes(4), b"qt  ")
    identity = pack(">9I", 65536, 0, 0, 0, 65536, 0, 0, 0, 1 << 30)
    mvhd = box(b"mvhd", pack(">12xIIIH10x", FPS, n, 65536, 256), identity, pack(">24xI", 2))
    tkhd = box(b"tkhd", pack(">I8xI4xI16x", 7, 1, n), identity, pack(">II", W << 16, H << 16))
    # Keep half-frame timestamps representable when testing at 50 fps.
    ticks = 100
    mdhd = box(b"mdhd", pack(">12xII4x", FPS * ticks, n * ticks))
    hdlr = box(b"hdlr", bytes(4), b"mhlrvide", bytes(12), b"\x09Synthetic")
    vmhd = box(b"vmhd", pack(">I8x", 1))
    dref = box(b"dref", pack(">4xI", 1), box(b"url ", pack(">I", 1)))
    entry = box(b"aprn", pack(">6xH16xHHII4xH32xHH", 1, W, H, 72 << 16, 72 << 16, 1, 24, 65535))
    stsd = box(b"stsd", pack(">4xI", 1), entry)
    stts = box(b"stts", pack(">4x3I", 1, n, ticks))
    # The second movie presents the same five packets at 0, 301, 302, 303, 400.
    timing = b""
    if shifted:
        timing = box(b"ctts", pack(">4xI", n),
                     *(pack(">II", 1, offset) for offset in (0, 201, 102, 3, 0)))
        # Independent samples that no other sample uses as a reference.
        timing += box(b"sdtp", bytes(4), b"\x28" * n)
    stsc = box(b"stsc", pack(">4x4I", 1, 1, n, 1))
    stsz = box(b"stsz", pack(">4xII", len(frames[0]), n))
    stco = box(b"stco", pack(">4xII", 1, len(ftyp) + 8))
    stbl = box(b"stbl", stsd, stts, timing, stsc, stsz, stco)
    minf = box(b"minf", vmhd, box(b"dinf", dref), stbl)
    track = box(b"trak", tkhd, box(b"mdia", mdhd, hdlr, minf))
    return ftyp + box(b"mdat", *frames) + box(b"moov", mvhd, track)


if __name__ == "__main__":
    Path(__file__).with_name("prores_raw.mov").write_bytes(movie())
    Path(__file__).with_name("prores_raw_ctts.mov").write_bytes(movie(shifted=True))
