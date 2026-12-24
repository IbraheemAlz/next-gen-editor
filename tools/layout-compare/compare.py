#!/usr/bin/env python3
"""Does our PDF of a document have the pages, lines and places of Word's? compare.py <Word's .pdf or folder> <ours> [-v]

The words of both files are aligned in the order in which they were written. Then, word by word: is it on the same page,
does the line end behind it on both sides, how far is its baseline from the one of the line above. A difference is
counted once, at the line where it arises, not at every line it pushes down. A line with a face ours does not have
(bold, italic, Arabic, or a family without a twin of equal widths) is counted apart, under "font".
"""
import argparse
import re
import sys
import unicodedata
from collections import Counter
from dataclasses import dataclass
from difflib import SequenceMatcher
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))  # `python3 -I` leaves it out
from pdf_page import Pdf  # noqa: E402

# Families whose widths ours has, each under the name of its regular face in Word's file.
TWINS = {'Calibri', 'ArialMT', 'TimesNewRomanPSMT', 'Cambria', 'CourierNewPSMT', 'Georgia', 'SegoeUI', 'SymbolMT', 'Wingdings-Regular', 'Arial', 'TimesNewRoman'}
NEAR = 1.0  # points: what counts as the same place


@dataclass
class Word:
    text: str
    page: int
    x0: float
    x1: float
    y: float
    size: float
    fonts: set
    line: int = 0


def plain(text):
    text = unicodedata.normalize('NFKC', text).replace('\u0640', '')
    return ''.join(c for c in text if unicodedata.category(c) not in ('Mn', 'Cf', 'Cc'))


def words(pdf):
    """Words in the order of the file; a word ends at white space, a gap, another baseline and behind a hyphen or slash."""
    out, now = [], None
    for number, page in enumerate(pdf.pages):
        now = None
        for g in page.pieces:
            text = plain(g.text)
            if not text.strip():
                now = None
                continue
            near = now and abs(g.y - now.y) < 0.4 and abs(g.size - now.size) < 0.4
            if not near or (g.x0 - now.x1 > 0.18 * g.size) or (g.x1 < now.x0 - 0.18 * g.size):
                now = Word('', number, g.x0, g.x1, g.y, g.size, set())
                out.append(now)
            now.text += text
            now.x0, now.x1 = min(now.x0, g.x0), max(now.x1, g.x1)
            now.fonts.add(g.font)
            if text[-1] in '-–—/' or now.text.endswith('....'):
                now = None
    return [w for w in out if w.text.strip('.')]  # the dots a tab leads with are no words


def number_lines(ws):
    """Gives each word the number of its line: the baseline moved, or the text jumped back to the left."""
    line, last = 0, None
    for w in ws:
        if last is not None:
            raised = w.size < 0.8 * last.size or last.size < 0.8 * w.size  # a note's mark stays in its line
            room = 0.6 * max(w.size, last.size) if raised else 1.2
            if w.page != last.page or abs(w.y - last.y) > room:
                line += 1
        w.line = line
        if last is None or w.line != last.line or w.size >= last.size:
            last = w
    return line + 1 if ws else 0


def is_arabic(text):
    return any('\u0600' <= c <= '\u08ff' for c in text)


def drawn_otherwise(line_words):
    return any(is_arabic(w.text) or w.fonts - TWINS for w in line_words)


def order(text):
    """Arabic comes in reading order from one writer and as it stands on the page from the other: compare its letters."""
    return ''.join(sorted(text)) if is_arabic(text) else text


def compare(theirs, ours, say):
    a, b = words(theirs), words(ours)
    lines_a, _ = number_lines(a), number_lines(b)
    by_line = {}
    for w in a:
        by_line.setdefault(w.line, []).append(w)
    match = SequenceMatcher(None, [order(w.text) for w in a], [order(w.text) for w in b], autojunk=False)
    pairs = [(a[m.a + k], b[m.b + k]) for m in match.get_matching_blocks() for k in range(m.size)]
    found = Counter(words=len(a), aligned=len(pairs), lines=lines_a)
    notes, last = [], None
    context = lambda w: ' '.join(x.text for x in by_line[w.line])[:70]
    first_page = None
    for w, o in pairs:
        if w.page != o.page:
            found['other page'] += 1
            first_page = first_page or f'"{context(w)}" stands on page {w.page + 1} in Word, {o.page + 1} in ours'
        if last:
            pw, po = last
            ends_a, ends_b = w.line != pw.line, o.line != po.line
            row = by_line[pw.line]
            if ends_a != ends_b:
                kind = 'font' if drawn_otherwise(row) or drawn_otherwise(by_line[w.line]) else 'rule'
                found[f'line end ({kind})'] += 1
                notes.append((kind, pw, f'line end: Word {"ends" if ends_a else "goes on"} behind "{pw.text}" | {context(pw)}'))
            elif ends_a and w.page == pw.page and o.page == po.page:
                step_a, step_b = w.y - pw.y, o.y - po.y
                if abs(step_a - step_b) > 0.3 and abs(step_a) < 400:
                    kind = 'font' if any(is_arabic(x.text) for x in by_line[w.line] + row) else 'rule'
                    found[f'step ({kind})'] += 1
                    found['drift'] += round(step_b - step_a, 2)
                    notes.append((kind, w, f'step: Word {step_a:.2f}, ours {step_b:.2f} ({step_b - step_a:+.2f}) above | {context(w)}'))
            if ends_a and ends_b and abs(w.x0 - o.x0) > NEAR:
                found['line start'] += 1
                notes.append(('place', w, f'start: Word x {w.x0:.1f}, ours {o.x0:.1f} ({o.x0 - w.x0:+.1f}) | {context(w)}'))
        last = (w, o)
    if len(pairs) < len(a):
        found['words not found'] = len(a) - len(pairs)
    for n, (p, q) in enumerate(zip(theirs.pages, ours.pages)):
        shapes(n, p, q, found, notes)
    if say:
        for kind, w, text in notes[:say]:
            print(f'   {kind:5} p{(w.page if hasattr(w, "page") else w) + 1} {"y %.0f " % w.y if hasattr(w, "y") else ""}{text}')
    return len(theirs.pages), len(ours.pages), found, first_page or (notes[0][2] if notes else 'none')


def joined(lines):
    """Horizontal and vertical strokes; pieces that touch are one stroke."""
    out = []
    for flat in (True, False):
        kept = sorted((round(l[1] if flat else l[0], 1), l[0] if flat else l[1], l[2] if flat else l[3]) for l in lines
                      if (l[3] - l[1] < 0.6) == flat and max(l[2] - l[0], l[3] - l[1]) > 4)
        for at, lo, hi in kept:
            for k in out:
                if k[0] == flat and abs(k[1] - at) < 0.7 and lo < k[3] + 1.2 and hi > k[2] - 1.2:
                    k[2], k[3] = min(k[2], lo), max(k[3], hi)
                    break
            else:
                out.append([flat, at, lo, hi])
    return out


def shapes(n, p, q, found, notes):
    for name, x, y in (('picture', p.pictures, q.pictures),):
        if len(x) != len(y):
            found[f'{name}s'] += abs(len(x) - len(y))
            notes.append(('place', n, f'{name}s: Word has {len(x)}, ours {len(y)}'))
        for u, v in zip(sorted(x), sorted(y)):
            if max(abs(s - t) for s, t in zip(u, v)) > NEAR:
                found[name] += 1
                notes.append(('place', n, f'{name}: Word {", ".join(f"{s:.1f}" for s in u)}; ours {", ".join(f"{s:.1f}" for s in v)}'))
    x, y = joined(p.lines), joined(q.lines)
    far = [u for u in x if not any(u[0] == v[0] and max(abs(s - t) for s, t in zip(u[1:], v[1:])) <= NEAR + 0.5 for v in y)]
    found['strokes'] += len(x)
    found['strokes elsewhere'] += len(far)


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument('word')
    ask.add_argument('ours')
    ask.add_argument('-v', type=int, nargs='?', const=40, default=0, metavar='N', help='print the first N differences')
    ask.add_argument('--only', default='', help='names that contain this')
    arg = ask.parse_args()
    word, ours = Path(arg.word), Path(arg.ours)
    names = sorted(f.name for f in word.glob('*.pdf') if arg.only in f.name) if word.is_dir() else ['']
    print(f'{"document":18} {"pages":>7} {"lines":>6} {"ends rule":>9} {"ends font":>9} {"steps":>6} {"drift":>8} {"starts":>6} {"strokes":>9}  first difference')
    for name in names:
        theirs, mine = (word / name, ours / name) if name else (word, ours)
        if not mine.exists():
            print(f'{name[:-4]:18} ours is missing')
            continue
        pages, own, f, first = compare(Pdf(theirs), Pdf(mine), arg.v)
        print(f'{(name or theirs.name)[:-4]:18} {pages:>3} /{own:>2} {f["lines"]:>6} {f["line end (rule)"]:>9} {f["line end (font)"]:>9} '
              f'{f["step (rule)"] + f["step (font)"]:>6} {f["drift"]:>+8.1f} {f["line start"]:>6} {f["strokes elsewhere"]:>4}/{f["strokes"]:<4}  {first[:110]}')


if __name__ == '__main__':
    sys.exit(main())
