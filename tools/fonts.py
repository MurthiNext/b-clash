"""Regenerate the embedded icon and digit fonts from the pinned upstream fonts.

Usage:
    python -m pip install fonttools
    python tools/fonts.py

The generated files are committed, so a normal `cargo build` does not need
Python or fontTools. Run this script after changing the Icon enum or the
characters used by `theme::digits`.
"""

import hashlib
import io
import re
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parent.parent
FONT_DIR = ROOT / "assets" / "fonts"
SOURCE_DIR = FONT_DIR / "source"
WIDGETS = ROOT / "src" / "frontend" / "widgets.rs"
DIGITS_MANIFEST = FONT_DIR / "digits.txt"
ICON_OUTPUT = FONT_DIR / "BClashSolid.ttf"
DIGIT_OUTPUT = FONT_DIR / "BarlowCondensed-Digits.ttf"

FA_SOURCE = SOURCE_DIR / "fa-solid-900.ttf"
FA_SHA256 = "f9d6933d04c59a42aca30bd88eec38bb9cbeb69b1547fd550ef73eba0bce7a1a"
BARLOW_SOURCE = SOURCE_DIR / "BarlowCondensed-SemiBold.ttf"
BARLOW_SHA256 = "7b619d14bc2327509a9ef32b0890f709626f7ecc9ff61191c2a4314c5499d2d9"

UNUSED_TABLES = [
    "FFTM",
    "GDEF",
    "GPOS",
    "GSUB",
    "DSIG",
    "hdmx",
    "kern",
    "LTSH",
    "PCLT",
    "VDMX",
]

OFL_TEXT = (
    "This Font Software is licensed under the SIL Open Font License, Version 1.1. "
    "This license is available with a FAQ at: https://openfontlicense.org"
)
OFL_URL = "https://openfontlicense.org"


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def verify_source(path: Path, expected: str) -> None:
    actual = sha256(path)
    if actual != expected:
        sys.exit(f"{path}: sha256 {actual}, expected {expected}")


def name_values(font: TTFont, name_id: int) -> list[str]:
    values = []
    for record in font["name"].names:
        if record.nameID != name_id:
            continue
        try:
            values.append(record.toUnicode())
        except UnicodeDecodeError:
            continue
    return values


def verify_free_source(font: TTFont) -> None:
    families = name_values(font, 1) + name_values(font, 16)
    if not any("Font Awesome 5 Free" in value for value in families):
        sys.exit(f"{FA_SOURCE}: not a Font Awesome 5 Free font: {families}")
    version = " ".join(name_values(font, 5))
    if "5.15.4" not in version:
        sys.exit(f"{FA_SOURCE}: unexpected version: {version}")


def icon_variants() -> list[tuple[str, int]]:
    source = WIDGETS.read_text(encoding="utf-8")
    start = source.index("pub enum Icon {")
    end = source.index("}", start)
    pairs = [
        (name, int(value, 16))
        for name, value in re.findall(
            r"\b([A-Z][A-Za-z0-9_]*)\s*=\s*0x([0-9a-fA-F]{4,6})\b",
            source[start:end],
        )
    ]
    if not pairs:
        sys.exit(f"{WIDGETS}: no icon code points found in the Icon enum")
    if len({code for _, code in pairs}) != len(pairs):
        sys.exit(f"{WIDGETS}: duplicate icon code points")
    return pairs


def digit_characters() -> set[int]:
    text = DIGITS_MANIFEST.read_text(encoding="utf-8")
    characters = text.rstrip("\r\n")
    if "\r" in characters or "\n" in characters:
        sys.exit(f"{DIGITS_MANIFEST}: expected a single line")
    if " " not in characters:
        sys.exit(f"{DIGITS_MANIFEST}: the space character is required")
    return {ord(character) for character in characters}


def subset_font(font: TTFont, unicodes: set[int]) -> None:
    options = subset.Options()
    options.hinting = False
    options.drop_tables += UNUSED_TABLES
    options.layout_features = []
    options.glyph_names = False
    options.notdef_outline = True
    options.recommended_glyphs = False
    options.recalc_timestamp = False
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=sorted(unicodes))
    subsetter.subset(font)


def set_names(font: TTFont, values: dict[int, str]) -> None:
    combinations = {
        (record.platformID, record.platEncID, record.langID)
        for record in font["name"].names
    }
    combinations.update({(1, 0, 0), (3, 1, 0x409)})
    for name_id, value in values.items():
        for platform_id, encoding_id, language_id in combinations:
            font["name"].setName(value, name_id, platform_id, encoding_id, language_id)


def save(font: TTFont) -> bytes:
    font.recalcTimestamp = False
    output = io.BytesIO()
    font.save(output)
    return output.getvalue()


def write_if_changed(path: Path, data: bytes) -> None:
    if path.exists() and path.read_bytes() == data:
        print(f"unchanged {path.relative_to(ROOT)} ({len(data)} bytes)")
        return
    path.write_bytes(data)
    print(f"wrote {path.relative_to(ROOT)} ({len(data)} bytes)")


def build_icons() -> None:
    verify_source(FA_SOURCE, FA_SHA256)
    font = TTFont(FA_SOURCE, recalcTimestamp=False)
    verify_free_source(font)
    variants = icon_variants()
    cmap = font.getBestCmap() or {}
    missing = [(name, code) for name, code in variants if code not in cmap]
    if missing:
        sys.exit(f"{FA_SOURCE}: missing icon code points: {missing}")
    for name, code in variants:
        print(f"  {name:12s} U+{code:04X} {cmap[code]}")
    subset_font(font, {code for _, code in variants})
    set_names(
        font,
        {
            0: "Copyright (c) Font Awesome; subset for B Clash",
            1: "B Clash Solid",
            2: "Solid",
            3: "B Clash Solid; Font Awesome 5 Free 5.15.4 subset",
            4: "B Clash Solid",
            5: "331.524 (Font Awesome version: 5.15.4)",
            6: "BClashSolid",
            10: "Font Awesome 5 Free icon subset for B Clash",
            11: "https://fontawesome.com",
            13: OFL_TEXT,
            14: OFL_URL,
            16: "B Clash Solid",
            17: "Solid",
            18: "B Clash Solid",
            21: "B Clash Solid",
            22: "Solid",
        },
    )
    write_if_changed(ICON_OUTPUT, save(font))


def build_digits() -> None:
    verify_source(BARLOW_SOURCE, BARLOW_SHA256)
    font = TTFont(BARLOW_SOURCE, recalcTimestamp=False)
    for table in font["cmap"].tables:
        if not table.isUnicode():
            continue
        for code in range(0x30, 0x3A):
            glyph = table.cmap.get(code)
            if glyph is not None and not glyph.endswith(".tf"):
                table.cmap[code] = f"{glyph}.tf"
    cmap = font.getBestCmap() or {}
    for glyph in [cmap[code] for code in range(0x30, 0x3A)]:
        if glyph not in font.getGlyphOrder():
            sys.exit(f"{BARLOW_SOURCE}: missing tabular glyph {glyph}")
    subset_font(font, digit_characters())
    write_if_changed(DIGIT_OUTPUT, save(font))


def main() -> None:
    build_icons()
    build_digits()


if __name__ == "__main__":
    main()
