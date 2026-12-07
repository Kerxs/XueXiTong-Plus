"""Original music and sound effects for the promo, synthesised with numpy (no samples, no loops).

96 BPM, Fmaj7 – Am7 – Dm9 – B♭maj7, one chord per bar. Sections follow promo/timeline.py:
soft pad + plucked arpeggio, a riser into the brand shot, drums and bass from the first product
shot, a breakdown for the privacy shot, and a final chord with a reverb tail.

Output: promo/out/music.wav (48 kHz, 16-bit stereo), peaks at or below -1 dBFS.
"""
from __future__ import annotations

import wave
from pathlib import Path

import numpy as np

import timeline as tl

SR = 48000
N = int(tl.DURATION * SR) + SR // 2
OUT = Path(__file__).resolve().parent / "out"
rng = np.random.default_rng(7)


def hz(midi: float) -> float:
    return 440.0 * 2 ** ((midi - 69) / 12)


# chords as MIDI notes (voiced around middle C), and the bass root
CHORDS = [
    ([53, 57, 60, 64], 41),        # Fmaj7: F A C E
    ([57, 60, 64, 67], 45),        # Am7: A C E G
    ([50, 53, 57, 60, 64], 38),    # Dm9: D F A C E
    ([58, 62, 65, 69], 46),        # B♭maj7: B♭ D F A
]


def chord_at(bar: int):
    return CHORDS[bar % 4]


# ---------- helpers ----------
def at(t: float) -> int:
    return int(round(t * SR))


def add(buf: np.ndarray, start: float, sig: np.ndarray, gain: float = 1.0, pan: float = 0.0) -> None:
    """Mix a mono signal into a stereo buffer (equal-power pan, -1 left … 1 right)."""
    i = at(start)
    if i < 0:
        sig, i = sig[-i:], 0
    n = min(len(sig), len(buf) - i)
    if n <= 0:
        return
    left = np.cos((pan + 1) * np.pi / 4)
    right = np.sin((pan + 1) * np.pi / 4)
    buf[i:i + n, 0] += sig[:n] * gain * left
    buf[i:i + n, 1] += sig[:n] * gain * right


def fft_filter(x: np.ndarray, lo: float = 0.0, hi: float = SR / 2, order: float = 2.0) -> np.ndarray:
    """Zero-phase band-pass with Butterworth-like magnitude slopes."""
    f = np.fft.rfftfreq(len(x), 1 / SR)
    g = np.ones_like(f)
    if hi < SR / 2:
        g /= np.sqrt(1 + (f / hi) ** (2 * order))
    if lo > 0:
        g /= np.sqrt(1 + (lo / np.maximum(f, 1e-6)) ** (2 * order))
    return np.fft.irfft(np.fft.rfft(x) * g, len(x))


def sweep_filter(x: np.ndarray, f0: float, f1: float, q: float = 0.9, steps: int = 48) -> np.ndarray:
    """Band-pass whose centre glides from f0 to f1 (block-wise with overlap-add)."""
    out = np.zeros_like(x)
    block = max(256, len(x) // steps)
    hop = block // 2
    win = np.hanning(block)
    for s in range(0, len(x), hop):
        seg = x[s:s + block]
        if len(seg) < 16:
            break
        frac = min(1.0, s / max(1, len(x) - block))
        fc = f0 * (f1 / f0) ** frac
        y = fft_filter(seg * win[:len(seg)], lo=fc / (1 + q), hi=fc * (1 + q), order=2)
        out[s:s + len(y)] += y
    return out


def env_adsr(n: int, a: float, d: float, s: float, r: float) -> np.ndarray:
    t = np.arange(n) / SR
    total = n / SR
    e = np.where(t < a, t / max(a, 1e-4), 1.0)
    e = np.where((t >= a) & (t < a + d), 1 - (1 - s) * (t - a) / max(d, 1e-4), e)
    e = np.where(t >= a + d, s, e)
    rel = np.clip((total - t) / max(r, 1e-4), 0, 1)
    return e * rel


def saw(freq: float, n: int, phase: float = 0.0) -> np.ndarray:
    t = np.arange(n) / SR
    return 2 * ((t * freq + phase) % 1.0) - 1


def reverb(x: np.ndarray, seconds: float = 2.4, wet: float = 0.3, predelay: float = 0.02) -> np.ndarray:
    """Convolution with decaying stereo-decorrelated noise (one IR per channel)."""
    n_ir = int(seconds * SR)
    t = np.arange(n_ir) / SR
    out = x * (1 - wet)
    for ch in range(2):
        ir = rng.standard_normal(n_ir) * np.exp(-t * 6.9 / seconds)
        ir = fft_filter(ir, lo=180, hi=7000, order=1)
        ir = np.concatenate([np.zeros(int(predelay * SR)), ir])
        ir /= np.sqrt(np.sum(ir ** 2))
        size = 1 << int(np.ceil(np.log2(len(x) + len(ir))))
        y = np.fft.irfft(np.fft.rfft(x[:, ch], size) * np.fft.rfft(ir, size), size)[:len(x)]
        out[:, ch] += y * wet
    return out


# ---------- instruments ----------
def pad_bar(notes, seconds: float, bright: float) -> np.ndarray:
    n = int(seconds * SR)
    sig = np.zeros(n)
    for m in notes:
        for det in (-0.09, 0.0, 0.085):
            sig += saw(hz(m + det), n, rng.random()) / 3
        sig += 0.4 * np.sin(2 * np.pi * hz(m - 12) * np.arange(n) / SR)    # warmth an octave down
    sig = fft_filter(sig, lo=60, hi=500 + 1600 * bright, order=2)
    return sig / len(notes)


def pluck(freq: float, seconds: float, damp: float = 0.996) -> np.ndarray:
    """Karplus–Strong, computed one period at a time (vectorised)."""
    period = int(SR / freq)
    n = int(seconds * SR)
    y = np.zeros(n + period + 2)               # y[0] is a silent sample before the excitation
    y[1:period + 1] = fft_filter(rng.uniform(-1, 1, period * 4), hi=3500)[:period]
    k = period + 1
    while k < n + 1:
        e = min(k + period, n + 1)
        y[k:e] = damp * 0.5 * (y[k - period:e - period] + y[k - period - 1:e - period - 1])
        k = e
    y = y[1:n + 1]
    return y * env_adsr(n, 0.002, 0.05, 1.0, 0.08)


def kick() -> np.ndarray:
    n = int(0.45 * SR)
    t = np.arange(n) / SR
    f = 45 + 85 * np.exp(-t * 28)
    ph = 2 * np.pi * np.cumsum(f) / SR
    body = np.sin(ph) * np.exp(-t * 7.5)
    click = fft_filter(rng.standard_normal(n), lo=1500, hi=6000) * np.exp(-t * 220) * 0.25
    return np.tanh(1.6 * (body + click))


def clap() -> np.ndarray:
    n = int(0.3 * SR)
    t = np.arange(n) / SR
    noise = fft_filter(rng.standard_normal(n), lo=900, hi=5200, order=2)
    e = np.zeros(n)
    for d in (0.0, 0.011, 0.022):
        e += np.where(t >= d, np.exp(-(t - d) * 90), 0) * 0.6
    e += np.exp(-t * 16) * 0.5
    return noise * e


def hat() -> np.ndarray:
    n = int(0.08 * SR)
    t = np.arange(n) / SR
    return fft_filter(rng.standard_normal(n), lo=7000, hi=14000) * np.exp(-t * 70)


def bass_note(freq: float, seconds: float) -> np.ndarray:
    n = int(seconds * SR)
    t = np.arange(n) / SR
    sig = np.sin(2 * np.pi * freq * t) + 0.25 * np.sin(4 * np.pi * freq * t)
    return np.tanh(1.3 * sig) * env_adsr(n, 0.006, 0.12, 0.75, 0.06)


def bell(freq: float, seconds: float = 2.6, ratio: float = 3.5, index: float = 2.2) -> np.ndarray:
    n = int(seconds * SR)
    t = np.arange(n) / SR
    mod = index * np.exp(-t * 3.5) * np.sin(2 * np.pi * freq * ratio * t)
    sig = np.sin(2 * np.pi * freq * t + mod) * np.exp(-t * 2.2)
    sig += 0.35 * np.sin(2 * np.pi * freq * 2.01 * t) * np.exp(-t * 4)
    return sig * env_adsr(n, 0.003, 0.0, 1.0, 0.2)


# ---------- sound effects ----------
def whoosh(seconds: float = 0.9) -> np.ndarray:
    n = int(seconds * SR)
    t = np.arange(n) / SR
    noise = rng.standard_normal(n)
    sig = sweep_filter(noise, 300, 5200, q=0.8)
    shape = np.sin(np.pi * np.clip(t / seconds, 0, 1)) ** 2
    shape *= np.exp(-np.maximum(t - seconds * 0.6, 0) * 6)
    return sig * shape


def tick() -> np.ndarray:
    n = int(0.09 * SR)
    t = np.arange(n) / SR
    tone = np.sin(2 * np.pi * 2350 * t) * np.exp(-t * 60)
    tone += 0.5 * np.sin(2 * np.pi * 4700 * t) * np.exp(-t * 110)
    return tone * env_adsr(n, 0.0015, 0, 1, 0.01)


def ui_click() -> np.ndarray:
    n = int(0.06 * SR)
    t = np.arange(n) / SR
    return (fft_filter(rng.standard_normal(n), lo=1800, hi=6000) * np.exp(-t * 140)
            + 0.6 * np.sin(2 * np.pi * 1200 * t) * np.exp(-t * 90))


def drop() -> np.ndarray:
    """A short falling blip: the network goes away."""
    n = int(0.5 * SR)
    t = np.arange(n) / SR
    f = 880 * np.exp(-t * 4.5)
    return np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-t * 7) * env_adsr(n, 0.004, 0, 1, 0.05)


def chime() -> np.ndarray:
    sig = bell(hz(84), 3.0) + 0.6 * np.pad(bell(hz(91), 2.93), (int(0.07 * SR), 0))[:int(3.0 * SR)]
    return sig


def shimmer() -> np.ndarray:
    n = int(3.5 * SR)
    sig = np.zeros(n)
    for i, m in enumerate([77, 81, 84, 88, 89, 93]):
        b = bell(hz(m), 2.6, ratio=4.0, index=1.2)
        s = int(i * 0.07 * SR)
        sig[s:s + len(b)] += b[:n - s] * (0.8 - i * 0.08)
    return sig


# ---------- arrangement ----------
def music() -> np.ndarray:
    bars = int(np.ceil(tl.DURATION / tl.BAR))
    pad = np.zeros((N, 2))
    arp = np.zeros((N, 2))
    drums = np.zeros((N, 2))
    bass = np.zeros((N, 2))
    end_bar = int(round(tl.SCENES[-1][1] / tl.BAR))           # 23: the end card
    drums_from = int(round(tl.SCENES[2][1] / tl.BAR))         # 4: first product shot
    break_bar = int(round(tl.SCENES[-2][1] / tl.BAR))         # 21: privacy, drums out

    for b in range(bars):
        start = b * tl.BAR
        notes, root = chord_at(b)
        if b >= end_bar:
            notes, root = CHORDS[0]                           # land on F
        if b > end_bar:
            continue
        hold = tl.BAR + 0.6 if b < end_bar else tl.DURATION - start + 0.3
        bright = 0.25 if b < 2 else (0.6 if b < drums_from else 0.85)
        p = pad_bar(notes, hold, bright)
        p *= env_adsr(len(p), 0.5 if b else 1.6, 0.4, 0.85, 0.6 if b < end_bar else 2.5)
        add(pad, start - (0.0 if b == 0 else 0.25), p, 0.22, -0.15)
        add(pad, start - (0.0 if b == 0 else 0.25), np.roll(p, 311), 0.22, 0.15)

        # arpeggio: eighth notes from bar 1, sparser on the end chord
        if 1 <= b < end_bar:
            seq = notes + [notes[1] + 12, notes[2] + 12, notes[-1] + 12, notes[1] + 12]
            for k in range(8):
                m = seq[k % len(seq)] + 12
                gain = 0.11 * (0.8 if k % 2 else 1.0)
                add(arp, start + k * tl.BEAT / 2, pluck(hz(m), 0.9), gain, -0.45 if k % 2 else 0.45)

        if drums_from <= b < end_bar and not (break_bar <= b < end_bar):
            for beat in range(4):
                t0 = start + beat * tl.BEAT
                add(drums, t0, kick(), 0.5)
                if beat in (1, 3):
                    add(drums, t0, clap(), 0.16, 0.1)
                add(drums, t0 + tl.BEAT / 2, hat(), 0.05, 0.3)
            # bass: root on the beat, octave on the off-beat
            for k in range(8):
                f = hz(root + (12 if k % 2 else 0))
                add(bass, start + k * tl.BEAT / 2, bass_note(f, tl.BEAT / 2 * 0.9), 0.20)

    # the end chord's bass, long
    add(bass, end_bar * tl.BAR, bass_note(hz(CHORDS[0][1]), 3.5) * np.exp(-np.arange(int(3.5 * SR)) / SR * 1.2), 0.22)

    # sidechain: the pad ducks with each kick
    duck = np.ones(N)
    for b in range(drums_from, break_bar):
        for beat in range(4):
            i = at(b * tl.BAR + beat * tl.BEAT)
            n = int(0.32 * SR)
            seg = 1 - 0.55 * np.exp(-np.arange(n) / SR * 11)
            duck[i:i + n] = np.minimum(duck[i:i + n], seg[:max(0, min(n, N - i))])
    pad *= duck[:, None]

    # riser into the brand shot
    rise_t0, rise_t1 = tl.SCENES[1][1] - 2.2, tl.SCENES[1][1]
    n = at(rise_t1 - rise_t0)
    r = sweep_filter(rng.standard_normal(n), 200, 6000, q=0.7)
    r *= np.linspace(0, 1, n) ** 2
    add(pad, rise_t0, r, 0.10)

    mix = pad + arp + bass + drums
    return reverb(mix, 2.2, 0.22)


def effects() -> np.ndarray:
    fx = np.zeros((N, 2))
    for t, kind in tl.SFX:
        if kind == "whoosh":
            w = whoosh(0.9)
            add(fx, t - 0.55, w, 0.30, -0.3)
            add(fx, t - 0.55, np.roll(w, 240), 0.30, 0.3)
        elif kind == "tick":
            add(fx, t, tick(), 0.22, 0.0)
        elif kind == "click":
            add(fx, t, ui_click(), 0.28)
        elif kind == "drop":
            add(fx, t, drop(), 0.20)
        elif kind == "chime":
            add(fx, t, chime(), 0.20)
        elif kind == "shimmer":
            add(fx, t, shimmer(), 0.16)
    return reverb(fx, 1.6, 0.25)


def master(x: np.ndarray) -> np.ndarray:
    x = fft_filter_stereo(x, lo=28)
    rms = np.sqrt(np.mean(x ** 2))
    x *= 10 ** (-16 / 20) / max(rms, 1e-9)        # about -16 dBFS RMS (≈ -14 LUFS for this material)
    x = np.tanh(x * 1.1) / 1.1                    # soft limiter
    peak = np.max(np.abs(x))
    ceiling = 10 ** (-1.2 / 20)
    if peak > ceiling:
        x *= ceiling / peak
    # fade the very end
    n = at(1.2)
    x[-n:] *= np.linspace(1, 0, n)[:, None] ** 2
    return x


def fft_filter_stereo(x: np.ndarray, lo: float) -> np.ndarray:
    return np.stack([fft_filter(x[:, c], lo=lo, order=1) for c in range(2)], axis=1)


def write_wav(path: Path, x: np.ndarray) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    data = (np.clip(x, -1, 1) * 32767).astype("<i2")
    with wave.open(str(path), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(data.tobytes())


def main() -> Path:
    mix = master(music() * 0.9 + effects())
    mix = mix[:at(tl.DURATION)]
    path = OUT / "music.wav"
    write_wav(path, mix)
    peak = 20 * np.log10(np.max(np.abs(mix)))
    rms = 20 * np.log10(np.sqrt(np.mean(mix ** 2)))
    print(f"{path}  {len(mix) / SR:.2f} s  peak {peak:.2f} dBFS  rms {rms:.1f} dBFS")
    return path


if __name__ == "__main__":
    main()
