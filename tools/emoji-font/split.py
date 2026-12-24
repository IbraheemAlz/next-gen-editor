#!/usr/bin/env python3
"""The colour emoji face in files of 1 to 2 MB (issue #908).

    python3 -I tools/emoji-font/split.py NotoColorEmoji.ttf
    NGE_UPDATE_FONT_RANGES=1 cargo test -p harness-fonts

Noto Color Emoji is one picture of about 2.7 KB per emoji, 11 MB in all, and a
document holds a handful of them. The shell loads a face when a page needs what
it draws (`on_demand` of `ts/public/fonts.json`), so the face is cut into parts
that each draw their emoji exactly as the whole one does.

A part is the closure of its characters: it has EVERY picture the whole face
has for them, alone and in sequence. So a part that has all the characters of
an emoji draws it right, whichever else is loaded, and the editor asks for one
part per emoji (`FontStack::resolve_color_cluster`, `planOnDemand`). The cut
follows from the font's own sequences:

- the first part: faces, hearts, what goes with good wishes, the signs, and
  whatever has skin tones but no gender (hands, children);
- what one person does (a man with a rocket is an astronaut);
- what stands for two people (couples, families);
- the persons that have a gender (runners, police officers);
- everything else in the order of the characters; the flags are one piece.

A character that belongs to sequences of several parts is in each of them. The
script checks that every sequence is in a part and that the parts together are
at most 5 % larger than the whole face.

Needs fontTools 4.61.1 (`python3-fonttools`). The output is the same on every
run. The source is version 2.051 of the font, from
https://github.com/googlefonts/noto-emoji/releases/tag/v2.051 (Ubuntu's package
fonts-noto-color-emoji 2.051-1build1 has the same file).
"""

import hashlib
import json
import os
import re
import sys
from collections import defaultdict

sys.path.append("/usr/lib/python3/dist-packages")  # `python3 -I` leaves it out

from fontTools import subset
from fontTools.ttLib import TTFont

SOURCE_SHA256 = "9fd0a3d0ce84d77e3185dfbae77bd1abf3926aa49a032e354d076c4f17151f10"
ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
OUT = os.path.join(ROOT, "ts", "public", "fonts")
MANIFEST = os.path.join(ROOT, "ts", "public", "fonts.json")
NAME = "NotoColorEmoji-{}.ttf"
FONT_ID = "noto-emoji-{}"

# A part is held to this much of pictures; its tables come on top (60 KB).
MAX_PICTURES = 1_900_000
MAX_GROWTH = 1.05

TONES = set(range(0x1F3FB, 0x1F400))
# What turns a person into a man or a woman, or to the right.
GENDER, RIGHT = {0x2640, 0x2642}, {0x27A1}
JOINER = 0x200D
# "Shown as a picture". It has none itself: the face says behind which of its
# characters it may stand.
AS_PICTURE = 0xFE0F
ADULTS = {0x1F468, 0x1F469, 0x1F9D1}
CHILDREN = {0x1F466, 0x1F467, 0x1F476, 0x1F9D2}
# A flag is two letters, or the black one with tags, or a bare one with a sign.
TAGS = set(range(0xE0020, 0xE0080))
FLAGS = set(range(0x1F1E6, 0x1F200)) | {0x1F3F3, 0x1F3F4} | TAGS
# What the editor does not name when it asks for an emoji: every text face has
# it, or nobody is meant to see it (`layout::missing_text`).
UNNAMED = set(range(0x7F)) | {JOINER} | TAGS

# Faces, hearts, the marks of feeling and of a feast, which text has most of
# (UTS #51 has no property for them).
FEELINGS = [
    (0x2639, 0x263A), (0x2763, 0x2764), (0x1F338, 0x1F339), (0x1F381, 0x1F382),
    (0x1F388, 0x1F38A), (0x1F440, 0x1F440), (0x1F47B, 0x1F480), (0x1F48B, 0x1F48C),
    (0x1F490, 0x1F490), (0x1F493, 0x1F49F), (0x1F4A2, 0x1F4AF), (0x1F525, 0x1F525),
    (0x1F5A4, 0x1F5A4), (0x1F600, 0x1F644), (0x1F648, 0x1F64A), (0x1F90D, 0x1F917),
    (0x1F920, 0x1F92F), (0x1F970, 0x1F97A), (0x1F9D0, 0x1F9D0), (0x1F9E1, 0x1F9E1),
    (0x1FA75, 0x1FA77), (0x1FAE0, 0x1FAE9),
]  # fmt: skip


class Face:
    """The characters, the pictures and the sequences of a colour face."""

    def __init__(self, font):
        self.cmap = font.getBestCmap()
        self.as_picture = {
            char
            for table in font["cmap"].tables
            if table.format == 14
            for char, _ in table.uvsDict.get(AS_PICTURE, [])
        }
        self.bytes = {}
        for strike in font["CBDT"].strikeData:
            for glyph, picture in strike.items():
                self.bytes[glyph] = len(picture.data)
        of_glyph = defaultdict(list)
        for char, glyph in sorted(self.cmap.items()):
            of_glyph[glyph].append(char)
        # (characters in order, picture) of every sequence that is one picture.
        self.sequences = []
        for lookup in font["GSUB"].table.LookupList.Lookup:
            for table in lookup.SubTable:
                for first, ligatures in getattr(table, "ligatures", {}).items():
                    for lig in ligatures:
                        parts = [of_glyph[g][0] for g in [first, *lig.Component]]
                        self.sequences.append((parts, lig.LigGlyph))
        self.sequences_of = defaultdict(list)
        for sequence in self.sequences:
            for char in set(sequence[0]):
                self.sequences_of[char].append(sequence)

    def pictures(self, chars):
        """The bytes of the pictures of `chars`, alone and in sequence."""
        glyphs = {self.cmap[c] for c in chars}
        for parts, glyph in self.sequences:
            if chars.issuperset(parts):
                glyphs.add(glyph)
        return sum(self.bytes.get(g, 0) for g in glyphs)


def in_ranges(char, ranges):
    return any(a <= char <= b for a, b in ranges)


def cut(face):
    """The characters of every part, in the order they are asked for."""
    modifiers = TONES | GENDER | RIGHT | {JOINER}
    everybody = ADULTS | CHILDREN
    signs = {c for c in face.cmap if c < 0x3300 and c > 0x7F} - modifiers

    # What a person holds or stands beside, and what stands between two.
    roles, pairs = set(), set()
    for parts, _ in face.sequences:
        people = [c for c in parts if c in everybody]
        others = set(parts) - everybody - modifiers
        if len(people) > 1:
            pairs |= others
        elif ADULTS & set(people):
            roles |= others
    roles -= pairs

    flags = {c for c in face.cmap if c in FLAGS}
    for parts, _ in face.sequences:
        if FLAGS & set(parts):
            flags |= set(parts) - modifiers

    first, persons, rest = set(), [], []
    for char in sorted(set(face.cmap) - modifiers - FLAGS - ADULTS):
        own = [p for p, _ in face.sequences_of[char] if set(p) <= modifiers | {char}]
        if any(GENDER & set(p) for p in own):
            persons.append({char})
        elif own or in_ranges(char, FEELINGS) or char in signs or char < 0x7F:
            first.add(char)
        else:
            rest.append({char})
    rest.insert(0, flags)

    parts = [first, ADULTS | roles, ADULTS | CHILDREN | pairs]
    for items in (persons, rest):
        parts += shelves(face, items, modifiers)
    return parts, modifiers


def shelves(face, items, modifiers):
    """`items` in order on as few equal shelves as `MAX_PICTURES` allows."""
    alone = face.pictures(modifiers)
    sizes = [face.pictures(item | modifiers) - alone for item in items]
    count = -(-sum(sizes) // MAX_PICTURES)
    out = [set() for _ in range(count)]
    filled = 0
    for item, size in zip(items, sizes):
        out[min(count - 1, (filled + size // 2) * count // sum(sizes))] |= item
        filled += size
    return out


def complete(face, parts, modifiers):
    """Every part with the characters its sequences take from others."""
    for parts_of_sequence, _ in face.sequences:
        chars = set(parts_of_sequence)
        if any(chars <= part | modifiers for part in parts):
            continue
        head = next(c for c in parts_of_sequence if c not in modifiers)
        next(p for p in parts if head in p).update(chars - modifiers)
    out = []
    for part in parts:
        used = set()
        for sequence, _ in face.sequences:
            if set(sequence) - modifiers <= part:
                used |= set(sequence) & modifiers
        out.append(part | used)
    out[0] |= modifiers
    return out


def write(source, chars, path):
    options = subset.Options()
    options.layout_features = ["*"]
    options.name_IDs = ["*"]
    options.name_languages = ["*"]
    options.notdef_outline = True
    options.recalc_timestamp = False
    font = TTFont(source, recalcTimestamp=False)
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=chars | {AS_PICTURE})
    subsetter.subset(font)
    font.save(path)
    return os.path.getsize(path)


def check(whole, parts, sizes, source):
    """Every sequence is in a part, and no part lacks one it is asked for."""
    faces = [Face(TTFont(path)) for path, _ in parts]
    for (_, chars), face in zip(parts, faces):
        assert set(face.cmap) == set(chars)
        assert face.as_picture == whole.as_picture & set(chars)
    known = [{tuple(p) for p, _ in face.sequences} for face in faces]
    for sequence, _ in whole.sequences:
        named = set(sequence) - UNNAMED
        has = [i for i, f in enumerate(faces) if named <= set(f.cmap)]
        assert has, f"no part has {[hex(c) for c in sequence]}"
        for i in has:
            assert tuple(sequence) in known[i], (i, [hex(c) for c in sequence])
    assert set().union(*(f.cmap for f in faces)) == set(whole.cmap)
    grown = sum(sizes) / os.path.getsize(source)
    assert grown <= MAX_GROWTH, f"the parts are {grown:.3f} of the whole"
    assert max(sizes) <= 2_000_000, max(sizes)
    return grown


def rows(count):
    """The parts as rows of the manifest, their `ranges` left to
    `harness-fonts`."""
    text = open(MANIFEST, encoding="utf-8").read()
    row = re.compile(r'\n    \{ "id": "noto-emoji[^\n]*(?=\n)')
    old = {
        json.loads(m.group(0).strip().rstrip(","))["id"]: m.group(0).strip().rstrip(",")
        for m in row.finditer(text)
    }
    new = [
        old.get(
            FONT_ID.format(i),
            '{ "id": "%s", "url": "fonts/%s", "color": true, "ranges": "" }'
            % (FONT_ID.format(i), NAME.format(i)),
        )
        for i in range(1, count + 1)
    ]
    at = row.search(text).start()
    text = row.sub("", text)
    text = text[:at] + "".join(f"\n    {r}," for r in new)[:-1] + text[at:]
    json.loads(text)
    open(MANIFEST, "w", encoding="utf-8").write(text)


def main():
    source = sys.argv[1]
    digest = hashlib.sha256(open(source, "rb").read()).hexdigest()
    if digest != SOURCE_SHA256:
        sys.exit(f"{source} is another font: sha256 {digest}")
    whole = Face(TTFont(source))
    parts, modifiers = cut(whole)
    done, sizes = [], []
    for i, chars in enumerate(complete(whole, parts, modifiers), 1):
        path = os.path.join(OUT, NAME.format(i))
        sizes.append(write(source, chars, path))
        done.append((path, chars))
        print(f"{NAME.format(i)}: {len(chars)} characters, {sizes[-1]} bytes")
    grown = check(whole, done, sizes, source)
    rows(len(done))
    print(f"{len(done)} files, {sum(sizes)} bytes, {grown:.3f} of the whole")


main()
