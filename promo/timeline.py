"""The single source of timing for the promo: scenes for the picture, cues for the sound.

96 BPM: one beat 0.625 s, one bar 2.5 s. Scene cuts sit on bar lines so picture and music agree.
"""
BPM = 96
BEAT = 60 / BPM
BAR = BEAT * 4
FPS = 60
W, H = 1920, 1080
DURATION = 25 * BAR          # 62.5 s

# (name, start, end) in seconds
SCENES = [
    ("intro", 0.0, 2 * BAR),            # 网课，很多。时间，很少。
    ("brand", 2 * BAR, 4 * BAR),        # icon + 学习通 PLUS
    ("auto", 4 * BAR, 8 * BAR),         # desktop run panel, the five things it does
    ("visible", 8 * BAR, 11 * BAR),     # the quiz panel
    ("steady", 11 * BAR, 14 * BAR),     # network drops, waits, carries on
    ("one", 14 * BAR, 16 * BAR),        # one video at a time
    ("phone", 16 * BAR, 19 * BAR),      # the phone app
    ("signed", 19 * BAR, 21 * BAR),     # signed code updates
    ("local", 21 * BAR, 23 * BAR),      # data stays on the device
    ("end", 23 * BAR, DURATION),        # end card
]

# the five things done automatically (scene "auto"): each appears on a beat with a tick
AUTO_ITEMS = ["视频", "章节检测", "课件", "直播", "作业"]
AUTO_ITEM_T = [4 * BAR + 2 * BEAT + i * BEAT for i in range(5)]      # 11.25 … 13.75

# sound effects: (time, kind)
SFX = (
    [(SCENES[i][1], "whoosh") for i in range(2, len(SCENES))]
    + [(t, "tick") for t in AUTO_ITEM_T]
    + [(2 * BAR + 0.35, "chime"), (19 * BAR + 0.5, "chime"), (21 * BAR + 0.5, "click"),
       (23 * BAR + 0.4, "shimmer"), (11 * BAR + 2.2, "drop"), (11 * BAR + 4.6, "click")]
)


def scene_at(t: float):
    for name, a, b in SCENES:
        if a <= t < b:
            return name, t - a, b - a
    name, a, b = SCENES[-1]
    return name, t - a, b - a
