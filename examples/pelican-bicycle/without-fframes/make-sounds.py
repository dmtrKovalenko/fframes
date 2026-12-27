"""Synthesises the five sounds both versions of the video use. Needs numpy and ffmpeg.

python3 make-sounds.py ../media
"""

import subprocess
import sys

import numpy as np

SR = 48_000
rng = np.random.default_rng(7)


def t(sec):
    return np.arange(int(sec * SR)) / SR


def pluck(freq, sec, bright=0.5):
    """Karplus-Strong string."""
    n = int(SR / freq)
    buf = rng.uniform(-1, 1, n)
    for _ in range(int((1 - bright) * 6)):
        buf = (buf + np.roll(buf, 1)) / 2
    out = np.empty(int(sec * SR))
    for start in range(0, len(out), n):
        part = out[start : start + n]
        part[:] = buf[: len(part)]
        buf = 0.996 * (buf + np.roll(buf, 1)) / 2
    return out * np.minimum(1, (sec - t(sec)) / 0.05)


def hz(midi):
    return 440 * 2 ** ((midi - 69) / 12)


def noise(sec, low, high):
    n = int(sec * SR)
    spec = np.fft.rfft(rng.normal(size=n))
    f = np.fft.rfftfreq(n, 1 / SR)
    spec[(f < low) | (f > high)] = 0
    x = np.fft.irfft(spec, n)
    return x / np.abs(x).max()


def save(name, x, folder):
    x = np.atleast_2d(x)
    x = np.vstack([x, x]) if x.shape[0] == 1 else x
    pcm = (np.clip(x.T, -1, 1) * 32767).astype("<i2").tobytes()
    subprocess.run(
        f"ffmpeg -v error -y -f s16le -ar {SR} -ac 2 -i - {folder}/{name}.flac".split(),
        input=pcm,
        check=True,
    )


def music():
    beat = 0.5  # 120 bpm: 24 beats in 12 s
    out = np.zeros((2, 12 * SR + SR))

    def add(x, at, gain, pan=0.0):
        i = int(at * SR)
        out[0, i : i + len(x)] += x * gain * (1 - max(0, pan))
        out[1, i : i + len(x)] += x * gain * (1 + min(0, pan))

    chords = [(60, 64, 67, 72), (57, 64, 69, 72), (60, 65, 69, 72), (59, 62, 67, 74)]
    order = [0, 1, 2, 3, 0, 0]
    for bar, c in enumerate(order):
        notes = chords[c]
        start = bar * 4 * beat
        # ukulele: down . down-up . up down-up
        for step, up in [(0, 0), (2, 0), (3, 1), (5, 1), (6, 0), (7, 1)]:
            if bar == 5 and step > 0:
                continue
            for k, n in enumerate(notes[::-1] if up else notes):
                add(pluck(hz(n), 0.9 if bar < 5 else 1.9), start + step * beat / 2 + k * 0.011,
                    0.13 if up else 0.18, -0.25)
        root = hz(notes[0] - 24)
        for b in range(1 if bar == 5 else 2):
            x = t(0.8)
            add(np.sin(2 * np.pi * root * x) * np.exp(-x * 3.5) * np.minimum(1, x * 200),
                start + b * 2 * beat, 0.34)
        if bar < 5:
            for s in range(8):
                x = t(0.05)
                add(noise(0.05, 5000, 14000) * np.exp(-x * 90), start + s * beat / 2,
                    0.07 if s % 2 else 0.035, 0.35)
    # whistled tune: (midi, beat, length)
    tune = [(79, 0, 1), (76, 1, 0.5), (79, 1.5, 0.5), (84, 2, 1.5), (81, 4, 1), (79, 5, 0.5),
            (76, 5.5, 0.5), (72, 6, 1.5), (77, 8, 0.5), (79, 8.5, 0.5), (81, 9, 1), (84, 10, 1),
            (83, 16.5, 0.5), (84, 17, 0.75), (88, 19, 0.5), (86, 19.5, 0.5), (84, 20, 2.5)]
    for n, b, length in tune:
        x = t(length * beat)
        f = hz(n) * (1 + 0.006 * np.sin(2 * np.pi * 5.5 * x) * np.minimum(1, x * 4))
        env = np.minimum(1, x / 0.03) * np.minimum(1, (x[-1] - x) / 0.06)
        add(np.sin(2 * np.pi * np.cumsum(f) / SR) * env, b * beat, 0.11, 0.15)
    return np.tanh(out[:, : 12 * SR] * 1.15)


def bell():
    x = t(1.1)
    ring = sum(a * np.sin(2 * np.pi * f * x) * np.exp(-x * d)
               for f, a, d in [(2093, 0.5, 5), (4310, 0.3, 8), (5920, 0.18, 12), (2101, 0.3, 5)])
    out = np.zeros(int(1.4 * SR))
    for at in (0, 0.125, 0.25):
        i = int(at * SR)
        out[i : i + len(x)] += ring[: len(out) - i] * 0.45
    return out


def splash():
    x = t(0.9)
    return noise(0.9, 500, 7000) * np.exp(-x * 6) * np.minimum(1, x * 90) * 0.8


def gulp():
    x = t(0.42)
    f = 150 + 330 * (x / 0.42) ** 2.2
    return np.sin(2 * np.pi * np.cumsum(f) / SR) * np.sin(np.pi * x / 0.42) ** 0.7 * 0.8


def whoosh():
    x = t(1.3)
    lo, hi = noise(1.3, 200, 900), noise(1.3, 900, 4500)
    k = x / 1.3
    return (lo * (1 - k) + hi * k) * np.sin(np.pi * k**0.7) ** 2 * 0.7


if __name__ == "__main__":
    folder = sys.argv[1]
    for make in (music, bell, splash, gulp, whoosh):
        save(make.__name__, make(), folder)
