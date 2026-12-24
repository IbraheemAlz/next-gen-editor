#!/usr/bin/env python3
"""Small documents that ask Word one question each: make_probes.py <output folder>

lines     how high a line is and where its text stands in it (every paragraph is shaded: the PDF shows its box)
page-end  what must fit above the bottom margin
justify   how far a justified line may squeeze its spaces (`justify-14`: the same text in compatibility mode 14)
kern      when letters are kerned and joined
fonts     the line of each common font
justify-more, justify-arabic, page-end-more    the same questions beside tabs, in cells, in Arabic, under borders and notes
justify-strokes  where the letters of a line are drawn out, and what `distribute` does where there is no space
arabic-lines     where Arabic lines end and how strokes look in a face of ours, which travels in the document
raised    how large superscripts, subscripts and note marks are, how far they stand from the baseline, and whether they make a line higher
"""
import random
import sys
from pathlib import Path

from make_documents import ARABIC, ENGLISH, SCHOLARLY
from wordml import *  # noqa: F403

TINTS = ['FDE9D9', 'DAEEF3', 'E5DFEC', 'EAF1DD', 'F2DBDB', 'DBE5F1']
WORDS = 'one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen'
FLAT = dict(before=0, after=0)


def lines(path):
    k = Package(size=11, after=0, line=240, fonts='Arial')
    out, tint = [], iter(TINTS * 60)

    def case(name, *runs, **look):
        out.append(p(r(name, size=7, font='Courier New'), mark=run_look(size=7, font='Courier New'), line=240, **FLAT))
        out.append(p(*runs, shade=next(tint), **{**FLAT, 'line': 240, **look}))

    for m in (240, 259, 276, 360, 480, 216, 168):
        case(f'auto {m}', r('auto Hxg ' + WORDS + ' ' + WORDS, size=12), mark=run_look(size=12), line=m)
    for n in (8, 12, 14, 20, 30):
        case(f'exact {n}', r('exact Hxg ' + WORDS, size=12), mark=run_look(size=12), line=n * 20, rule='exact')
    for n in (10, 16, 30):
        case(f'atLeast {n}', r('least Hxg ' + WORDS, size=12), mark=run_look(size=12), line=n * 20, rule='atLeast')
    for n in (6, 11, 20, 48):
        case(f'text 8 mark {n}', r('mark Hxg ' + WORDS + ' ' + WORDS + ' ' + WORDS, size=8), mark=run_look(size=n))
    case('text 8 mark 20 auto 360', r('mark Hxg ' + WORDS, size=8), mark=run_look(size=20), line=360)
    case('empty mark 8', mark=run_look(size=8))
    case('empty mark 20', mark=run_look(size=20))
    case('trailing space 20', r('space Hxg', size=8), r(' ', size=20), mark=run_look(size=8))
    case('space 20 between', r('space Hxg', size=8), r(' ', size=20), r('after', size=8), mark=run_look(size=8))
    case('tab 20 between', r('tab Hxg', size=8), r('\t', size=20), r('after', size=8), mark=run_look(size=8))
    case('break 20 at the end of line 1', r('break Hxg', size=8), '<w:r><w:rPr><w:sz w:val="40"/></w:rPr><w:br/></w:r>', r('after', size=8), mark=run_look(size=8))
    case('superscript', r('super Hxg', size=12), '<w:r><w:rPr><w:sz w:val="24"/><w:vertAlign w:val="superscript"/></w:rPr><w:t>2 xg</w:t></w:r>',
         '<w:r><w:rPr><w:sz w:val="24"/><w:vertAlign w:val="subscript"/></w:rPr><w:t>2 xg</w:t></w:r>', mark=run_look(size=12))
    case('raised 6', r('raised Hxg', size=12), '<w:r><w:rPr><w:position w:val="12"/><w:sz w:val="24"/></w:rPr><w:t>up</w:t></w:r>', mark=run_look(size=12))
    case('two sizes 8 24', r('small Hxg ', size=8), r('large Hxg', size=24), mark=run_look(size=8), line=360)
    pic = k.add_picture(40, 40, (91, 155, 213))
    case('picture 40', r('picture Hxg ', size=12), r_picture(pic, 1, 40, 40), mark=run_look(size=12))
    case('picture 40 auto 360', r('picture Hxg ', size=12), r_picture(pic, 2, 40, 40), mark=run_look(size=12), line=360)
    case('picture 40 alone auto 360', r_picture(pic, 3, 40, 40), mark=run_look(size=12), line=360)
    for n, name in ((1, 'Symbol'), (2, 'Wingdings'), (3, 'Courier New'), (4, 'Arial 24'), (5, 'Arial 6'), (6, 'number Arial')):
        case(f'marker {name}', r('marker Hxg ' + WORDS + ' ' + WORDS, size=12), mark=run_look(size=12), num=(n, 0))
    case('marker Symbol auto 360', r('marker Hxg ' + WORDS + ' ' + WORDS, size=12), mark=run_look(size=12), num=(1, 0), line=360)
    case('marker Symbol mark 20', r('marker Hxg ' + WORDS, size=12), mark=run_look(size=20), num=(1, 0))
    out.append(p('Rows of a table, spacing 1.5 and single:', **FLAT))
    out.append(table([3000, 3000], row(cell(3000, p(r('cell Hxg', size=12), mark=run_look(size=12), line=360)), cell(3000, p(r('cell Hxg', size=12), mark=run_look(size=12), line=360))),
                     row(cell(3000, p(r('cell Hxg', size=12), mark=run_look(size=12), line=240)), cell(3000, p(r('cell 8', size=8), line=240))),
                     row(cell(3000, p(r('cell 8', size=8), line=240)), cell(3000, p(r('cell 8', size=8), line=240)))))
    out.append(p('Bordered, spacing 1.5:', **FLAT))
    out.append(p(r('box Hxg ' + WORDS + ' ' + WORDS, size=12), mark=run_look(size=12), line=360, borders=''.join(line_border(s, 4, 1, '000000') for s in ('top', 'left', 'bottom', 'right')), **FLAT))
    out.append(p('End.', **FLAT))
    one = lambda text, **look: [level(0, 'bullet', text, 720, 360, **look)]
    lists = [one('\uf0b7', font='Symbol'), one('\uf0a7', font='Wingdings'), one('o', font='Courier New'),
             [level_sized('\u2022', 'Arial', 24)], [level_sized('\u2022', 'Arial', 6)], [level(0, 'decimal', '%1.', 720, 360)]]
    k.save(path, ''.join(out), section(), lists=lists, fonts=dict(minor='Arial', major='Arial'))


def run_look(size, font=None):
    face = f'<w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:cs="{font}"/>' if font else ''
    return f'{face}<w:sz w:val="{round(size * 2)}"/><w:szCs w:val="{round(size * 2)}"/>'


def r_picture(rel, number, w, h):
    return picture(rel, number, w, h)


def level_sized(text, font, size):
    return level(0, 'bullet', text, 720, 360, font=font).replace('</w:rPr></w:lvl>', f'<w:sz w:val="{size * 2}"/><w:szCs w:val="{size * 2}"/></w:rPr></w:lvl>')


def page_end(path):
    """One page per case: lines of 12 pt Arial (13.8 pt), numbered, and how much room is left under the last whole one."""
    k = Package(size=12, after=0, line=240, fonts='Arial')
    out, cases = [], []
    single = 12 * 2355 / 2048
    for multiple, after in ((480, 0), (360, 0), (240, 0), (240, 200), (480, 200)):
        full = single * multiple / 240
        step = full + after / 20
        for part in (0.3, 0.95, 1.05, 1.45, 1.55, 1.95):
            room = 5 * step + part * single
            if part * single >= step:
                continue
            cases.append((multiple, after, part, round((841.9 - 72 - room) * 20)))
    for n, (multiple, after, part, bottom) in enumerate(cases):
        look = dict(line=multiple, before=0, after=after)
        body = [p(f'{i} of {multiple} {after} {part}', **look) for i in range(1, 9)]
        last = section(margins=(1440, 1440, bottom, 1440), kind='nextPage')
        if n + 1 < len(cases):
            body[-1] = p(f'8 of {multiple} {after} {part}', section=last, **look)
        out += body
    k.save(path, ''.join(out), last, fonts=dict(minor='Arial', major='Arial'))


def justify(path, mode=15, share=1.0):
    dice = random.Random(41)
    pool = [w for s in ENGLISH + SCHOLARLY for w in s.split() if not any(c in w for c in '-–—/')]
    k = Package(size=12, after=120, line=240)
    out = []
    for font, size in (('Times New Roman', 12), ('Arial', 11), ('Calibri', 11), ('Times New Roman', 10)):
        for _ in range(round(34 * share)):
            text = ' '.join(dice.choice(pool) for _ in range(dice.randint(140, 190)))
            out.append(p(r(text, font=font, size=size), mark=run_look(size=size, font=font), jc='both', right=dice.randint(0, 3400)))
    k.save(path, ''.join(out), section(), mode=mode)


def kern(path):
    k = Package(size=11, after=0, line=240)
    out = []
    pairs, joined = 'AVAVAV To Ty We LT P. 11 Ta Yo r. v,', 'office ffi fi fl ft tt ti affluent'
    for font in ('Calibri', 'Times New Roman', 'Arial', 'Cambria'):
        for size in (11, 36):
            for name, extra in (('plain', ''), ('kern 2', '<w:kern w:val="2"/>'), ('kern 28', '<w:kern w:val="28"/>'), ('kern 0', '<w:kern w:val="0"/>'),
                                ('liga', '<w14:ligatures w14:val="standardContextual"/>'), ('kern 2 liga', '<w:kern w:val="2"/>|<w14:ligatures w14:val="standardContextual"/>')):
                spaced, _, ligatures = extra.partition('|')
                if spaced.startswith('<w14'):
                    spaced, ligatures = '', spaced
                face = f'<w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:cs="{font}"/>'
                look = f'<w:rPr>{face}{spaced}<w:sz w:val="{size * 2}"/><w:szCs w:val="{size * 2}"/>{ligatures}</w:rPr>'
                for text in (pairs, joined):
                    out.append(p(f'<w:r>{look}<w:t xml:space="preserve">{text}</w:t></w:r>', mark=look[7:-8]))
    k.save(path, ''.join(out), section())


FONTS = ['Calibri', 'Calibri Light', 'Cambria', 'Arial', 'Times New Roman', 'Courier New', 'Georgia', 'Verdana', 'Tahoma', 'Trebuchet MS',
         'Segoe UI', 'Aptos', 'Aptos Display', 'Century Gothic', 'Garamond', 'Book Antiqua', 'Candara', 'Corbel', 'Constantia', 'Consolas',
         'Franklin Gothic Book', 'Gill Sans MT', 'Palatino Linotype', 'Symbol', 'Wingdings', 'Sakkal Majalla', 'Traditional Arabic',
         'Simplified Arabic', 'Arabic Typesetting', 'Dubai', 'Amiri', 'Cairo']


def fonts(path):
    k = Package(size=11, after=0, line=240, fonts='Arial')
    out, tint = [], iter(TINTS * 60)
    for font in FONTS:
        for text, rtl in (('Hxg one', False), ('نص عربي', True)):
            if rtl and font in ('Symbol', 'Wingdings'):
                continue
            face = f'<w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:cs="{font}"/><w:sz w:val="48"/><w:szCs w:val="48"/>'
            run = f'<w:r><w:rPr>{face}{"<w:rtl/>" if rtl else ""}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>'
            out.append(p(r(font + (' ar' if rtl else ''), size=6, font='Courier New'), mark=run_look(size=6, font='Courier New'), keep_next=True))
            out.append(p(run, run.replace(text, 'second').replace('<w:t', '<w:br/><w:t', 1) if not rtl else '', shade=next(tint), mark=face, keep_lines=True))
    k.save(path, ''.join(out), section(), fonts=dict(minor='Arial', major='Arial'))


def justify_more(path):
    """The squeezed line beside a tab, a soft break, a hyphen, in a cell, with two spaces, no-break spaces, two sizes, spaced letters."""
    dice = random.Random(43)
    every = [w for s in ENGLISH + SCHOLARLY for w in s.split() if not any(c in w for c in '–—/')]
    plain, joined = [w for w in every if '-' not in w], ['well-known', 'long-term', 'twenty-four', 'up-to-date', 'part-time', 'cross-border']
    k = Package(size=12, after=80, line=240)
    look = dict(font='Times New Roman', size=12)
    out = []

    def words(n, more=()):
        return [dice.choice(more) if more and dice.random() < 0.2 else dice.choice(plain) for _ in range(n)]

    def para(*runs, **more):
        return p(*runs, jc='both', **{'right': dice.randint(0, 3400), **more})

    def part(name, count, make):
        out.append(p(r(f'== {name}', size=8, font='Courier New'), keep_next=True))
        out.extend(make() for _ in range(count))

    text = lambda n, gap=' ', more=(): gap.join(words(n, more))
    part('tab', 45, lambda: para(r(dice.choice(plain) + '\t' + text(30), **look), left=1440, hanging=1440, right=dice.randint(0, 2600)))
    part('break', 45, lambda: para(*[x for _ in range(3) for x in (r(text(dice.randint(14, 34)), **look), '<w:r><w:br/></w:r>')], r(text(9), **look)))
    part('hyphen', 45, lambda: para(r(text(60, more=joined), **look)))
    part('two spaces', 30, lambda: para(r(text(60, '  '), **look)))
    part('no-break spaces', 30, lambda: para(r(''.join(w + dice.choice('  \u00a0') for w in words(60)), **look)))
    part('two sizes', 30, lambda: para(*[r(text(4) + ' ', font='Times New Roman', size=dice.choice((8, 14))) for _ in range(14)]))
    part('wide letters', 25, lambda: para('<w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman"/><w:spacing w:val="20"/><w:sz w:val="24"/></w:rPr>'
                                          f'<w:t xml:space="preserve">{text(50)}</w:t></w:r>'))
    out.append(p(r('== cells', size=8, font='Courier New'), keep_next=True))
    rows = []
    for _ in range(26):
        rows.append(row(*(cell(w, para(r(text(26), **look), right=dice.randint(0, 900))) for w in (4500, 4500))))
    out.append(table([4500, 4500], *rows))
    out.append(p('End.'))
    k.save(path, ''.join(out), section())


def justify_arabic(path):
    dice = random.Random(44)
    pool = [w for s in ARABIC for w in s.split()]
    k = Package(size=12, after=80, line=240)
    out = []
    for value in ('both', 'distribute', 'lowKashida', 'mediumKashida', 'highKashida', 'start'):
        for font, size in (('Times New Roman', 14), ('Sakkal Majalla', 14)):
            out.append(p(r(f'== {value} {font}', size=8, font='Courier New'), keep_next=True))
            for _ in range(4):
                words = [dice.choice(pool) for _ in range(48)]
                out.append(p(r(' '.join(words), font=font, size=size, rtl=True), bidi=True, jc=value, right=dice.randint(0, 2600), mark=run_look(size=size, font=font)))
    out.append(p(r('== mixed both', size=8, font='Courier New'), keep_next=True))
    for _ in range(6):
        words = [dice.choice(pool) for _ in range(44)]
        latin = [w for s in ENGLISH for w in s.split()]
        runs = [r(w + ' ', font='Times New Roman', size=14, rtl=True) if dice.random() < 0.75 else r(dice.choice(latin) + ' ', font='Times New Roman', size=14) for w in words]
        out.append(p(*runs, bidi=True, jc='both', right=dice.randint(0, 2600), mark=run_look(size=14)))
    k.save(path, ''.join(out), section())


def justify_strokes(path):
    """What `justify-arabic` leaves open: `distribute` without a space, which final letters take a stroke first, signs, typed strokes."""
    k = Package(size=12, after=80, line=240)
    out = []
    times = dict(font='Times New Roman', size=14)
    look = run_look(size=14, font='Times New Roman')

    def part(name):
        out.append(p(r(f'== {name}', size=8, font='Courier New'), keep_next=True))

    def latin(text, value='distribute', right=2600):
        out.append(p(r(text, **times), jc=value, right=right, mark=look))

    def arabic(text, value='distribute', right=2600, font='Times New Roman', size=14):
        out.append(p(r(text, font=font, size=size, rtl=True), bidi=True, jc=value, right=right, mark=run_look(size=size, font=font)))

    part('distribute, Latin letters')
    latin(' '.join(ENGLISH[:2]))
    for text in ('Distributed', 'two words', '2026', 'well-known', 'no\u00a0break', 'one\nthen the second line of three words', 'tab\tone'):
        latin(text)
    part('distribute, Arabic letters')
    for text in ('المحاكم', 'دار', 'العقد الأول', 'Word',
                 'المحاكم\nهذا العقد'):
        arabic(text)
    # Every joined final letter, in words without seen or sad, so that nothing takes a stroke before them.
    finals = """حبيب بيت حديث خليج فتح بطيخ بعيد نبيذ كبير
        عزيز محيط حفيظ بديع بليغ لطيف عميق مليك جميل كريم
        ثمين فقيه دلو علي فتى كتا بأ لئ لؤلؤ جملة بلا گفت توپ
        می بک بگ مچ بژ لله الله له بها""".split()
    dice = random.Random(77)
    for value, right in (('lowKashida', 1200), ('lowKashida', 2000), ('mediumKashida', 1200), ('mediumKashida', 2000), ('highKashida', 1600)):
        part(f'finals {value}')
        for _ in range(2):
            words = finals[:]
            dice.shuffle(words)
            arabic(' '.join(words), value, right)
    seen = """قصص شمس نصص تشس سطر صف ضرب بسط فصل مسس قسم سنة مشار بشلا سلام
        فضيلة حساب مـسجد كتـاب بـيت علـي""".split()
    signs = """مُحَمَّدٌ رَسُولُ اللهِ بِسْمِ كِتَابٌ مَدْرَسَةٌ فِي مَكْتَبَةِ البَيْتِ""".split()
    for name, pool in (('seen and typed strokes', seen), ('signs', signs)):
        for value in ('lowKashida', 'highKashida'):
            part(f'{name} {value}')
            for right in (1200, 2300):
                arabic(' '.join(dice.choice(pool) for _ in range(34)), value, right)
    pool = [w for s in ARABIC for w in s.split()]
    part('narrow highKashida')
    for right in (5200, 5900, 6600):
        arabic(' '.join(dice.choice(pool) for _ in range(20)), 'highKashida', right)
    part('other faces lowKashida')
    for font, size in (('Arial', 11), ('Calibri', 11), ('Traditional Arabic', 16), ('Times New Roman', 28)):
        arabic(' '.join(dice.choice(pool) for _ in range(44)), 'lowKashida', 1200, font, size)
    part('lines that Shift+Enter ends')
    for value in ('both', 'lowKashida', 'highKashida'):
        arabic('المحاكم\nتسليم العقد\n' + ' '.join(pool[:7]), value)
    part('Latin text in a Kashida paragraph')
    for value in ('lowKashida', 'mediumKashida', 'highKashida'):
        latin(' '.join(ENGLISH[2:6]), value)
    k.save(path, ''.join(out), section())


LONG = ('الفقرة رقم 1: هذا نص عربي تجريبي لاختبار محاذاة النص وضبط المسافات بين الكلمات. يهدف هذا النص إلى قياس جودة التبرير في الفقرات '
        'الطويلة عبر عدة أسطر متتالية. تتكرر بعض الكلمات لضمان وجود فرص كافية لتمديد الحروف المتصلة عند الحاجة إلى الكشيدة. نأمل أن يوفر '
        'هذا المحتوى تغطية كافية لاختبار المحرك مقابل ليبر أوفيس.')
ABOVE = 'الجامعة الحكومة ثم لم المجلس المحكمة نحو نجم بحر حجم لحم محمد في كي سمير يحيى'


def arabic_lines(path):
    """Issue #108: the paragraph of `tools/differential/fixtures/arabic/long_document.docx`, in Word's font and in Amiri."""
    k = Package(size=10, after=120, line=240, fonts='Times New Roman')
    k.embed('Amiri', (Path(__file__).parents[2] / 'ts/fonts/Amiri-Regular.ttf').read_bytes())
    out = []

    def arabic(text, jc='both', right=0, **look):
        out.append(p(r(text, rtl=True, **look), bidi=True, jc=jc, right=right, mark=run_look(**look) if look else None))

    def part(name):
        out.append(p(r(f'== {name}', size=8, font='Courier New'), keep_next=True))

    part('no font')
    for jc in ('both', 'start', 'lowKashida'):
        arabic(LONG, jc)
    pool = [w for s in ARABIC for w in s.split()]
    for size in (12, 16):
        look = dict(font='Amiri', size=size)
        for jc in ('both', 'start'):
            part(f'Amiri {size} {jc}')
            dice = random.Random(size)
            for right in (0, 900, 1700, 2600, 3300):
                arabic(LONG, jc, right, **look)
                arabic(' '.join(dice.choice(pool) for _ in range(40)), jc, right, **look)
        for jc in ('lowKashida', 'mediumKashida', 'highKashida'):
            part(f'Amiri {size} {jc}')
            arabic(' '.join([ABOVE] * 3), jc, 1300, **look)
    part('Amiri strokes')
    for word in ABOVE.split():
        arabic(f'{word}\n{word} {word}', 'lowKashida', 6200, font='Amiri', size=16)
    k.save(path, ''.join(out), section(), settings_more='<w:embedTrueTypeFonts/>')


def page_end_more(path):
    """One page per case, lines of 12 pt Arial: rows, bordered and shaded paragraphs at double spacing, a note, exact and least heights."""
    k = Package(size=12, after=0, line=240, fonts='Arial')
    single, out, cases = 12 * 2355 / 2048, [], []
    for kind, step in (('row', 2 * single + 0.5), ('box', 2 * single + 2 * 1.5), ('shade', 2 * single), ('note', 2 * single), ('exact', 30), ('least', 30), ('row 1.0', single + 0.5)):
        for part in (0.3, 0.95, 1.05, 1.45, 1.55, 1.95, 2.05, 2.3):
            if part * single < step + 2:
                cases.append((kind, part, round((841.9 - 72 - 5 * step - part * single) * 20)))
    box = lambda color: ''.join(line_border(s, 4, 1, color) for s in ('top', 'left', 'bottom', 'right'))
    for n, (kind, part, bottom) in enumerate(cases):
        look = dict(before=0, after=0, line=480)
        name = lambda i: f'{i} of {kind} {part}'
        if kind.startswith('row'):
            look['line'] = 240 if kind == 'row 1.0' else 480
            body = [table([6000], *(row(cell(6000, p(name(i), **look))) for i in range(1, 9))), p(f'end of {kind} {part}', before=0, after=0)]
        elif kind == 'box':
            body = [p(name(i), borders=box(('000000', 'FF0000')[i % 2]), **look) for i in range(1, 9)]
        elif kind == 'shade':
            body = [p(name(i), shade=TINTS[i % 6], **look) for i in range(1, 9)]
        elif kind == 'note':
            body = [p(name(i), *([k.note('the note')] if i == 2 else []), **look) for i in range(1, 9)]
        else:
            body = [p(name(i), before=0, after=0, line=600, rule='exact' if kind == 'exact' else 'atLeast') for i in range(1, 9)]
        if kind == 'note':
            bottom -= 0
        last = section(margins=(1440, 1440, bottom, 1440), kind='nextPage')
        if n + 1 < len(cases):
            body.append(p(r('.', size=1), section=last, before=0, after=0))
        out += body
    k.save(path, ''.join(out), last, fonts=dict(minor='Arial', major='Arial'))


def raised(path):
    """`H`, a superscript `2`, `H`, a subscript `2`, `H` in one face and size per line; then raised letters that are high or deep."""
    k = Package(size=11, after=0, line=240, fonts='Arial')
    out = []
    mark = lambda text, font, size, where: f'<w:r><w:rPr><w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:cs="{font}"/><w:sz w:val="{round(size * 2)}"/><w:vertAlign w:val="{where}"/></w:rPr><w:t>{text}</w:t></w:r>'
    for font in ('Arial', 'Times New Roman', 'Calibri', 'Cambria', 'Verdana', 'Georgia'):
        for size in (8, 9, 10, 10.5, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48):
            h = r('H', font=font, size=size)
            out.append(p(h, mark('2', font, size, 'superscript'), h, mark('2', font, size, 'subscript'), h, k.note('note') if font == 'Calibri' and size in (11, 24) else '', mark=run_look(size=size, font=font), **FLAT))
    for font in ('Arial', 'Calibri'):
        for where in ('superscript', 'subscript'):
            for text in ('2', 'Hg'):
                line = p(r('H', font=font, size=36), mark(text, font, 36, where), mark=run_look(size=36, font=font), **FLAT)
                plain = p(r('Hg', font=font, size=36), mark=run_look(size=36, font=font), **FLAT)
                out += [plain, line, line, plain]
    k.save(path, ''.join(out), section(), fonts=dict(minor='Arial', major='Arial'))


PROBES = {'lines': lines, 'page-end': page_end, 'justify': justify, 'justify-14': lambda path: justify(path, 14, 0.4), 'kern': kern, 'fonts': fonts,
          'justify-more': justify_more, 'justify-arabic': justify_arabic, 'justify-strokes': justify_strokes, 'arabic-lines': arabic_lines, 'page-end-more': page_end_more, 'raised': raised}

if __name__ == '__main__':
    folder = Path(sys.argv[1])
    folder.mkdir(parents=True, exist_ok=True)
    for name, make in PROBES.items():
        make(folder / f'{name}.docx')
        print(name)
