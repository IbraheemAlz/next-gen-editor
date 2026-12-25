"""The parts of a .docx as Word writes them, for `make_documents.py`: styles, theme, settings, lists, notes, headers.

Everything here is written by hand from ECMA-376 and from the values Word shows in its own dialogs (Normal: 11 pt, line
1.08, 8 pt after; Heading 1: 16 pt, 12 pt before ...). No file of Microsoft's is copied. Lengths are twips unless a name
ends in `_pt`.
"""
import struct
import zipfile
import zlib
from xml.sax.saxutils import escape

NS = (
    'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" '
    'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" '
    'xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" '
    'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" '
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    'xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" '
    'xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" '
    'xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14"'
)
HEAD = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
REL = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships'
WML = 'application/vnd.openxmlformats-officedocument.wordprocessingml.'
A4 = (11906, 16838)
LETTER = (12240, 15840)


# ---- text -----------------------------------------------------------------------------------------------------------

def r(text, *, b=False, i=False, size=None, font=None, color=None, style=None, rtl=False, caps=False, lowered=None, extra=''):
    """One run. `size` in points, `lowered` in half-points."""
    props = ''
    if style:
        props += f'<w:rStyle w:val="{style}"/>'
    if font:
        props += f'<w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:cs="{font}"/>'
    if b:
        props += '<w:b/><w:bCs/>'
    if i:
        props += '<w:i/><w:iCs/>'
    if caps:
        props += '<w:caps/>'
    if color:
        props += f'<w:color w:val="{color}"/>'
    if lowered:
        props += f'<w:position w:val="-{lowered}"/>'
    if size:
        props += f'<w:sz w:val="{round(size * 2)}"/><w:szCs w:val="{round(size * 2)}"/>'
    props += extra
    if rtl:
        props += '<w:rtl/>'
    body = ''
    for k, part in enumerate(text.split('\t')):
        if k:
            body += '<w:tab/>'
        for n, line in enumerate(part.split('\n')):
            if n:
                body += '<w:br/>'
            if line:
                body += f'<w:t xml:space="preserve">{escape(line)}</w:t>'
    return f'<w:r>{"<w:rPr>" + props + "</w:rPr>" if props else ""}{body}</w:r>'


def ar(text, **look):
    """Arabic text, marked as Word marks what is typed with an Arabic keyboard."""
    return r(text, rtl=True, **look)


def field(code, shown, **look):
    mark = lambda kind: f'<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>'
    return (
        mark('begin') + f'<w:r><w:instrText xml:space="preserve"> {escape(code)} </w:instrText></w:r>'
        + mark('separate') + r(shown, **look) + mark('end')
    )


def bookmark(number, name, inner):
    return f'<w:bookmarkStart w:id="{number}" w:name="{name}"/>{inner}<w:bookmarkEnd w:id="{number}"/>'


PAGE_BREAK = '<w:r><w:br w:type="page"/></w:r>'
COLUMN_BREAK = '<w:r><w:br w:type="column"/></w:r>'


def note_ref(number):
    return f'<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteReference w:id="{number}"/></w:r>'


# ---- paragraphs -----------------------------------------------------------------------------------------------------

def p(*runs, style=None, jc=None, before=None, after=None, line=None, rule='auto', left=None, right=None, first=None,
      hanging=None, tabs=None, num=None, bidi=False, keep_next=False, keep_lines=False, page_break_before=False,
      borders='', shade=None, contextual=False, frame='', section='', mark=''):
    """One paragraph. Strings that are not runs yet become plain ones."""
    q = f'<w:pStyle w:val="{style}"/>' if style else ''
    q += '<w:keepNext/>' if keep_next else ''
    q += '<w:keepLines/>' if keep_lines else ''
    q += '<w:pageBreakBefore/>' if page_break_before else ''
    q += frame
    if num:
        q += f'<w:numPr><w:ilvl w:val="{num[1]}"/><w:numId w:val="{num[0]}"/></w:numPr>'
    q += f'<w:pBdr>{borders}</w:pBdr>' if borders else ''
    q += f'<w:shd w:val="clear" w:color="auto" w:fill="{shade}"/>' if shade else ''
    if tabs:
        q += '<w:tabs>' + ''.join(
            f'<w:tab w:val="{t[0]}"{f" w:leader={chr(34)}{t[2]}{chr(34)}" if len(t) > 2 else ""} w:pos="{t[1]}"/>' for t in tabs
        ) + '</w:tabs>'
    q += '<w:bidi/>' if bidi else ''
    space = ''
    space += f' w:before="{before}"' if before is not None else ''
    space += f' w:after="{after}"' if after is not None else ''
    space += f' w:line="{line}" w:lineRule="{rule}"' if line is not None else ''
    q += f'<w:spacing{space}/>' if space else ''
    ind = ''
    ind += f' w:left="{left}"' if left is not None else ''
    ind += f' w:right="{right}"' if right is not None else ''
    ind += f' w:hanging="{hanging}"' if hanging is not None else ''
    ind += f' w:firstLine="{first}"' if first is not None else ''
    q += f'<w:ind{ind}/>' if ind else ''
    q += '<w:contextualSpacing/>' if contextual else ''
    q += f'<w:jc w:val="{jc}"/>' if jc else ''
    q += f'<w:rPr>{mark}</w:rPr>' if mark else ''
    q += section
    inner = ''.join(x if x.startswith('<') else r(x) for x in runs if x)
    return f'<w:p>{"<w:pPr>" + q + "</w:pPr>" if q else ""}{inner}</w:p>'


def line_border(side, size=4, space=1, color='auto', val='single'):
    return f'<w:{side} w:val="{val}" w:sz="{size}" w:space="{space}" w:color="{color}"/>'


def drop_cap(letter, lines=3, size=55.5, pitch=290):
    """What Insert > Drop Cap > Dropped writes: the letter alone in a frame as high as `lines` body lines."""
    frame = f'<w:framePr w:dropCap="drop" w:lines="{lines}" w:wrap="around" w:vAnchor="text" w:hAnchor="text"/>'
    return p(r(letter, size=size, lowered=10), frame=frame, keep_next=True, after=0, line=lines * pitch, rule='exact')


# ---- tables ---------------------------------------------------------------------------------------------------------

def cell(width, *content, span=1, fill=None, valign=None, borders='', merge=None):
    q = f'<w:tcW w:w="{width}" w:type="dxa"/>'
    q += f'<w:gridSpan w:val="{span}"/>' if span > 1 else ''
    q += {'start': '<w:vMerge w:val="restart"/>', 'go': '<w:vMerge/>', None: ''}[merge]
    q += f'<w:tcBorders>{borders}</w:tcBorders>' if borders else ''
    q += f'<w:shd w:val="clear" w:color="auto" w:fill="{fill}"/>' if fill else ''
    q += f'<w:vAlign w:val="{valign}"/>' if valign else ''
    return f'<w:tc><w:tcPr>{q}</w:tcPr>{"".join(content) or p()}</w:tc>'


def row(*cells, header=False, whole=False, height=None, rule='atLeast'):
    q = '<w:cantSplit/>' if whole else ''
    q += f'<w:trHeight w:val="{height}" w:hRule="{rule}"/>' if height else ''
    q += '<w:tblHeader/>' if header else ''
    return f'<w:tr>{"<w:trPr>" + q + "</w:trPr>" if q else ""}{"".join(cells)}</w:tr>'


def table(widths, *rows, style='TableGrid', borders=None, jc=None, bidi=False, look='04A0', indent=None, layout=None,
          width=None):
    q = f'<w:tblStyle w:val="{style}"/>' if style else ''
    q += '<w:bidiVisual/>' if bidi else ''
    q += f'<w:tblW w:w="{width}" w:type="dxa"/>' if width else '<w:tblW w:w="0" w:type="auto"/>'
    q += f'<w:jc w:val="{jc}"/>' if jc else ''
    q += f'<w:tblInd w:w="{indent}" w:type="dxa"/>' if indent is not None else ''
    q += f'<w:tblBorders>{borders}</w:tblBorders>' if borders else ''
    q += f'<w:tblLayout w:type="{layout}"/>' if layout else ''
    bit = lambda mask: int(int(look, 16) & mask != 0)
    q += (
        f'<w:tblLook w:val="{look}" w:firstRow="{bit(0x20)}" w:lastRow="{bit(0x40)}" w:firstColumn="{bit(0x80)}" '
        f'w:lastColumn="{bit(0x100)}" w:noHBand="{bit(0x200)}" w:noVBand="{bit(0x400)}"/>'
    )
    grid = ''.join(f'<w:gridCol w:w="{w}"/>' for w in widths)
    return f'<w:tbl><w:tblPr>{q}</w:tblPr><w:tblGrid>{grid}</w:tblGrid>{"".join(rows)}</w:tbl>'


NO_LINES = ''.join(f'<w:{s} w:val="none" w:sz="0" w:space="0" w:color="auto"/>'
                   for s in ('top', 'left', 'bottom', 'right', 'insideH', 'insideV'))


# ---- pictures and text boxes ----------------------------------------------------------------------------------------

def png(width, height, color):
    """A picture with a frame and a diagonal, so that a page image shows at once whether it is turned or cut."""
    rows = b''
    for y in range(height):
        line = bytearray([0])
        for x in range(width):
            edge = x < 3 or y < 3 or x >= width - 3 or y >= height - 3 or abs(x * height - y * width) < 2 * width
            line += bytes(v // 2 for v in color) if edge else bytes(color)
        rows += bytes(line)
    chunk = lambda tag, data: struct.pack('>I', len(data)) + tag + data + struct.pack('>I', zlib.crc32(tag + data))
    return (b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 2, 0, 0, 0))
            + chunk(b'IDAT', zlib.compress(rows, 9)) + chunk(b'IEND', b''))


def emu(pt):
    return round(pt * 12700)


def _graphic(rel, number, w_pt, h_pt):
    return (
        '<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr>'
        f'<pic:cNvPr id="{number}" name="Picture {number}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rel}"/>'
        f'<a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{emu(w_pt)}" '
        f'cy="{emu(h_pt)}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>'
    )


def picture(rel, number, w_pt, h_pt):
    return (
        f'<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{emu(w_pt)}" cy="{emu(h_pt)}"/>'
        f'<wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="{number}" name="Picture {number}"/><wp:cNvGraphicFramePr/>'
        f'{_graphic(rel, number, w_pt, h_pt)}</wp:inline></w:drawing></w:r>'
    )


def _anchor(number, w_pt, h_pt, x, y, wrap, graphic, gap_pt=9, behind=0):
    place = lambda axis, at: (
        f'<wp:position{axis} relativeFrom="{at[0]}">'
        + (f'<wp:align>{at[1]}</wp:align>' if isinstance(at[1], str) else f'<wp:posOffset>{emu(at[1])}</wp:posOffset>')
        + f'</wp:position{axis}>'
    )
    around = {'square': '<wp:wrapSquare wrapText="bothSides"/>', 'top': '<wp:wrapTopAndBottom/>', 'none': '<wp:wrapNone/>'}[wrap]
    return (
        f'<w:drawing><wp:anchor distT="0" distB="0" distL="{emu(gap_pt)}" distR="{emu(gap_pt)}" simplePos="0" '
        f'relativeHeight="25165{number:04}" behindDoc="{behind}" locked="0" layoutInCell="1" allowOverlap="1">'
        f'<wp:simplePos x="0" y="0"/>{place("H", x)}{place("V", y)}<wp:extent cx="{emu(w_pt)}" cy="{emu(h_pt)}"/>'
        f'<wp:effectExtent l="0" t="0" r="0" b="0"/>{around}<wp:docPr id="{number}" name="Object {number}"/>'
        f'<wp:cNvGraphicFramePr/>{graphic}</wp:anchor></w:drawing>'
    )


def floating_picture(rel, number, w_pt, h_pt, x, y, wrap='square'):
    """`x`, `y`: (relative to, points or an alignment such as 'right')."""
    return f'<w:r>{_anchor(number, w_pt, h_pt, x, y, wrap, _graphic(rel, number, w_pt, h_pt))}</w:r>'


def text_box(number, w_pt, h_pt, x, y, content, wrap='square', fill='DEEAF6'):
    graphic = (
        '<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp>'
        f'<wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{emu(w_pt)}" cy="{emu(h_pt)}"/></a:xfrm>'
        f'<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="{fill}"/></a:solidFill>'
        '<a:ln w="9525"><a:solidFill><a:srgbClr val="2F5496"/></a:solidFill></a:ln></wps:spPr>'
        f'<wps:txbx><w:txbxContent>{content}</w:txbxContent></wps:txbx>'
        '<wps:bodyPr rot="0" vert="horz" wrap="square" lIns="91440" tIns="45720" rIns="91440" bIns="45720" anchor="t">'
        '<a:noAutofit/></wps:bodyPr></wps:wsp></a:graphicData></a:graphic>'
    )
    return (
        '<w:r><mc:AlternateContent><mc:Choice Requires="wps">'
        f'{_anchor(number, w_pt, h_pt, x, y, wrap, graphic)}</mc:Choice></mc:AlternateContent></w:r>'
    )


def check_box(checked=False):
    """A check box as Developer > Check Box Content Control writes it."""
    return (
        f'<w:sdt><w:sdtPr><w14:checkbox><w14:checked w14:val="{int(checked)}"/><w14:checkedState w14:val="2612" w14:font="MS Gothic"/>'
        '<w14:uncheckedState w14:val="2610" w14:font="MS Gothic"/></w14:checkbox></w:sdtPr><w:sdtContent>'
        '<w:r><w:rPr><w:rFonts w:ascii="MS Gothic" w:eastAsia="MS Gothic" w:hAnsi="MS Gothic" w:hint="eastAsia"/></w:rPr>'
        f'<w:t>{"☒" if checked else "☐"}</w:t></w:r></w:sdtContent></w:sdt>'
    )


# ---- sections -------------------------------------------------------------------------------------------------------

def section(size=A4, margins=(1440, 1440, 1440, 1440), refs='', kind=None, columns=1, gap=720, rule=False, title=False,
            landscape=False, borders='', valign=None, start=None, header=708, footer=708, bidi=False, grid=360):
    """`margins`: top, right, bottom, left."""
    w, h = size[::-1] if landscape else size
    top, right, bottom, left = margins
    q = refs
    q += f'<w:type w:val="{kind}"/>' if kind else ''
    q += f'<w:pgSz w:w="{w}" w:h="{h}"{" w:orient=" + chr(34) + "landscape" + chr(34) if landscape else ""}/>'
    q += (f'<w:pgMar w:top="{top}" w:right="{right}" w:bottom="{bottom}" w:left="{left}" w:header="{header}" '
          f'w:footer="{footer}" w:gutter="0"/>')
    q += f'<w:pgBorders w:offsetFrom="page">{borders}</w:pgBorders>' if borders else ''
    q += f'<w:pgNumType w:start="{start}"/>' if start is not None else ''
    q += (f'<w:cols{" w:num=" + chr(34) + str(columns) + chr(34) if columns > 1 else ""}'
          f'{" w:sep=" + chr(34) + "1" + chr(34) if rule else ""} w:space="{gap}"/>')
    q += f'<w:vAlign w:val="{valign}"/>' if valign else ''
    q += '<w:titlePg/>' if title else ''
    q += '<w:bidi/>' if bidi else ''
    q += f'<w:docGrid w:linePitch="{grid}"/>'
    return f'<w:sectPr>{q}</w:sectPr>'


# ---- lists ----------------------------------------------------------------------------------------------------------

def level(k, fmt, text, left, hanging, font=None, style=None, jc='left', bold=False):
    face = f'<w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:hint="default"/>' if font else ''
    look = face + ('<w:b/>' if bold else '')
    return (
        f'<w:lvl w:ilvl="{k}"><w:start w:val="1"/><w:numFmt w:val="{fmt}"/>{f"<w:pStyle w:val={chr(34)}{style}{chr(34)}/>" if style else ""}'
        f'<w:lvlText w:val="{text}"/><w:lvlJc w:val="{jc}"/><w:pPr><w:ind w:left="{left}" w:hanging="{hanging}"/></w:pPr>'
        f'{"<w:rPr>" + look + "</w:rPr>" if look else ""}</w:lvl>'
    )


BULLETS = [level(k, 'bullet', t, 720 * (k + 1), 360, font=f) for k, (t, f) in
           enumerate([('\uf0b7', 'Symbol'), ('o', 'Courier New'), ('\uf0a7', 'Wingdings')] * 3)]
NUMBERS = [level(k, f, f'%{k + 1}.', 720 * (k + 1), 180 if f == 'lowerRoman' else 360, jc='right' if f == 'lowerRoman' else 'left')
           for k, f in enumerate(['decimal', 'lowerLetter', 'lowerRoman'] * 3)]
HEADINGS = [level(k, 'decimal', '.'.join(f'%{n + 1}' for n in range(k + 1)), w, w, style=f'Heading{k + 1}')
            for k, w in enumerate((432, 576, 720))]
CLAUSES = [level(0, 'decimal', '%1.', 360, 360, bold=True), level(1, 'decimal', '%1.%2', 792, 432),
           level(2, 'decimal', '%1.%2.%3', 1224, 504)]


def numbering(*lists):
    """`w:num` 1 .. n, each on an abstract list of its own."""
    kinds = ''.join(
        f'<w:abstractNum w:abstractNumId="{i}"><w:multiLevelType w:val="{"multilevel" if len(x) < 9 else "hybridMultilevel"}"/>'
        f'{"".join(x)}</w:abstractNum>' for i, x in enumerate(lists)
    )
    nums = ''.join(f'<w:num w:numId="{i + 1}"><w:abstractNumId w:val="{i}"/></w:num>' for i in range(len(lists)))
    return f'{HEAD}<w:numbering {NS}>{kinds}{nums}</w:numbering>'


# ---- styles, theme, settings ----------------------------------------------------------------------------------------

def _style(kind, name, title, based='Normal', nxt=None, ppr='', rpr='', extra='', default=False, link=None):
    return (
        f'<w:style w:type="{kind}"{" w:default=" + chr(34) + "1" + chr(34) if default else ""} w:styleId="{name}"><w:name w:val="{title}"/>'
        + (f'<w:basedOn w:val="{based}"/>' if based else '') + (f'<w:next w:val="{nxt}"/>' if nxt else '')
        + (f'<w:link w:val="{link}"/>' if link else '') + '<w:qFormat/>'
        + (f'<w:pPr>{ppr}</w:pPr>' if ppr else '') + (f'<w:rPr>{rpr}</w:rPr>' if rpr else '') + extra + '</w:style>'
    )


def _heading(k, size, before, color, ppr=''):
    fonts = '<w:rFonts w:asciiTheme="majorHAnsi" w:eastAsiaTheme="majorEastAsia" w:hAnsiTheme="majorHAnsi" w:cstheme="majorBidi"/>'
    return _style('paragraph', f'Heading{k}', f'heading {k}', nxt='Normal',
                  ppr=f'<w:keepNext/><w:keepLines/>{ppr}<w:spacing w:before="{before}" w:after="0"/><w:outlineLvl w:val="{k - 1}"/>',
                  rpr=f'{fonts}<w:color w:val="{color}"/><w:sz w:val="{size}"/><w:szCs w:val="{size}"/>')


GRID = ''.join(f'<w:{s} w:val="single" w:sz="4" w:space="0" w:color="auto"/>' for s in ('top', 'left', 'bottom', 'right', 'insideH', 'insideV'))


def _banded(name, title, dark, light, line):
    """The look of Word's "Grid Table 4 - Accent 1": a dark head row, every other row tinted."""
    lines = ''.join(f'<w:{s} w:val="single" w:sz="4" w:space="0" w:color="{line}"/>' for s in ('top', 'left', 'bottom', 'right', 'insideH', 'insideV'))
    head = ''.join(f'<w:{s} w:val="single" w:sz="4" w:space="0" w:color="{dark}"/>' for s in ('top', 'left', 'bottom', 'right'))
    fill = lambda c: f'<w:shd w:val="clear" w:color="auto" w:fill="{c}"/>'
    extra = (
        f'<w:tblPr><w:tblStyleRowBandSize w:val="1"/><w:tblStyleColBandSize w:val="1"/><w:tblBorders>{lines}</w:tblBorders></w:tblPr>'
        '<w:tblStylePr w:type="firstRow"><w:rPr><w:b/><w:bCs/><w:color w:val="FFFFFF"/></w:rPr>'
        f'<w:tcPr><w:tcBorders>{head}</w:tcBorders>{fill(dark)}</w:tcPr></w:tblStylePr>'
        '<w:tblStylePr w:type="firstCol"><w:rPr><w:b/><w:bCs/></w:rPr></w:tblStylePr>'
        f'<w:tblStylePr w:type="band1Horz"><w:tcPr>{fill(light)}</w:tcPr></w:tblStylePr>'
    )
    return _style('table', name, title, based='TableNormal', ppr='<w:spacing w:after="0" w:line="240" w:lineRule="auto"/>', extra=extra)


def styles(size=11, after=160, line=259, fonts=None, numbered_headings=False, tab_at=(4513, 9026), more=''):
    """`fonts`: None = the theme's (Calibri), else one family for everything."""
    face = (f'<w:rFonts w:ascii="{fonts}" w:eastAsia="{fonts}" w:hAnsi="{fonts}" w:cs="{fonts}"/>' if fonts else
            '<w:rFonts w:asciiTheme="minorHAnsi" w:eastAsiaTheme="minorHAnsi" w:hAnsiTheme="minorHAnsi" w:cstheme="minorBidi"/>')
    plain = '<w:spacing w:after="0" w:line="240" w:lineRule="auto"/>'
    bar = f'<w:tabs><w:tab w:val="center" w:pos="{tab_at[0]}"/><w:tab w:val="right" w:pos="{tab_at[1]}"/></w:tabs>'
    num = (lambda k: f'<w:numPr><w:ilvl w:val="{k}"/><w:numId w:val="1"/></w:numPr>') if numbered_headings else (lambda k: '')
    toc = lambda k: _style('paragraph', f'TOC{k}', f'toc {k}', nxt='Normal',
                           ppr=f'<w:spacing w:after="100"/>{f"<w:ind w:left={chr(34)}{220 * (k - 1)}{chr(34)}/>" if k > 1 else ""}')
    s = (
        f'<w:docDefaults><w:rPrDefault><w:rPr>{face}<w:sz w:val="{round(size * 2)}"/><w:szCs w:val="{round(size * 2)}"/>'
        '<w:lang w:val="en-US" w:eastAsia="en-US" w:bidi="ar-SA"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr>'
        f'<w:spacing w:after="{after}" w:line="{line}" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>'
        + _style('paragraph', 'Normal', 'Normal', based=None, default=True)
        + _heading(1, 32, 240, '2F5496', num(0)) + _heading(2, 26, 40, '2F5496', num(1)) + _heading(3, 24, 40, '1F3763', num(2))
        + '<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/></w:style>'
        + '<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:uiPriority w:val="99"/><w:semiHidden/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>'
        + '<w:style w:type="numbering" w:default="1" w:styleId="NoList"><w:name w:val="No List"/><w:uiPriority w:val="99"/><w:semiHidden/></w:style>'
        + _style('paragraph', 'Title', 'Title', nxt='Normal', ppr='<w:spacing w:after="0" w:line="240" w:lineRule="auto"/><w:contextualSpacing/>',
                 rpr='<w:rFonts w:asciiTheme="majorHAnsi" w:eastAsiaTheme="majorEastAsia" w:hAnsiTheme="majorHAnsi" w:cstheme="majorBidi"/><w:spacing w:val="-10"/><w:kern w:val="28"/><w:sz w:val="56"/><w:szCs w:val="56"/>')
        + _style('paragraph', 'Subtitle', 'Subtitle', nxt='Normal', rpr='<w:color w:val="5A5A5A"/><w:spacing w:val="15"/>')
        + _style('paragraph', 'ListParagraph', 'List Paragraph', ppr='<w:ind w:left="720"/><w:contextualSpacing/>')
        + _style('paragraph', 'NoSpacing', 'No Spacing', based=None, ppr=plain)
        + _style('paragraph', 'Header', 'header', ppr=bar + plain) + _style('paragraph', 'Footer', 'footer', ppr=bar + plain)
        + _style('paragraph', 'Caption', 'caption', nxt='Normal', ppr='<w:spacing w:after="200" w:line="240" w:lineRule="auto"/>',
                 rpr='<w:i/><w:iCs/><w:color w:val="44546A"/><w:sz w:val="18"/><w:szCs w:val="18"/>')
        + _style('paragraph', 'Quote', 'Quote', nxt='Normal', ppr='<w:spacing w:before="200"/><w:ind w:left="864" w:right="864"/><w:jc w:val="center"/>',
                 rpr='<w:i/><w:iCs/><w:color w:val="404040"/>')
        + _style('paragraph', 'FootnoteText', 'footnote text', ppr=plain, rpr='<w:sz w:val="20"/><w:szCs w:val="20"/>')
        + _style('character', 'FootnoteReference', 'footnote reference', based='DefaultParagraphFont', rpr='<w:vertAlign w:val="superscript"/>')
        + _style('character', 'Hyperlink', 'Hyperlink', based='DefaultParagraphFont', rpr='<w:color w:val="0563C1"/><w:u w:val="single"/>')
        + _style('paragraph', 'TOCHeading', 'TOC Heading', based='Heading1', nxt='Normal', ppr='<w:numPr><w:numId w:val="0"/></w:numPr><w:outlineLvl w:val="9"/>')
        + toc(1) + toc(2) + toc(3)
        + _style('table', 'TableGrid', 'Table Grid', based='TableNormal', ppr=plain, extra=f'<w:tblPr><w:tblBorders>{GRID}</w:tblBorders></w:tblPr>')
        + _banded('GridTable4-Accent1', 'Grid Table 4 Accent 1', '4472C4', 'D9E2F3', '8EAADB')
        + more
    )
    return f'{HEAD}<w:styles {NS}>{s}</w:styles>'


def theme(major='Calibri Light', minor='Calibri', arabic_major='Times New Roman', arabic_minor='Arial'):
    colors = dict(dk2='44546A', lt2='E7E6E6', accent1='4472C4', accent2='ED7D31', accent3='A5A5A5', accent4='FFC000',
                  accent5='5B9BD5', accent6='70AD47', hlink='0563C1', folHlink='954F72')
    scheme = '<a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1>'
    scheme += ''.join(f'<a:{k}><a:srgbClr val="{v}"/></a:{k}>' for k, v in colors.items())
    font = lambda tag, latin, arabic: (f'<a:{tag}><a:latin typeface="{latin}"/><a:ea typeface=""/><a:cs typeface=""/>'
                                       f'<a:font script="Arab" typeface="{arabic}"/></a:{tag}>')
    fill = '<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>' * 3
    line = '<a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln>' * 3
    effect = '<a:effectStyle><a:effectLst/></a:effectStyle>' * 3
    return (
        f'{HEAD}<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office Theme"><a:themeElements>'
        f'<a:clrScheme name="Office">{scheme}</a:clrScheme><a:fontScheme name="Office">{font("majorFont", major, arabic_major)}'
        f'{font("minorFont", minor, arabic_minor)}</a:fontScheme><a:fmtScheme name="Office"><a:fillStyleLst>{fill}</a:fillStyleLst>'
        f'<a:lnStyleLst>{line}</a:lnStyleLst><a:effectStyleLst>{effect}</a:effectStyleLst><a:bgFillStyleLst>{fill}</a:bgFillStyleLst>'
        '</a:fmtScheme></a:themeElements></a:theme>'
    )


def settings(mode=15, notes=False, more=''):
    compat = ''.join(f'<w:compatSetting w:name="{n}" w:uri="http://schemas.microsoft.com/office/word" w:val="{v}"/>' for n, v in (
        ('compatibilityMode', mode), ('overrideTableStyleFontSizeAndJustification', 1), ('enableOpenTypeFeatures', 1),
        ('doNotFlipMirrorIndents', 1), ('differentiateMultirowTableHeaders', 1), ('useWord2013TrackBottomHyphenation', 0)))
    note = '<w:footnotePr><w:footnote w:id="-1"/><w:footnote w:id="0"/></w:footnotePr>' if notes else ''
    return (f'{HEAD}<w:settings {NS}><w:zoom w:percent="100"/>{more}<w:defaultTabStop w:val="720"/>'
            f'<w:characterSpacingControl w:val="doNotCompress"/>{note}<w:compat>{compat}</w:compat>'
            '<w:themeFontLang w:val="en-US" w:bidi="ar-SA"/><w:decimalSymbol w:val="."/><w:listSeparator w:val=","/></w:settings>')


# ---- the package ----------------------------------------------------------------------------------------------------

class Package:
    """Collects the parts a document names; `save` writes the .docx, byte for byte the same every time."""

    def __init__(self, **look):
        self.look = look
        self.parts, self.rels, self.types, self.notes = {}, [], [], []

    def _relate(self, kind, target):
        self.rels.append((f'rId{len(self.rels) + 1}', kind, target))
        return self.rels[-1][0]

    def add_picture(self, width, height, color):
        name = f'media/image{sum("media" in k for k in self.parts) + 1}.png'
        self.parts[f'word/{name}'] = png(width, height, color)
        return self._relate('image', name)

    def band(self, kind, content, when='default'):
        """A header or footer; returns its reference for `section(refs=...)`."""
        name = f'{kind}{sum(kind in k for k in self.parts) + 1}.xml'
        tag = 'hdr' if kind == 'header' else 'ftr'
        self.parts[f'word/{name}'] = f'{HEAD}<w:{tag} {NS}>{content}</w:{tag}>'
        self.types.append((f'/word/{name}', kind + '+xml'))
        return f'<w:{kind}Reference w:type="{when}" r:id="{self._relate(kind, name)}"/>'

    def embed(self, name, face):
        """The font `name` travels in the document; `face`: the bytes of its file."""
        guid = 'A1B2C3D4-0001-4000-8000-00000000ABCD'
        key = bytes.fromhex(guid.replace('-', ''))[::-1]
        self.parts['word/fonts/font1.odttf'] = bytes(b ^ key[i % 16] for i, b in enumerate(face[:32])) + face[32:]
        self.types.append(('/word/fonts/font1.odttf', 'application/vnd.openxmlformats-officedocument.obfuscatedFont'))
        self.parts['word/_rels/fontTable.xml.rels'] = (
            f'{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            f'<Relationship Id="rId1" Type="{REL}/font" Target="fonts/font1.odttf"/></Relationships>')
        self.parts['word/fontTable.xml'] = (
            f'{HEAD}<w:fonts {NS}><w:font w:name="{name}"><w:charset w:val="B2"/><w:family w:val="auto"/><w:pitch w:val="variable"/>'
            f'<w:embedRegular r:id="rId1" w:fontKey="{{{guid}}}"/></w:font></w:fonts>')
        self.types.append(('/word/fontTable.xml', 'fontTable+xml'))
        self._relate('fontTable', 'fontTable.xml')

    def note(self, *runs):
        """A footnote; returns its reference mark."""
        self.notes.append(p('<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteRef/></w:r>', r(' '), *runs, style='FootnoteText'))
        return note_ref(len(self.notes))

    def save(self, path, body, last_section, lists=None, mode=15, settings_more='', fonts=None):
        add = lambda name, kind, target, xml: (self.parts.__setitem__(f'word/{name}', xml), self._relate(kind, name),
                                               self.types.append((f'/word/{name}', target)))
        add('styles.xml', 'styles', 'styles+xml', styles(**self.look))
        add('settings.xml', 'settings', 'settings+xml', settings(mode, bool(self.notes), settings_more))
        self.parts['word/theme/theme1.xml'] = theme(**(fonts or {}))
        self._relate('theme', 'theme/theme1.xml')
        if lists:
            add('numbering.xml', 'numbering', 'numbering+xml', numbering(*lists))
        if self.notes:
            rule = lambda i, kind: (f'<w:footnote w:type="{kind}" w:id="{i}"><w:p><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/>'
                                    f'</w:pPr><w:r><w:{kind}/></w:r></w:p></w:footnote>')
            notes = ''.join(f'<w:footnote w:id="{i + 1}">{n}</w:footnote>' for i, n in enumerate(self.notes))
            add('footnotes.xml', 'footnotes', 'footnotes+xml',
                f'{HEAD}<w:footnotes {NS}>{rule(-1, "separator")}{rule(0, "continuationSeparator")}{notes}</w:footnotes>')
        types = (
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>'
            f'<Override PartName="/word/document.xml" ContentType="{WML}document.main+xml"/>'
            '<Override PartName="/word/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>'
            + ''.join(f'<Override PartName="{n}" ContentType="{t if "/" in t else WML + t}"/>' for n, t in self.types)
        )
        rel = lambda i, kind, target: f'<Relationship Id="{i}" Type="{REL}/{kind}" Target="{target}"/>'
        wrap = lambda inner: f'{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{inner}</Relationships>'
        files = {
            '[Content_Types].xml': f'{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">{types}</Types>',
            '_rels/.rels': wrap(rel('rId1', 'officeDocument', 'word/document.xml')),
            'word/document.xml': f'{HEAD}<w:document {NS}><w:body>{body}{last_section}</w:body></w:document>',
            'word/_rels/document.xml.rels': wrap(''.join(rel(*x) for x in self.rels)),
            **self.parts,
        }
        # A picture in a header or footer is named by that part's own list.
        for name in [n for n in files if n.startswith(('word/header', 'word/footer'))]:
            if 'r:embed' in files[name]:
                files[f'word/_rels/{name[5:]}.rels'] = wrap(''.join(rel(*x) for x in self.rels if x[1] == 'image'))
        with zipfile.ZipFile(path, 'w', zipfile.ZIP_DEFLATED) as out:
            for name, data in files.items():
                info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
                info.compress_type = zipfile.ZIP_DEFLATED
                out.writestr(info, data)
