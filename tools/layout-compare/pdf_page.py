"""Reads what stands where on the pages of a PDF: words with their baseline, font and size, lines, fills and pictures.

Written from ISO 32000-1 with the standard library alone, for the two writers compared here (Word and ours): classic
objects and object streams, Flate, simple fonts and Type0 fonts with Identity-H, form XObjects. Points from the top left
corner of the page. A PDF is data: nothing in it is run, sizes and nesting are bounded.
"""
import re
import zlib
from dataclasses import dataclass, field

WHITE, STOP = b'\0\t\n\f\r ', b'()<>[]{}/%'
MAX_STREAM = 64 << 20


class Name(str):
    pass


class Ref(int):
    pass


class Op(str):
    pass


class Reader:
    """Objects and operators out of bytes."""

    def __init__(self, data, at=0):
        self.data, self.at = data, at

    def skip(self):
        d, n = self.data, len(self.data)
        while self.at < n:
            c = d[self.at]
            if c in WHITE:
                self.at += 1
            elif c == 0x25:
                while self.at < n and d[self.at] not in b'\r\n':
                    self.at += 1
            else:
                return True
        return False

    def next(self, depth=0):
        """The next object, or None at the end."""
        if not self.skip() or depth > 60:
            return None
        d, c = self.data, self.data[self.at:self.at + 1]
        if c == b'/':
            m = re.compile(rb'/([^\0\t\n\f\r ()<>\[\]{}/%]*)').match(d, self.at)
            self.at = m.end()
            return Name(re.sub(rb'#([0-9A-Fa-f]{2})', lambda h: bytes([int(h[1], 16)]), m[1]).decode('latin1'))
        if c == b'(':
            return self._string()
        if d[self.at:self.at + 2] == b'<<':
            self.at += 2
            out = {}
            while self.skip() and d[self.at:self.at + 2] != b'>>':
                key = self.next(depth + 1)
                out[key] = self.next(depth + 1)
            self.at += 2
            return out
        if c == b'<':
            end = d.index(b'>', self.at)
            text = re.sub(rb'\s', b'', d[self.at + 1:end])
            self.at = end + 1
            return bytes.fromhex((text + b'0' * (len(text) % 2)).decode('latin1'))
        if c == b'[':
            self.at += 1
            out = []
            while self.skip() and d[self.at:self.at + 1] != b']':
                out.append(self.next(depth + 1))
            self.at += 1
            return out
        if c in (b'{', b'}', b')', b']', b'>'):
            self.at += 1
            return Op(c.decode())
        m = re.compile(rb'[^\0\t\n\f\r ()<>\[\]{}/%]+').match(d, self.at)
        word = m[0]
        reference = re.compile(rb'(\d+)\s+\d+\s+R(?![A-Za-z0-9])').match(d, self.at)
        if reference:
            self.at = reference.end()
            return Ref(reference[1])
        self.at = m.end()
        try:
            return float(word) if b'.' in word else int(word)
        except ValueError:
            return {b'true': True, b'false': False, b'null': None}.get(word, Op(word.decode('latin1')))

    def _string(self):
        d, out, open_, at = self.data, bytearray(), 1, self.at + 1
        while at < len(d):
            c = d[at]
            if c == 0x5C:
                e = d[at + 1]
                octal = re.compile(rb'[0-7]{1,3}').match(d, at + 1)
                if octal:
                    out.append(int(octal[0], 8) & 255)
                    at = octal.end()
                    continue
                if e not in b'\r\n':
                    out.append({0x6E: 10, 0x72: 13, 0x74: 9, 0x62: 8, 0x66: 12}.get(e, e))
                at += 2
                continue
            open_ += (c == 0x28) - (c == 0x29)
            at += 1
            if not open_:
                break
            out.append(c)
        self.at = at
        return bytes(out)


@dataclass
class Glyphs:
    """A piece of text shown in one go."""
    text: str
    x0: float
    x1: float
    y: float
    size: float
    font: str


@dataclass
class Page:
    width: float
    height: float
    pieces: list = field(default_factory=list)
    lines: list = field(default_factory=list)  # (x0, y0, x1, y1, thickness)
    fills: list = field(default_factory=list)  # (x0, y0, x1, y1)
    pictures: list = field(default_factory=list)  # (x0, y0, x1, y1)


def times(a, b):
    return (a[0] * b[0] + a[1] * b[2], a[0] * b[1] + a[1] * b[3], a[2] * b[0] + a[3] * b[2], a[2] * b[1] + a[3] * b[3],
            a[4] * b[0] + a[5] * b[2] + b[4], a[4] * b[1] + a[5] * b[3] + b[5])


class Pdf:
    def __init__(self, path):
        self.data = open(path, 'rb').read()
        self.objects, self.fonts = {}, {}
        packed = []
        for m in re.finditer(rb'(?<![0-9])(\d+)\s+(\d+)\s+obj\b', self.data):
            value = Reader(self.data, m.end())
            head = value.next()
            value.skip()
            self.objects[int(m[1])] = (head, value.at if self.data[value.at:value.at + 6] == b'stream' else None)
            if isinstance(head, dict) and head.get('Type') == 'ObjStm':
                packed.append(int(m[1]))
        for number in packed:
            head, _ = self.objects[number]
            data = self.stream(number)
            table = Reader(data)
            pairs = [(table.next(), table.next()) for _ in range(min(self.get(head['N']), 100000))]
            for n, at in pairs:
                self.objects.setdefault(n, (Reader(data, self.get(head['First']) + at).next(), None))
        self.pages = [self._page(p) for p in self._leaves()]

    def get(self, value, depth=0):
        while isinstance(value, Ref) and depth < 20:
            value, depth = self.objects.get(int(value), (None, None))[0], depth + 1
        return value

    def stream(self, number):
        head, at = self.objects[int(number)]
        at += 6
        at += 2 if self.data[at:at + 2] == b'\r\n' else 1
        length = self.get(head.get('Length', 0))
        data = self.data[at:at + length]
        filters = self.get(head.get('Filter', []))
        for f in filters if isinstance(filters, list) else [filters]:
            if f == 'FlateDecode':
                data = zlib.decompressobj().decompress(data, MAX_STREAM)
            else:
                return b''
        return data

    def _leaves(self):
        root = next(o for o, _ in self.objects.values() if isinstance(o, dict) and o.get('Type') == 'Catalog')
        out = []

        def walk(node, inherited, depth):
            node = {**inherited, **(self.get(node) or {})}
            if node.get('Type') == 'Pages' and depth < 40:
                for kid in self.get(node.get('Kids', [])):
                    walk(kid, {k: node[k] for k in ('MediaBox', 'Resources') if k in node}, depth + 1)
            else:
                out.append(node)
        walk(root['Pages'], {}, 0)
        return out

    def _font(self, ref):
        key = int(ref) if isinstance(ref, Ref) else id(ref)
        if key in self.fonts:
            return self.fonts[key]
        f = self.get(ref)
        name = re.sub(r'^[A-Z]{6}\+', '', str(self.get(f.get('BaseFont', '?'))))
        names, widths, wide = {}, {}, f.get('Subtype') == 'Type0'
        if isinstance(f.get('ToUnicode'), Ref):
            names = _cmap(self.stream(f['ToUnicode']))
        if wide:
            d = self.get(self.get(f['DescendantFonts'])[0])
            default, w, k = self.get(d.get('DW', 1000)), self.get(d.get('W', [])), 0
            while k < len(w):
                if isinstance(self.get(w[k + 1]), list):
                    for n, x in enumerate(self.get(w[k + 1])):
                        widths[w[k] + n] = self.get(x)
                    k += 2
                else:
                    for n in range(w[k], min(w[k + 1], w[k] + 65536) + 1):
                        widths[n] = w[k + 2]
                    k += 3
        else:
            default, first = 0, self.get(f.get('FirstChar', 0))
            for n, x in enumerate(self.get(f.get('Widths', []))):
                widths[first + n] = self.get(x)
            for n in range(32, 256):
                names.setdefault(n, bytes([n]).decode('cp1252', 'replace'))
        self.fonts[key] = (name, wide, names, widths, default)
        return self.fonts[key]

    def _page(self, node):
        box = [float(self.get(v)) for v in self.get(node['MediaBox'])]
        page = Page(box[2] - box[0], box[3] - box[1])
        contents = self.get(node.get('Contents', []))
        parts = contents if isinstance(contents, list) else [node['Contents']]
        data = b'\n'.join(self.stream(c) for c in parts if isinstance(c, Ref))
        self._run(page, data, self.get(node.get('Resources', {})), (1, 0, 0, 1, -box[0], -box[1]), 0)
        return page

    def _run(self, page, data, resources, ctm, depth):
        reader, stack, args, path = Reader(data), [], [], []
        state = dict(ctm=ctm, font=None, size=0, tc=0, tw=0, tz=1, tl=0, ts=0, lw=1)
        tm = tlm = (1, 0, 0, 1, 0, 0)
        at = pen = None
        fonts, forms = self.get(resources.get('Font', {})) or {}, self.get(resources.get('XObject', {})) or {}
        spoken = []  # /ActualText of the marked content around the text

        def flip(x, y):
            m = state['ctm']
            return x * m[0] + y * m[2] + m[4], page.height - (x * m[1] + y * m[3] + m[5])

        def show(text):
            nonlocal tm
            if not state['font']:
                return
            name, wide, names, widths, default = state['font']
            codes = [text[i] << 8 | text[i + 1] for i in range(0, len(text) - 1, 2)] if wide else list(text)
            for code in codes:
                m = times(tm, state['ctm'])
                advance = widths.get(code, default) / 1000 * state['size'] + state['tc'] + (state['tw'] if code == 32 and not wide else 0)
                advance *= state['tz']
                x0, y = m[4] + state['ts'] * m[2], page.height - (m[5] + state['ts'] * m[3])
                word = names.get(code, '\ufffd')
                if spoken and spoken[-1] is not None:
                    word, spoken[-1] = spoken[-1], ''
                page.pieces.append(Glyphs(word, x0, x0 + advance * m[0], y, abs(state['size'] * m[3]), name))
                tm = times((1, 0, 0, 1, advance, 0), tm)

        while True:
            token = reader.next()
            if token is None and not reader.skip():
                break
            if not isinstance(token, Op):
                args.append(token)
                if len(args) > 400:
                    args = args[-200:]
                continue
            op = str(token)
            if op == 'q':
                stack.append(dict(state))
            elif op == 'Q' and stack:
                state = stack.pop()
            elif op == 'cm':
                state['ctm'] = times(tuple(args[-6:]), state['ctm'])
            elif op == 'BT':
                tm = tlm = (1, 0, 0, 1, 0, 0)
            elif op == 'Tf':
                state['font'], state['size'] = self._font(fonts[args[-2]]), args[-1]
            elif op in ('Tc', 'Tw', 'TL', 'Ts'):
                state[op.lower()] = args[-1]
            elif op == 'Tz':
                state['tz'] = args[-1] / 100
            elif op in ('Td', 'TD'):
                if op == 'TD':
                    state['tl'] = -args[-1]
                tm = tlm = times((1, 0, 0, 1, args[-2], args[-1]), tlm)
            elif op == 'Tm':
                tm = tlm = tuple(args[-6:])
            elif op == 'T*':
                tm = tlm = times((1, 0, 0, 1, 0, -state['tl']), tlm)
            elif op == 'Tj':
                show(args[-1])
            elif op == 'TJ':
                for part in args[-1]:
                    if isinstance(part, bytes):
                        show(part)
                    else:
                        tm = times((1, 0, 0, 1, -part / 1000 * state['size'] * state['tz'], 0), tm)
            elif op in ('BDC', 'BMC'):
                inner = self.get(args[-1]) if op == 'BDC' and args else None
                if isinstance(inner, Name):
                    inner = self.get((self.get(resources.get('Properties', {})) or {}).get(inner))
                said = inner.get('ActualText') if isinstance(inner, dict) else None
                spoken.append(None if said is None else said[2:].decode('utf-16-be', 'replace') if said[:2] == b'\xfe\xff' else said.decode('latin1'))
            elif op == 'EMC' and spoken:
                spoken.pop()
            elif op == 'w':
                state['lw'] = args[-1]
            elif op == 'm':
                at = pen = tuple(args[-2:])
            elif op == 'l' and pen:
                path.append(('l', pen, tuple(args[-2:])))
                pen = tuple(args[-2:])
            elif op in ('c', 'v', 'y'):
                path.append(('c', pen, tuple(args[-2:])))
                pen = tuple(args[-2:])
            elif op == 'h' and at:
                path.append(('l', pen, at))
                pen = at
            elif op == 're':
                x, y, w, h = args[-4:]
                path.append(('re', (x, y), (x + w, y + h)))
            elif op in ('S', 's', 'f', 'F', 'f*', 'B', 'B*', 'b', 'b*', 'n'):
                self._paint(page, path, op, flip, state)
                path = []
            elif op == 'Do' and depth < 8:
                ref = forms.get(args[-1])
                form = self.get(ref) or {}
                if form.get('Subtype') == 'Image':
                    (x0, y0), (x1, y1) = flip(0, 1), flip(1, 0)
                    page.pictures.append((min(x0, x1), min(y0, y1), max(x0, x1), max(y0, y1)))
                elif form.get('Subtype') == 'Form':
                    matrix = tuple(self.get(form.get('Matrix', [1, 0, 0, 1, 0, 0])))
                    self._run(page, self.stream(ref), self.get(form.get('Resources', resources)), times(matrix, state['ctm']), depth + 1)
            elif op == 'BI':
                end = re.compile(rb'\sEI(?=\s)').search(reader.data, reader.at)
                reader.at = end.end() if end else len(reader.data)
            args = []

    def _paint(self, page, path, op, flip, state):
        if op == 'n':
            return
        scale = abs(state['ctm'][0]) or abs(state['ctm'][1])
        corners = [(kind, flip(*a), flip(*b)) for kind, a, b in path]
        if op in ('S', 's', 'B', 'B*', 'b', 'b*'):
            for kind, a, b in corners:
                if kind == 'l':
                    page.lines.append((min(a[0], b[0]), min(a[1], b[1]), max(a[0], b[0]), max(a[1], b[1]), state['lw'] * scale))
            if op in ('S', 's'):
                return
        boxes = [(min(a[0], b[0]), min(a[1], b[1]), max(a[0], b[0]), max(a[1], b[1])) for kind, a, b in corners if kind == 're']
        loose = [c for c in corners if c[0] != 're']
        if loose:
            xs, ys = [c[k][0] for c in loose for k in (1, 2)], [c[k][1] for c in loose for k in (1, 2)]
            boxes.append((min(xs), min(ys), max(xs), max(ys)))
        for x0, y0, x1, y1 in boxes:
            w, h = x1 - x0, y1 - y0
            if h <= 3.2 and w > h:
                page.lines.append((x0, (y0 + y1) / 2, x1, (y0 + y1) / 2, h))
            elif w <= 3.2 and h > w:
                page.lines.append(((x0 + x1) / 2, y0, (x0 + x1) / 2, y1, w))
            else:
                page.fills.append((x0, y0, x1, y1))


def _cmap(data):
    text = lambda raw: raw.decode('utf-16-be', 'replace')
    out, reader, args = {}, Reader(data), []
    while True:
        token = reader.next()
        if token is None and not reader.skip():
            return out
        if token == 'endbfchar':
            for k in range(0, len(args) - 1, 2):
                out[int.from_bytes(args[k], 'big')] = text(args[k + 1])
        elif token == 'endbfrange':
            for k in range(0, len(args) - 2, 3):
                lo, hi = int.from_bytes(args[k], 'big'), int.from_bytes(args[k + 1], 'big')
                for n in range(min(hi - lo, 65535) + 1):
                    if isinstance(args[k + 2], list):
                        out[lo + n] = text(args[k + 2][n]) if n < len(args[k + 2]) else '\ufffd'
                    else:
                        base = args[k + 2]
                        out[lo + n] = text(base[:-2] + (int.from_bytes(base[-2:], 'big') + n & 0xFFFF).to_bytes(2, 'big'))
        if isinstance(token, Op):
            args = []
        else:
            args.append(token)
