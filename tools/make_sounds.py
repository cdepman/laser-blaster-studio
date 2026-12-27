"""Makes the app's sounds, but not the two recordings: python3 tools/make_sounds.py OUTPUT_FOLDER (needs numpy)."""
import sys, wave
from pathlib import Path
import numpy as np

RATE = 44100


def t(s):
    return np.arange(int(s * RATE)) / RATE


def hz(note):
    """A note number, 69 is the A at 440 Hz."""
    return 440 * 2 ** ((note - 69) / 12)


def put(track, at, sound, level=1.0):
    i = int(at * RATE)
    track[i:i + len(sound)] += level * sound[:max(0, len(track) - i)]


def bell(note, s=0.9):
    """A music box: the voice of a friendly kitchen appliance."""
    x, f = t(s), hz(note)
    tone = np.sin(2 * np.pi * f * x) + 0.45 * np.exp(-x * 9) * np.sin(2 * np.pi * 3 * f * x) + 0.2 * np.exp(-x * 16) * np.sin(2 * np.pi * 6.27 * f * x)
    return tone * np.exp(-x * 4.2) * np.minimum(1, x / 0.003)


def room(x, wet=0.22):
    """A little echo."""
    y = np.concatenate([x, np.zeros(int(0.5 * RATE))])
    for d, g in ((0.071, 0.6), (0.113, 0.45), (0.167, 0.32), (0.241, 0.2)):
        i = int(d * RATE)
        y[i:i + len(x)] += wet * g * x
    return y


def beat():
    # Quiet and low: the laser is working.
    y = np.zeros(int(.5 * RATE))
    x = t(.16)
    for at, f in ((0, 330), (.15, 440)):
        put(y, at, np.sin(2 * np.pi * f * x) * np.exp(-x * 26) * np.minimum(1, x / .006))
    return y


def ping():
    # One clear sonar ping: the outline is being traced.
    x = t(.8)
    return np.sin(2 * np.pi * 1180 * x) * np.exp(-x * 7) * np.minimum(1, x / .004)


def stopped():
    # Two falling notes: it stopped and all is well.
    y = np.zeros(int(1.1 * RATE))
    put(y, 0, bell(67), .8)
    put(y, .24, bell(60), .9)
    return room(y)


def problem():
    # Three harsh double buzzes. Nothing like the others.
    y = np.zeros(int(1.5 * RATE))
    x = t(.17)
    for i in range(3):
        for k, f in enumerate((392, 277)):
            put(y, i * .46 + k * .18, np.tanh(4 * np.sin(2 * np.pi * f * x)) * np.minimum(1, x / .004) * np.minimum(1, (.17 - x) / .01))
    return y


# How loud each one is, as an average over its loudest part, so none startles after another.
LOUD = {beat: .10, ping: .12, stopped: .22, problem: .32}

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
for make, loud in LOUD.items():
    y = make()
    n = int(.1 * RATE)
    power = np.sqrt(np.convolve(y ** 2, np.ones(n) / n, "same").max())
    y = y * loud / power
    y = np.where(abs(y) > .7, np.sign(y) * (.7 + .25 * np.tanh((abs(y) - .7) / .25)), y)
    with wave.open(str(out / f"{make.__name__}.wav"), "wb") as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(RATE)
        w.writeframes((y * 32767).astype(np.int16).tobytes())
    print(f"{make.__name__:8} {len(y) / RATE:.2f} s, peak {abs(y).max():.2f}")
