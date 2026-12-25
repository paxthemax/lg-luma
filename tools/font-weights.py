"""Freeze the bundled variable fonts at the weights Luma draws, one static face each."""
import json
import sys
from pathlib import Path
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from fontTools import subset

directory = Path(sys.argv[1])
font = TTFont(directory / "font.ttf")
axes = {axis.axisTag for axis in font["fvar"].axes} if "fvar" in font else set()


def save_face(instance, path):
    # glyph-pack reads cmap, horizontal metrics and outlines, not layout tables.
    for tag in ("GDEF", "GPOS", "GSUB", "BASE", "vhea", "vmtx"):
        if tag in instance:
            del instance[tag]
    instance.save(path)


for weight in (350, 400, 450, 500, 550, 600, 650, 800):
    values = {"wght": weight} if "wght" in axes else {}
    instance = instantiateVariableFont(font, values, inplace=False) if axes else font
    save_face(instance, directory / f"font-{weight}.ttf")


def is_hebrew(codepoint):
    # Keep in sync with is_hebrew() in src/bidi.rs, which routes these to font-he.
    return 0x0590 <= codepoint <= 0x05FF or 0xFB1D <= codepoint <= 0xFB4F


def fallback(path, keep, family, prefix):
    font = TTFont(path)
    options = subset.Options()
    options.layout_features = []
    options.name_IDs = ["*"]
    subsetter = subset.Subsetter(options=options)
    subsetter.populate(unicodes=[codepoint for codepoint in font.getBestCmap() if keep(codepoint)])
    subsetter.subset(font)
    for weight in (400, 500):
        # Pin every other axis (Noto Sans Hebrew also has wdth) at its default.
        values = {axis.axisTag: axis.defaultValue for axis in font["fvar"].axes}
        values["wght"] = weight
        instance = instantiateVariableFont(font, values, inplace=False)
        # Derived subsets use their own family name while retaining copyright/license tables.
        style = "Regular" if weight == 400 else "Medium"
        for name_id, value in [(1, family), (2, style), (4, f"{family} {style}"),
                               (6, f"{family.replace(' ', '')}-{style}"), (16, family), (17, style)]:
            instance["name"].setName(value, name_id, 3, 1, 0x409)
        save_face(instance, directory / f"{prefix}-{weight}.ttf")


# Symbols Inter lacks, from tools/font-symbols.py.
fallback(sys.argv[2], lambda codepoint: True, "Luma Symbols", "font-symbols")
# Inter has no Hebrew; Hebrew comes from Noto Sans Hebrew.
fallback(sys.argv[3], is_hebrew, "Luma HE", "font-he")

# A character no face draws would show as a box on the TV.
drawn = set(font.getBestCmap())
for path in sys.argv[2:4]:
    drawn |= set(TTFont(path).getBestCmap())
missing = {character for texts in json.loads(Path(sys.argv[4]).read_text()).values()
           for text in texts.values() for character in text
           if ord(character) >= 0x20 and ord(character) not in drawn}
if missing:
    sys.exit(f"No bundled font draws {' '.join(sorted(missing))}, used in messages.json.")
