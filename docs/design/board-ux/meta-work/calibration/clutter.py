"""Feature Congestion pooled per region, promoted from research/pilot/clutter.py.

Needs visual-clutter 1.0.7 installed without its pinned dependencies, with
numpy, scipy, scikit-image and opencv-python beside it. `measure` raises
ImportError when it is missing, and perception.py records the check as
not measured.
"""

from __future__ import annotations

import os
import tempfile
from pathlib import Path
from typing import Any

Box = tuple[int, int, int, int]


def measure(still: Path, regions: dict[str, Box]) -> dict[str, Any]:
    import numpy as np
    from PIL import Image
    from visual_clutter import Vlc

    Image.ANTIALIAS = Image.LANCZOS
    still = Path(still).resolve()
    with tempfile.TemporaryDirectory() as scratch:
        cwd = os.getcwd()
        os.chdir(scratch)
        try:
            img = Image.open(still).convert("RGB")
            width, height = img.size
            png = Path(scratch) / "still.png"
            img.save(png)
            clutter = Vlc(str(png), numlevels=3, contrast_filt_sigma=1, contrast_pool_sigma=3, color_pool_sigma=3)
            fc, fc_map = clutter.getClutter_FC(p=1, pix=1)
            se = clutter.getClutter_SE(wlevels=3, wght_chrom=0.0625)
        finally:
            os.chdir(cwd)
    fc_map = np.asarray(fc_map, dtype=np.float32)
    if fc_map.shape[:2] != (height, width):
        fc_map = np.asarray(Image.fromarray(fc_map).resize((width, height)))
    pooled = {}
    for name, (x0, y0, x1, y1) in regions.items():
        cell = fc_map[max(y0, 0):min(y1, height), max(x0, 0):min(x1, width)]
        pooled[name] = round(float(cell.mean()), 2) if cell.size else None
    return {
        "feature_congestion": round(float(fc), 2),
        "subband_entropy": round(float(se), 2),
        "regions": pooled,
    }
