"""Rebuild the embedded MiSans Medium subset for the HRime settings window.

Run this after adding or changing UI strings in `hrime-deployer/src/*.rs`, otherwise
new Chinese characters not present in the subset will fall back to a system font.

Usage:
  python rust/scripts/subset_deployer_font.py --source /path/to/MiSans-Medium-full.ttf

`--source` must point to the full (non-subset) MiSans Medium TTF. Requires fontTools.
"""

import argparse
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

# Punctuation, arrows and common Windows Chinese font names that may appear in
# strings loaded at runtime (e.g. combobox items from system fonts / color names).
EXTRA_CHARS = (
    "，。；：？！（）【】《》「」『』、—…·￥～→−"
    "微软雅黑宋体黑仿楷霞鹜文楷等线思源黑体苹方鸿蒙正黑新细明標楷體轻韵"
)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--source", required=True, help="full MiSans-Medium.ttf path")
    args = parser.parse_args()

    crate_dir = Path(__file__).resolve().parents[1] / "crates" / "hrime-deployer"
    src_dir = crate_dir / "src"
    out_ttf = crate_dir / "assets" / "MiSans-Medium.ttf"

    chars = {chr(c) for c in range(0x20, 0x7F)} | set(EXTRA_CHARS)
    rs_files = list(sorted(src_dir.glob("*.rs")))
    toolbar_rs = crate_dir.parent / "hrime-ui" / "src" / "toolbar.rs"
    if toolbar_rs.exists():
        rs_files.append(toolbar_rs)
    for rs in rs_files:
        for ch in rs.read_text(encoding="utf-8"):
            if ord(ch) >= 0x80 and not ch.isspace():
                chars.add(ch)
    codepoints = sorted(ord(c) for c in chars)

    opts = subset.Options()
    opts.layout_features = ["*"]
    opts.name_IDs = ["*"]
    opts.name_legacy = True
    opts.notdef_outline = True
    opts.drop_tables += ["DSIG"]

    font = subset.load_font(args.source, opts)
    sub = subset.Subsetter(options=opts)
    sub.populate(unicodes=codepoints)
    sub.subset(font)
    out_ttf.parent.mkdir(parents=True, exist_ok=True)
    subset.save_font(font, str(out_ttf), opts)

    cmap = TTFont(str(out_ttf)).getBestCmap()
    missing = [c for c in codepoints if c not in cmap]
    if missing:
        raise SystemExit(f"subset missing {len(missing)} codepoints: {missing[:10]}")
    print(f"wrote {out_ttf} ({out_ttf.stat().st_size} bytes, {len(codepoints)} codepoints)")


if __name__ == "__main__":
    main()
