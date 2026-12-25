# Third-party notices

This project is licensed under the MIT License or the Apache License,
Version 2.0, at your option (`LICENSE-MIT`, `LICENSE-APACHE`). It contains
source code modified from the third-party project below, used under that
project's own license. Each modified file also says so in its header.

## WordCraft

- Project: WordCraft, a clean-room Rust Word clone —
  <https://github.com/storytold/wordcraft>
- Commit the code was taken from: `3a4770ef8ce037d2650c93e2d5764536549357c7`
- License: MIT OR Apache-2.0 (the same dual license as this project)
- Copyright (c) 2026 ArtCraft Team and the WordCraft contributors

WordCraft's `NOTICE` file reads, for the code (its remaining entries concern
fonts, hyphenation patterns and brand assets, none of which is used here):

> WordCraft
> Copyright (c) 2026 ArtCraft Team and the WordCraft contributors.
> Licensed under the MIT License or the Apache License, Version 2.0, at your
> option (LICENSE-MIT, LICENSE-APACHE).

### Files modified from WordCraft

The legacy Word 97-2003 binary document importer (`crates/format-doc`,
issue #567) borrows the structure of WordCraft's `.doc` reader
(`crates/docbin`). Every borrowed file was re-expressed against this
project's own model (`engine::DocumentTree`, `SpanStyle`, `ParaProperties`,
`PageGeometry`), error type and bounds; the public specification ([MS-DOC],
Microsoft Open Specifications) is the reference each structure cites.

| File in this repository | Modified from (WordCraft) | Main changes |
|---|---|---|
| `crates/format-doc/src/fib.rs` | `crates/docbin/src/fib.rs` | Encryption checked on the cleartext `FibBase` first; only the pairs read are named; a short `RgFcLcb` blob is read as far as it goes; the document's parts as ranges of characters, the version of the later Words (issue #578). |
| `crates/format-doc/src/piece.rs` | `crates/docbin/src/piece.rs` | Pieces exposed whole and walked in CP order; true byte offsets; a non-ascending CP table is a typed error. |
| `crates/format-doc/src/fkp.rs` | `crates/docbin/src/fkp.rs` | A lookup answers with the bytes it holds for, also where the page says nothing (the reader asks once per run, issue #655), and with a PAPX entry's `istd` (issue #575); spec `crun` caps; typed errors. |
| `crates/format-doc/src/sprm.rs` | `crates/docbin/src/sprm.rs` | Prm0 table limited to the sprms this importer reads, `isprm` 0x05 mapped to `sprmPJc80`. |
| `crates/format-doc/src/props.rs` | `crates/docbin/src/fmt.rs` | Onto this engine's model; RTL sprms and complex-script twins added; physical vs logical justification against the cascaded direction; toggle operands resolved against the style chain and fonts kept as font-table indices (issue #575); what a special character stands for (issue #578); every measure clamped to Word's bounds. |
| `crates/format-doc/src/sepx.rs` | `crates/docbin/src/sections.rs` | The section sprms onto the `.docx` model: text columns, direction and gutter (issue #729), page numbering, title page, line numbers, page borders, note numbering (issues #578, #873), every measure clamped. |
| `crates/format-doc/src/sections.rs` | `crates/docbin/src/sections.rs` | Section table only; typed errors. |
| `crates/format-doc/src/reader.rs` | `crates/docbin/src/lib.rs` (the main-document walk) | Piece-order walk of any story; paragraph `Prm` applied; fields, notes, bookmarks and comment ranges onto this engine's model (issues #577, #578); special characters mapped through `engine::text_input`; unmodelled content counted for the import report; bounded work; paragraphs formatted through the engine's one style cascade (issue #575). |

Not borrowed: WordCraft's `crypt.rs`, drawing, list, table, note, media,
metadata and style-sheet modules (every other file of this importer is
written from [MS-DOC] and [MS-ODRAW]); its fonts, icons and other assets; and its
`cfb` crate dependency — the OLE compound-file container is read with this
project's own bounded reader (`crates/format-docx/src/opc/cfb.rs`), so the
importer adds no third-party crate.

### WordCraft's MIT license

```
MIT License

Copyright (c) 2026 ArtCraft Team and the WordCraft contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

Under the Apache License, Version 2.0 option, the license text is the one in
this repository's `LICENSE-APACHE`; the modified files carry the "modified
from WordCraft" statement section 4(b) asks for.

## Unicode character-mapping data

The symbol-font tables in `crates/text-pipeline/src/symbol_fonts.rs`
(issue #730: which Unicode character a code of Word's Symbol, Wingdings,
Wingdings 2 and Wingdings 3 fonts stands for) are facts taken from two
documents the Unicode Consortium publishes for exactly this use. No code and
no font file is copied.

- Symbol: *Adobe Symbol Encoding to Unicode*,
  <https://www.unicode.org/Public/MAPPINGS/VENDORS/ADOBE/symbol.txt>
  (Copyright (c) 1991-2011 Unicode, Inc.). Its notice grants the right to
  "freely use the information supplied in this file in the creation of
  products supporting the Unicode Standard".
- Wingdings, Wingdings 2, Wingdings 3: the glyph-to-character
  correspondence of *Status of encoding of Wingdings and Webdings Symbols*,
  Unicode L2/12-368 = ISO/IEC JTC1/SC2/WG2 N4384 (M. Suignard, 2012),
  <https://www.unicode.org/wg2/docs/n4384.pdf>.

The ten Wingdings bullets Word's gallery offers (`WINGDINGS_BULLETS`) are
this project's own choice of a widely drawn character with the same shape.

## Unicode emoji names

The names in `packages/ui/src/emoji.json` (issue #863: what Insert > Emoji
offers and what its search finds) are those of the Unicode Consortium's
`emoji-test.txt` (UTS #51 data files,
<https://unicode.org/Public/emoji/latest/emoji-test.txt>), under the Unicode
License V3 printed in the next section. Their Arabic names (issue #454) are the
short names (`tts`) of Unicode CLDR 48,
`cldr-json/cldr-annotations-full/annotations/ar/annotations.json` and
`cldr-json/cldr-annotations-derived-full/annotationsDerived/ar/annotations.json`
of <https://github.com/unicode-org/cldr-json> (tag `48.0.0`), under the same
license, except for thumbs up, thumbs down and star. Which emoji are offered,
their groups and the further search words are this project's own.

## Unicode CLDR: month and weekday names, numbers in words

Copied from the Unicode Common Locale Data Repository, release 48, as
published in <https://github.com/unicode-org/cldr-json> (tag `48.0.0`):

- the month names, weekday names and AM / PM designators of 26 more languages
  and their names of the Hijri months in `crates/engine/src/date_names.txt`
  (issue #828: DATE / TIME fields and date controls), from
  `cldr-json/cldr-dates-full/main/<language>/ca-gregorian.json` and
  `cldr-json/cldr-cal-islamic-full/main/<language>/ca-islamic.json`;
- the Arabic names of the Hijri months in `crates/engine/src/date_language.rs`
  and the English and Hindi names of the Saka months in
  `crates/engine/src/date_calendar.rs` (issue #827), from `ca-islamic.json` of
  `ar` and `cldr-json/cldr-cal-indian-full/main/<language>/ca-indian.json`;
- the Arabic month names, weekday names and AM / PM designators in
  `crates/engine/src/date_language.rs` (issue #782: DATE / TIME fields), from
  `cldr-json/cldr-dates-full/main/<locale>/ca-gregorian.json`: the `format` /
  `wide` month and day names and the `abbreviated` day periods of `ar`,
  `ar-SY`, `ar-JO`, `ar-LB`, `ar-PS`, `ar-IQ`, `ar-DZ`, `ar-TN`, `ar-MA` and
  `ar-MR` (every other `ar-*` locale of that release has the `ar` names);
- the spelling rules in `crates/engine/src/number_words.txt` (issue #889:
  lists and pages numbered in words), from
  `cldr-json/cldr-rbnf/rbnf/<language>.json` of `de`, `es`, `fa`, `fr`, `hi`,
  `id`, `it`, `pt`, `th`, `tr` and `vi`: cut to the cardinal and the masculine
  ordinal below a million, some corrected (the file says which).

```
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 2015-2024 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.

SPDX-License-Identifier: Unicode-3.0
```

## .NET runtime: the Umm al-Qura calendar

`UMM_AL_QURA` in `crates/engine/src/date_calendar.rs`, and
`packages/ui/src/ummAlQura.generated.ts` made from it (issue #827: the civil
calendar of Saudi Arabia in DATE fields and date controls), hold the lengths
of the months of the years 1318 to 1500 AH as the .NET runtime has them, from
<https://github.com/dotnet/runtime>,
`src/libraries/System.Private.CoreLib/src/System/Globalization/UmAlQuraCalendar.cs`.
Only the table is taken, no code.

```
The MIT License (MIT)

Copyright (c) .NET Foundation and Contributors

All rights reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Bold and italic faces

Unmodified files (issue #474), each under the SIL Open Font License 1.1 with
its text beside it in `ts/public/fonts/licenses/`:

- `ts/public/fonts/Liberation{Sans,Serif,Mono}-{Bold,Italic,BoldItalic}.ttf`:
  the Liberation Fonts, version 2.1.5,
  <https://github.com/liberationfonts/liberation-fonts>. Digitized data
  copyright (c) 2010 Google Corporation, copyright (c) 2012 Red Hat, Inc.
  Taken from Ubuntu's package `fonts-liberation` 1:2.1.5-3build1.
  License: `Liberation-OFL.txt`.
- `ts/public/fonts/Carlito-{Bold,Italic,BoldItalic}.ttf`: Carlito, version
  1.104, <https://github.com/googlefonts/carlito>. Copyright 2013 The Carlito
  Project Authors, with Reserved Font Name "Carlito". Taken from Debian's
  package `fonts-crosextra-carlito` 20230309-2.
  License: `Carlito-OFL.txt`.
- `ts/public/fonts/NotoNaskhArabic-Bold.ttf`: Noto Naskh Arabic, version 2.004,
  <https://github.com/notofonts/arabic>. Copyright 2019-2020 Google LLC. Taken
  from Ubuntu's package `fonts-noto-core` 20201225-2build1.
  License: `NotoNaskhArabic-OFL.txt`.
- `ts/public/fonts/Amiri-{Bold,Italic,BoldItalic}.ttf`: Amiri, version 1.002,
  <https://github.com/aliftype/amiri/releases/tag/1.002>. Copyright 2010-2022
  The Amiri Project Authors. License: `Amiri-OFL.txt`.
- `ts/public/fonts/ScheherazadeNew-Bold.ttf`: Scheherazade New, version 4.500,
  <https://github.com/silnrsi/font-scheherazade/releases/tag/v4.500>. Copyright
  (c) 1994-2026 SIL Global, with Reserved Font Names "Scheherazade" and "SIL".
  License: `ScheherazadeNew-OFL.txt`.
- `ts/public/fonts/Caladea-{Bold,Italic,BoldItalic}.ttf`: Caladea, version
  1.001, <https://github.com/huertatipografica/Caladea> (`fonts/ttf`).
  Copyright 2012 The Caladea Project Authors. License: `Caladea-OFL.txt`.
- `ts/public/fonts/Gelasio-{Bold,Italic,BoldItalic}.ttf`: Gelasio, version
  1.008, <https://github.com/SorkinType/Gelasio> (`fonts/ttf`). Copyright 2022
  The Gelasio Project Authors. License: `Gelasio-OFL.txt`.
- `ts/public/fonts/selawkb.ttf`: Selawik Bold, version 1.01,
  <https://github.com/microsoft/Selawik/releases/tag/1.01>. Copyright 2015
  Microsoft Corporation, with Reserved Font Name Selawik. License:
  `Selawik-OFL.txt`.

## Symbols fonts

`ts/public/fonts/NotoSansSymbols2-Regular.ttf` (version 2.003, copyright 2017
Google Inc.) and `ts/public/fonts/NotoSansSymbols-Regular.ttf` (version 2.001,
copyright 2016 Google LLC) are unmodified files of the Noto project,
<https://github.com/notofonts/symbols>, under the SIL Open Font License 1.1.
The license text ships beside them:
`ts/public/fonts/licenses/NotoSansSymbols-OFL.txt`.

## Emoji font

`ts/public/fonts/NotoColorEmoji-1.ttf` and the files numbered after it are Noto
Color Emoji (version 2.051, copyright 2022 Google Inc.) of the Noto project,
<https://github.com/googlefonts/noto-emoji>, under the SIL Open Font License 1.1,
cut into parts by `tools/emoji-font/split.py`; the pictures are unchanged. The
license text ships beside them:
`ts/public/fonts/licenses/NotoColorEmoji-OFL.txt`.

## DejaVu Math TeX Gyre (font)

`ts/public/fonts/DejaVuMathTeXGyre.ttf` (version 2.37, unmodified) is the face
formulas are set in (issue #858). Copyright (c) 2003 by Bitstream, Inc. All
Rights Reserved. Bitstream Vera is a trademark of Bitstream, Inc. The DejaVu
changes and the math extensions are in the public domain. The license, which
asks for this notice in every copy and forbids selling the font by itself, is
in `ts/public/fonts/licenses/DejaVuMath-LICENSE.txt`.

## ECMA-376: preset shape definitions

`crates/layout/src/preset_shapes.txt` (issue #856) holds the geometry of the
187 preset shapes of DrawingML: adjust values, guide formulas, paths and text
rectangles. They are the definitions Ecma International publishes with the
standard ECMA-376, "Office Open XML File Formats", part 1, 20.1.9
(`presetShapeDefinitions.xml`), written down in this project's own notation;
adjust handles and connection sites are left out. The file was read in the
source repository of Apache POI (<https://github.com/apache/poi>, Apache
License, Version 2.0), which redistributes it. No code of Apache POI is used.
