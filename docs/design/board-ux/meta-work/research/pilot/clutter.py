import json
import os
import sys
from pathlib import Path

import numpy as np
from PIL import Image
from visual_clutter import Vlc

REGIONS = {
    "dispatch": {
        "needs_you": (16, 160, 1904, 345),
        "initiatives": (16, 360, 1904, 460),
        "issues": (16, 475, 1052, 1062),
        "prs": (1068, 475, 1904, 1062),
    },
    "workspace": {
        "needs_you": (256, 115, 1896, 300),
        "initiatives": (256, 320, 1896, 425),
        "issues": (256, 447, 1065, 1062),
        "prs": (1087, 447, 1896, 1062),
    },
}


def measure(still: Path, scratch: Path, layout: str) -> dict:
    png = scratch / f"{layout}.png"
    Image.open(still).convert("RGB").save(png)
    clutter = Vlc(
        str(png),
        numlevels=3,
        contrast_filt_sigma=1,
        contrast_pool_sigma=3,
        color_pool_sigma=3,
    )
    fc, fc_map = clutter.getClutter_FC(p=1, pix=1)
    se = clutter.getClutter_SE(wlevels=3, wght_chrom=0.0625)
    fc_map = np.asarray(fc_map, dtype=np.float32)
    if fc_map.shape[:2] != (1080, 1920):
        fc_map = np.asarray(Image.fromarray(fc_map).resize((1920, 1080)))
    regions = {
        name: round(float(fc_map[y0:y1, x0:x1].mean()), 2)
        for name, (x0, y0, x1, y1) in REGIONS[layout].items()
    }
    return {
        "feature_congestion": round(float(fc), 2),
        "subband_entropy": round(float(se), 2),
        "regions": regions,
    }


def main() -> None:
    Image.ANTIALIAS = Image.LANCZOS
    g1, scratch = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
    scratch.mkdir(parents=True, exist_ok=True)
    os.chdir(scratch)
    out = {
        layout: measure(g1 / f"{layout}-1920-dark.webp", scratch, layout)
        for layout in REGIONS
    }
    print(json.dumps(out, indent=2))


if __name__ == "__main__":
    main()
