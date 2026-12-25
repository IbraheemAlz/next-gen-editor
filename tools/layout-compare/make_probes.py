#!/usr/bin/env python3
"""Small documents that ask Word one question each: make_probes.py <output folder>

lines     how high a line is and where its text stands in it (every paragraph is shaded: the PDF shows its box)
page-end  what must fit above the bottom margin
justify   how far a justified line may squeeze its spaces (`justify-14`: the same text in compatibility mode 14)
kern      when letters are kerned and joined
fonts     the line of each common font (`fonts-more`: of the rarer ones)
kinds     the line of a check box, a symbol, a bullet, an empty paragraph, Arabic beside Latin, a formula, a raised letter alone
unknown   which font Word takes for one it does not have, from what `fontTable.xml` says of it
justify-more, justify-arabic, page-end-more    the same questions beside tabs, in cells, in Arabic, under borders and notes
justify-strokes  where the letters of a line are drawn out, and what `distribute` does where there is no space
arabic-lines     where Arabic lines end and how strokes look in a face of ours, which travels in the document
raised    how large superscripts, subscripts and note marks are, how far they stand from the baseline, and whether they make a line higher
          (`raised-more`: in fonts whose own superscripts are smaller, and in Arabic)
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


# Families Word has, or a document from Windows names, whose lines nobody has read yet. Arabic text only in the last part.
FONTS_MORE = ['Wingdings 2', 'Wingdings 3', 'Webdings', 'MS Gothic', 'MS Mincho', 'Segoe UI Symbol', 'Segoe UI Emoji', 'Cambria Math',
              'Aptos Narrow', 'Aptos Light', 'Aptos SemiBold', 'Aptos ExtraBold', 'Aptos Black', 'Aptos Mono', 'Aptos Serif',
              'Arial Narrow', 'Arial Black', 'Comic Sans MS', 'Impact', 'Lucida Console', 'Lucida Sans Unicode', 'Lucida Sans', 'Lucida Bright',
              'Century', 'Century Schoolbook', 'Bookman Old Style', 'Rockwell', 'Tw Cen MT', 'Franklin Gothic Medium', 'Microsoft Sans Serif',
              'Segoe UI Light', 'Segoe UI Semibold', 'Segoe UI Semilight', 'Calisto MT', 'Goudy Old Style', 'Perpetua', 'Baskerville Old Face',
              'Bell MT', 'Bodoni MT', 'Californian FB', 'High Tower Text', 'Monotype Corsiva', 'Brush Script MT', 'Papyrus', 'Bahnschrift',
              'Sylfaen', 'Ebrima', 'Nirmala UI', 'Leelawadee UI', 'Sitka Text', 'Tenorite', 'Grandview', 'Seaford', 'Skeena', 'Bierstadt',
              'Avenir Next LT Pro', 'Amasis MT Pro', 'Walbaum Text', 'Posterama', 'Gill Sans Nova', 'Georgia Pro', 'Rockwell Nova', 'Verdana Pro',
              'Helvetica', 'Times', 'Courier', 'Open Sans', 'Roboto', 'Montserrat', 'SimSun', 'Microsoft YaHei', 'Malgun Gothic', 'Yu Gothic', 'Yu Mincho']
FONTS_ARABIC = ['Andalus', 'Aldhabi', 'Arabic Transparent', 'Simplified Arabic Fixed', 'Urdu Typesetting', 'Microsoft Uighur', 'Arial Unicode MS',
                'Microsoft Sans Serif', 'AL-Mohanad', 'AL-Mohanad Bold', 'DecoType Naskh', 'Diwani Letter', 'PT Bold Heading', 'Akhbar MT', 'Lotus Linotype',
                'Droid Arabic Naskh', 'Noto Naskh Arabic', 'Noto Kufi Arabic', 'Jameel Noori Nastaleeq', 'B Nazanin', 'Tajawal', 'Almarai']


def fonts(path, names=FONTS, latin_only=('Symbol', 'Wingdings')):
    k = Package(size=11, after=0, line=240, fonts='Arial')
    out, tint = [], iter(TINTS * 60)
    for font in names:
        for text, rtl in (('Hxg one', False), ('نص عربي', True)):
            if rtl and font in latin_only:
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


def raised_more(path):
    """The fonts whose own superscripts are not 0.65 of the size (Aptos, Palatino, Dubai: 0.6; MS Gothic: 0.5) and the Arabic ones."""
    k = Package(size=11, after=0, line=240, fonts='Arial')
    out = []

    def run(text, font, size, where='', rtl=False):
        raise_ = f'<w:vertAlign w:val="{where}"/>' if where else ''
        return (f'<w:r><w:rPr><w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:eastAsia="{font}" w:cs="{font}"/><w:sz w:val="{size * 2}"/><w:szCs w:val="{size * 2}"/>{raise_}'
                f'{"<w:rtl/>" if rtl else ""}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>')

    for font in ('Aptos', 'Palatino Linotype', 'Dubai', 'MS Gothic', 'Garamond', 'Gill Sans MT', 'Century Gothic', 'Courier New', 'Segoe UI'):
        for size in (11, 12, 24, 48):
            h = run('H', font, size)
            out.append(p(h, run('2', font, size, 'superscript'), h, run('2', font, size, 'subscript'), h, mark=run_look(size=size, font=font), **FLAT))
    for font in ('Traditional Arabic', 'Sakkal Majalla', 'Simplified Arabic', 'Times New Roman', 'Arial', 'Dubai'):
        for size in (16, 48):
            a = run('نص', font, size, rtl=True)
            out.append(p(a, run('2', font, size, 'superscript', rtl=True), a, run('ب', font, size, 'superscript', rtl=True), a, run('2', font, size, 'subscript', rtl=True), a,
                         bidi=True, mark=run_look(size=size, font=font) + '<w:rtl/>', **FLAT))
    k.save(path, ''.join(out), section(), fonts=dict(minor='Arial', major='Arial'))


class Cases:
    """One line of 24 pt per question under its name; every paragraph is shaded, so the PDF shows its box."""

    def __init__(self):
        self.package = Package(size=11, after=0, line=240, fonts='Arial')
        self.out, self.tint = [], iter(TINTS * 90)

    @staticmethod
    def face(ascii, cs=None, size=24, early='', cs_size=None):
        """`early`: what the schema has in front of the size; what comes behind it goes behind this."""
        return (f'<w:rFonts w:ascii="{ascii}" w:hAnsi="{ascii}" w:cs="{cs or ascii}"/>{early}'
                f'<w:sz w:val="{round(size * 2)}"/><w:szCs w:val="{round((cs_size or size) * 2)}"/>')

    def run(self, text, ascii='Arial', cs=None, size=24, early='', late='', rtl=False, cs_size=None):
        body = text if text.startswith('<') else f'<w:t xml:space="preserve">{text}</w:t>'
        return f'<w:r><w:rPr>{self.face(ascii, cs, size, early, cs_size)}{late}{"<w:rtl/>" if rtl else ""}</w:rPr>{body}</w:r>'

    def case(self, name, *runs, twice=False, mark=None, **look):
        self.out.append(p(r(name, size=7, font='Courier New'), mark=run_look(size=7, font='Courier New'), line=240, **FLAT))
        for _ in range(1 + twice):
            self.out.append(p(*runs, shade=next(self.tint), mark=mark or self.face('Arial'), **{**FLAT, 'line': 240, **look}))

    def save(self, path, **parts):
        self.package.save(path, ''.join(self.out), section(), fonts=dict(minor='Arial', major='Arial'), **parts)


def kinds(path):
    c = Cases()
    k, face, run, case = c.package, c.face, c.run, c.case

    def box(checked=False, size=24, font='MS Gothic', hint=' w:hint="eastAsia"'):
        look = f'<w:sz w:val="{size * 2}"/><w:szCs w:val="{size * 2}"/>'
        return check_box(checked).replace('</w:rPr><w:t>', f'{look}</w:rPr><w:t>').replace('MS Gothic', font).replace(' w:hint="eastAsia"', hint)

    symbol = lambda font, code: f'<w:sym w:font="{font}" w:char="{code}"/>'
    math = lambda inner, size=24: (f'<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{inner}</m:oMath>').replace(
        '<m:r>', f'<m:r><w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/><w:sz w:val="{size * 2}"/><w:szCs w:val="{size * 2}"/></w:rPr>')
    x, x2 = '<m:r><m:t>x</m:t></m:r>', '<m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup>'
    half = '<m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><m:t>b</m:t></m:r></m:den></m:f>'
    raised = '<w:vertAlign w:val="superscript"/>'

    case('check box, Calibri', box(), run(' Hxg', 'Calibri'), twice=True, mark=face('Calibri'))
    case('check box, Arial', box(), run(' Hxg'), twice=True)
    case('ticked box alone', box(True), twice=True)
    case('check box, Calibri x1.5', box(), run(' Hxg', 'Calibri'), twice=True, mark=face('Calibri'), line=360)
    case('check box, right to left', box(), run(' نص عربي', rtl=True), twice=True, bidi=True, mark=face('Arial') + '<w:rtl/>')
    case('check box of Segoe UI Symbol', box(font='Segoe UI Symbol', hint=''), run(' Hxg'), twice=True)
    case('the sign typed in Calibri', run('☐ Hxg', 'Calibri'), twice=True, mark=face('Calibri'))
    case('Latin in MS Gothic', run('Hxg', 'MS Gothic'), twice=True, mark=face('MS Gothic'))
    for font, code in (('Symbol', 'F0B7'), ('Wingdings', 'F0FC'), ('Wingdings 2', 'F052'), ('Wingdings 3', 'F07D'), ('Webdings', 'F061')):
        case(f'sym {font} beside Courier New', run('Hxg ', 'Courier New'), run(symbol(font, code), 'Courier New'), twice=True, mark=face('Courier New'))
        case(f'sym {font} alone', run(symbol(font, code), 'Courier New'), twice=True, mark=face('Courier New'))
    names = ('Symbol', 'Wingdings', 'Courier New', 'Wingdings 2', 'Wingdings 3', 'Webdings', 'MS Gothic', 'Arial', 'number')
    for n, name in enumerate(names):
        case(f'bullet {name} beside Courier New', run('Hxg', 'Courier New'), twice=True, mark=face('Courier New'), num=(n + 1, 0))
    case('bullet Symbol, right to left', run('نص عربي', rtl=True), twice=True, bidi=True, mark=face('Arial') + '<w:rtl/>', num=(1, 0))
    case('number, right to left, Traditional Arabic', run('نص عربي', 'Arial', 'Traditional Arabic', rtl=True), twice=True, bidi=True, mark=face('Arial', 'Traditional Arabic') + '<w:rtl/>', num=(9, 0))
    case('number, right to left, text Arial, mark Traditional Arabic', run('نص عربي', rtl=True), twice=True, bidi=True, mark=face('Arial', 'Traditional Arabic') + '<w:rtl/>', num=(9, 0))
    case('empty item, bullet Symbol, Courier New', twice=True, mark=face('Courier New'), num=(1, 0))
    two = face('Verdana', 'Traditional Arabic')
    case('empty, Verdana / Traditional Arabic', twice=True, mark=two)
    case('empty, right to left, mark says nothing', twice=True, mark=two, bidi=True)
    case('empty, right to left, mark w:rtl', twice=True, mark=two + '<w:rtl/>', bidi=True)
    case('empty, left to right, mark w:rtl', twice=True, mark=two + '<w:rtl/>')
    case('nothing between two breaks of 8', run('Hxg'), run('<w:br/>', size=8), run('<w:br/>', size=8), run('Hxg'))
    case('blanks of 24, mark of 8', run('   ', 'Verdana'), twice=True, mark=face('Arial', size=8))
    mixed = [run('Hxg ', 'Calibri', 'Traditional Arabic'), run('نص عربي', 'Calibri', 'Traditional Arabic', rtl=True), run(' Hxg', 'Calibri', 'Traditional Arabic')]
    case('Calibri and Traditional Arabic', *mixed, twice=True, mark=face('Calibri', 'Traditional Arabic'))
    case('the same, right to left', *mixed, twice=True, bidi=True, mark=face('Calibri', 'Traditional Arabic') + '<w:rtl/>')
    case('Arabic in Traditional Arabic, a blank of Calibri', mixed[1], run(' ', 'Calibri'), twice=True)
    case('digits marked w:rtl', run('2026', 'Arial', 'Traditional Arabic', rtl=True), twice=True)
    case('signs marked w:rtl', run('( : )', 'Arial', 'Traditional Arabic', rtl=True), twice=True)
    case('Latin marked w:rtl', run('Hxg', 'Arial', 'Traditional Arabic', rtl=True), twice=True)
    case('Arabic not marked', run('نص عربي', 'Arial', 'Traditional Arabic'), twice=True)
    for name, inner in (('x', x), ('x squared', x2), ('a over b', half)):
        case(f'formula {name} alone in the line', math(inner), twice=True)
        case(f'formula {name} beside Arial', run('Hxg '), math(inner), run(' Hxg'), twice=True)
        case(f'formula {name} on a line of its own', f'<m:oMathPara xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{math(inner)}</m:oMathPara>', twice=True)
    case('superscript alone', run('2', late=raised), twice=True)
    case('superscript of Verdana beside Arial', run('Hxg'), run('Hxg', 'Verdana', late=raised), twice=True)
    case('raised by 6, alone', run('Hxg', early='<w:position w:val="12"/>'), twice=True)
    case('lowered by 6, beside', run('Hxg'), run('Hxg', early='<w:position w:val="-12"/>'), twice=True)
    case('small capitals, small letters only', run('hxg', early='<w:smallCaps/>'), twice=True)
    pic = k.add_picture(40, 40, (91, 155, 213))
    drawing = picture(pic, 1, 5, 5).removeprefix('<w:r>').removesuffix('</w:r>')
    case('picture of 5 in Verdana 24', run(drawing, 'Verdana'), twice=True)
    one = lambda text, **look: [level(0, 'bullet', text, 720, 360, **look)]
    lists = [one('\uf0b7', font='Symbol'), one('\uf0a7', font='Wingdings'), one('o', font='Courier New'), one('\uf052', font='Wingdings 2'), one('\uf07d', font='Wingdings 3'),
             one('\uf061', font='Webdings'), one('☐', font='MS Gothic'), one('\u2022', font='Arial'), [level(0, 'decimal', '%1.', 720, 360)]]
    c.save(path, lists=lists)


def kinds_more(path):
    """What `kinds` left open: blanks beside smaller text, small capitals, digits in marked text, signs a font does not have."""
    c = Cases()
    face, run, case = c.face, c.run, c.case
    small, word, blanks, stop = face('Arial', size=8), run('Hxg', size=8), run('   '), lambda size: run('<w:br/>', size=size)
    case('text of 8, blanks of 24 behind it', word, blanks, twice=True, mark=small)
    case('blanks of 24 between words of 8', word, blanks, word, twice=True, mark=small)
    case('tab of 24 between words of 8', word, run('<w:tab/>'), word, twice=True, mark=small)
    case('tab of 24 alone, mark of 8', run('<w:tab/>'), twice=True, mark=small)
    case('hard blank of 24 alone, mark of 8', run('\u00a0'), twice=True, mark=small)
    case('hard blank of 24 between words of 8', word, run('\u00a0'), word, twice=True, mark=small)
    case('blanks of 8, mark of 24', run('   ', size=8), twice=True)
    case('blanks of 24 and a break of 8, then a word of 8', blanks, stop(8), word, twice=True, mark=small)
    case('word of 8 and a break of 24, then a word of 8', word, stop(24), word, twice=True, mark=small)
    case('word of 8 and a break of 24, mark of 8', word, stop(24), twice=True, mark=small)
    up, down = '<w:position w:val="12"/>', '<w:position w:val="-12"/>'
    case('raised by 6, alone, x1.5', run('Hxg', early=up), twice=True, line=360)
    case('lowered by 6, alone', run('Hxg', early=down), twice=True)
    case('raised by 6 and lowered by 6', run('Hxg', early=up), run('Hxg', early=down), twice=True)
    raised, caps = '<w:vertAlign w:val="superscript"/>', '<w:smallCaps/>'
    case('superscript alone, x1.5', run('2', late=raised), twice=True, line=360)
    case('small capitals of 8 9 10 10.5 11 12 13 14 15 16 18 20 22 28',
         *(run('hxg ', size=size, early=caps) for size in (8, 9, 10, 10.5, 11, 12, 13, 14, 15, 16, 18, 20, 22, 28)), twice=True)
    case('small capitals, superscript', run('Hxg', early=caps), run('hxg', early=caps, late=raised), twice=True)
    arabic = lambda text, rtl=True, late='': run(text, 'Arial', 'Traditional Arabic', early='<w:bCs/>', cs_size=32, rtl=rtl, late=late)
    for name, text in (('digits between Arabic words', 'نص 2026 نص'), ('digits behind an Arabic letter', 'ب2026'), ('digits in front of Arabic', '2026 نص'),
                       ('signs of numbers', '3,500.75 12/25 50% 1-2 +5 $7 12:30 (9) #1'), ('Arabic digits', '٢٠٢٦ ٣٫٥'), ('Latin letters and digits', 'Hxg 2026')):
        case(f'{name}, marked', arabic(text), twice=True)
        case(f'{name}, marked, right to left', arabic(text), bidi=True, mark=face('Arial', 'Traditional Arabic') + '<w:rtl/>')
        case(f'{name}, not marked', arabic(text, rtl=False))
    case('digits and Latin letters marked w:cs', arabic('2026 Hxg', rtl=False, late='<w:cs/>'), twice=True)
    c.out.append(p(r('signs a font does not have, one a line, in Calibri', size=7, font='Courier New'), mark=run_look(size=7, font='Courier New'), page_break_before=True))
    for sign in '☐☑☒✓✔✗●○■□▪◆➢→⇒☎✉★♥中あ한😀אअ':
        c.out.append(p(run(f'Hxg {sign}', 'Calibri'), shade=next(c.tint), mark=face('Calibri'), line=240, **FLAT))
    for sign in '☐✓●ﷺ﷽':
        c.out.append(p(run(f'نص {sign}', 'Calibri', 'Traditional Arabic', rtl=True), shade=next(c.tint), bidi=True, mark=face('Calibri', 'Traditional Arabic') + '<w:rtl/>', line=240, **FLAT))
    c.save(path)


def unknown(path):
    """The names exist nowhere; what the font table says of each is all Word can go by."""
    k = Package(size=11, after=0, line=240, fonts='Arial')
    table = [
        # name, panose1, charset, family, pitch, altName
        ('Nosuch Swiss', '020B0604020202020204', '00', 'swiss', 'variable', None), ('Nosuch Roman', '02020603050405020304', '00', 'roman', 'variable', None),
        ('Nosuch Modern', '02070309020205020404', '00', 'modern', 'fixed', None), ('Nosuch Script', '03010101010201010101', '00', 'script', 'variable', None),
        ('Nosuch Decorative', '04020705040A02060702', '00', 'decorative', 'variable', None), ('Nosuch Auto', None, '00', 'auto', 'variable', None),
        ('Nosuch Swiss Only', None, '00', 'swiss', None, None), ('Nosuch Roman Only', None, '00', 'roman', None, None), ('Nosuch Panose Sans', '020B0604020202020204', None, None, None, None),
        ('Nosuch Like Verdana', '020B0604030504040204', '00', 'swiss', 'variable', 'Verdana'), ('Nosuch Alt Only', None, None, None, None, 'Georgia'),
        ('Nosuch Alt List', None, None, None, None, 'Nowhere, Georgia'), ('Nosuch Signs', '05050102010706020507', '02', 'roman', 'variable', None),
        ('Nosuch Arabic Swiss', '020B0604020202020204', 'B2', 'swiss', 'variable', None), ('Nosuch Arabic Roman', '02020603050405020304', 'B2', 'roman', 'variable', None),
        ('Nosuch Arabic Auto', '00000000000000000000', 'B2', 'auto', 'variable', None), ('Nosuch Arabic Alt', None, 'B2', 'auto', 'variable', 'Traditional Arabic'),
    ]
    entry = lambda name, panose, charset, family, pitch, alt: (
        f'<w:font w:name="{name}">' + (f'<w:altName w:val="{alt}"/>' if alt else '') + (f'<w:panose1 w:val="{panose}"/>' if panose else '')
        + (f'<w:charset w:val="{charset}"/>' if charset else '') + (f'<w:family w:val="{family}"/>' if family else '') + (f'<w:pitch w:val="{pitch}"/>' if pitch else '') + '</w:font>')
    k.parts['word/fontTable.xml'] = f'{HEAD}<w:fonts {NS}>{"".join(entry(*row) for row in table)}</w:fonts>'
    k.types.append(('/word/fontTable.xml', 'fontTable+xml'))
    k._relate('fontTable', 'fontTable.xml')
    out, tint = [], iter(TINTS * 60)
    for font in [row[0] for row in table] + ['Nosuch Not Listed']:
        for text, rtl in (('Hxg one', False), ('نص عربي', True), ('bold', None)):
            face = f'<w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:cs="{font}"/>{"<w:b/><w:bCs/>" if rtl is None else ""}<w:sz w:val="48"/><w:szCs w:val="48"/>'
            run = f'<w:r><w:rPr>{face}{"<w:rtl/>" if rtl else ""}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>'
            out.append(p(r(font + {True: ' ar', None: ' b'}.get(rtl, ''), size=6, font='Courier New'), mark=run_look(size=6, font='Courier New'), keep_next=True))
            out.append(p(run, shade=next(tint), mark=face, keep_lines=True))
    k.save(path, ''.join(out), section(), fonts=dict(minor='Arial', major='Arial'))


PROBES = {'lines': lines, 'page-end': page_end, 'justify': justify, 'justify-14': lambda path: justify(path, 14, 0.4), 'kern': kern, 'fonts': fonts,
          'justify-more': justify_more, 'justify-arabic': justify_arabic, 'justify-strokes': justify_strokes,
          'arabic-lines': arabic_lines, 'page-end-more': page_end_more, 'raised': raised, 'raised-more': raised_more,
          'kinds': kinds, 'kinds-more': kinds_more, 'unknown': unknown,
          'fonts-more': lambda path: fonts(path, FONTS_MORE + FONTS_ARABIC, FONTS_MORE)}

if __name__ == '__main__':
    folder = Path(sys.argv[1])
    folder.mkdir(parents=True, exist_ok=True)
    for name, make in PROBES.items():
        make(folder / f'{name}.docx')
        print(name)
