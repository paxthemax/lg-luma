"""Derive assets/fonts/noto-sans-symbols.ttf: what Noto Sans SC has before the CJK blocks and
Inter lacks, such as arrows, Greek and boxed numbers. Run once, when either font changes."""
import sys
from fontTools.ttLib import TTFont
from fontTools import subset

noto, inter, output = sys.argv[1:]
known = set(TTFont(inter).getBestCmap())
font = TTFont(noto)
options = subset.Options()
options.layout_features = []
options.name_IDs = ["*"]
options.notdef_outline = True
subsetter = subset.Subsetter(options=options)
# 1100–11FF is Hangul; the CJK radicals start at 2E80.
subsetter.populate(unicodes=[codepoint for codepoint in font.getBestCmap()
                             if codepoint < 0x2E80 and codepoint not in known
                             and not 0x1100 <= codepoint <= 0x11FF])
subsetter.subset(font)
for tag in ("GDEF", "GPOS", "GSUB", "BASE", "vhea", "vmtx", "VORG"):
    if tag in font:
        del font[tag]
font.save(output)
