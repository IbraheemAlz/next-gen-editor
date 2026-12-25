#!/usr/bin/env python3
"""Puts Word's line ends into a native test.
make_fixture.py <probe.docx> <Word's PDF of it> <fixture without its ending> [how many, even [parts, a pattern]]

Writes `<fixture>.docx`, the first few paragraphs of each part of the probe (a part begins at a line `== name`, or where
the font changes), and `<fixture>.txt`, a line for each paragraph that has text: how many characters that are no white
space stand in front of each of its line ends in Word. `word_line_ends_tests.rs` in `crates/engine-wasm` reads both.
Leave out the parts whose letters are drawn out: Word prints the strokes as letters. A font in the probe stays out of the
fixture: the test has the editor's own.
"""
import re
import sys
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))  # `python3 -I` leaves it out
from pdf_page import Pdf  # noqa: E402

PARAGRAPH = re.compile(r'<w:p[ >].*?</w:p>', re.S)
SHOWN = re.compile(r'<w:t[ >][^<]*</w:t>|<w:t>[^<]*</w:t>')


def solid(text):
    return ''.join(text.split())


def text_of(paragraph):
    text = ''.join(re.sub(r'<[^>]*>', '', t) for t in SHOWN.findall(paragraph))
    return solid(text.replace('&lt;', '<').replace('&gt;', '>').replace('&amp;', '&'))


def arabic(text):
    return any('\u0600' <= c <= '\u06ff' or c >= '\ufb50' for c in text)


def printed_lines(pdf):
    """The lines of Word's page in the order of the file, without white space."""
    out, last = [], None
    for page in pdf.pages:
        last = None
        for g in (g for g in page.pieces if solid(g.text)):
            if last is None or abs(g.y - last.y) > 0.6 or g.x0 < last.x0 - 20 and not arabic(out[-1] + g.text):
                out.append('')
            out[-1] += solid(g.text)
            last = g
    return out


def line_ends(texts, lines):
    at, out = 0, []
    for text in texts:
        got, ends = '', []
        while len(got) < len(text):
            got += lines[at]
            at += 1
            ends.append(len(got))
        if sorted(got) != sorted(text):  # Arabic letters are printed from left to right
            sys.exit(f'Word prints another text: {got[:60]!r}, not {text[:60]!r}')
        out.append(ends)
    return out


def main(probe, word, fixture, many, only=None):
    parts = zipfile.ZipFile(probe)
    document = parts.read('word/document.xml').decode()
    paragraphs = [m for m in PARAGRAPH.finditer(document) if text_of(m[0])]
    printed = printed_lines(Pdf(word))
    kept, drop, part, taken = [], [], None, 0
    if only:
        parts_of = []
        for m in paragraphs:
            if text_of(m[0]).startswith('=='):
                parts_of.append([])
            parts_of[-1].append(m)
        wanted = [ms for ms in parts_of if re.fullmatch(solid(only), text_of(ms[0][0])[2:])]
        drop = [m.span() for ms in parts_of if ms not in wanted for m in ms]
        paragraphs = [m for ms in wanted for m in ms]
        ends = [end for ms in wanted for end in line_ends([text_of(m[0]) for m in ms], printed[printed.index(text_of(ms[0][0])):])]
    else:
        ends = line_ends([text_of(m[0]) for m in paragraphs], printed)
    for m, line in zip(paragraphs, ends):
        name = text_of(m[0]) if text_of(m[0]).startswith('==') else None
        look = name or (part if str(part).startswith('==') else re.search(r'<w:rPr>.*?</w:rPr>', m[0], re.S)[0])
        if look != part:
            part, taken = look, 0
        if name or taken < many or text_of(m[0]) == 'End.':
            taken += not name
            kept.append(line)
        else:
            drop.append(m.span())
    for start, end in sorted(drop, reverse=True):
        document = document[:start] + document[end:]
    document = re.sub(r'<w:tr\b(?:(?!</w:tr>|<w:p[ >]).)*</w:tr>', '', document, flags=re.S)  # rows whose cells went
    with zipfile.ZipFile(f'{fixture}.docx', 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as out:
        for info in parts.infolist():
            if re.search(r'word/fonts/|fontTable.xml.rels', info.filename):
                continue
            entry = zipfile.ZipInfo(info.filename, (1980, 1, 1, 0, 0, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            data = document.encode() if info.filename == 'word/document.xml' else parts.read(info)
            out.writestr(entry, re.sub(rb'<w:embedRegular [^>]*>|<Override PartName="/word/fonts/[^>]*>', b'', data))
    Path(f'{fixture}.txt').write_text(''.join(' '.join(map(str, line)) + '\n' for line in kept))
    print(f'{len(kept)} paragraphs, {sum(len(line) - 1 for line in kept)} lines that wrap')


if __name__ == '__main__':
    main(*sys.argv[1:4], int(sys.argv[4]) if len(sys.argv) > 4 else 4, *sys.argv[5:6])
