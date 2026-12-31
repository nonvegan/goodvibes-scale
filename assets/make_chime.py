"""Writes chime.wav: four beeps, going up."""
import math, struct, wave
from pathlib import Path

RATE = 44100
NOTES = [(0, 1046.5), (.11, 1318.5), (.22, 1568.0), (.33, 2093.0)]  # seconds, Hz

n = int(RATE * (NOTES[-1][0] + .62))
out = []
for i in range(n):
    t, v = i / RATE, 0.0
    for k, (start, f) in enumerate(NOTES):
        d = t - start
        if d < 0:
            continue
        env = min(1, d / .004) * math.exp(-d * 7.5)
        if k + 1 < len(NOTES):  # damp each beep as the next one starts, so they stay separate
            env *= math.exp(-max(0, t - NOTES[k + 1][0]) * 14)
        v += env * (math.sin(2 * math.pi * f * d) + .25 * math.sin(4 * math.pi * f * d) * math.exp(-d * 8))
    out.append(v * min(1, (n - 1 - i) / (RATE * .05)))
peak = max(map(abs, out))
with wave.open(str(Path(__file__).resolve().parent / "chime.wav"), "wb") as w:
    w.setparams((1, 2, RATE, 0, "NONE", ""))
    w.writeframes(struct.pack(f"<{n}h", *(round(x / peak * .42 * 32767) for x in out)))
