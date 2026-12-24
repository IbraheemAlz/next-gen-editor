import { inflateSync } from 'node:zlib';

/* Issue #680 — a PDF text-layer reader for e2e specs, written from the
 * spec (ISO 32000-1), independent of the Rust exporter and its own test
 * decoder: it resolves each page's `/Font` resources to their `/ToUnicode`
 * CMaps by object reference (no naming convention assumed), decodes every
 * `Tj` through the CMap of the font its `Tf` selected, and lets a marked-
 * content sequence's `/ActualText` (§14.9.4) replace the glyphs it encloses
 * — what a viewer's copy / search sees.
 *
 * Scope: an UNTAGGED export (classic cross-reference table, every object a
 * plain `N 0 obj` — a tagged PDF/UA file packs its dictionaries into an
 * object stream this reader does not open). */

interface PdfObject {
    dict: string;
    stream?: Buffer;
}

/** Every `N 0 obj … endobj` of `pdf`, with its (inflated) stream. */
function objects(pdf: Buffer): Map<number, PdfObject> {
    const out = new Map<number, PdfObject>();
    const text = pdf.toString('latin1');
    const head = /(\d+) 0 obj\n/g;
    let m: RegExpExecArray | null;
    while ((m = head.exec(text))) {
        const start = m.index + m[0].length;
        const end = text.indexOf('endobj', start);
        const body = text.slice(start, end);
        const streamAt = body.indexOf('\nstream\n');
        if (streamAt < 0) {
            out.set(Number(m[1]), { dict: body });
        } else {
            const dict = body.slice(0, streamAt);
            const length = Number(/\/Length (\d+)/.exec(dict)?.[1] ?? '0');
            const from = start + streamAt + '\nstream\n'.length;
            let data = pdf.subarray(from, from + length);
            if (/\/Filter \/FlateDecode/.test(dict)) data = inflateSync(data);
            out.set(Number(m[1]), { dict, stream: data });
        }
        head.lastIndex = end;
    }
    return out;
}

/** A `/ToUnicode` CMap's `bfchar` pairs: code → text. */
function parseCmap(cmap: string): Map<number, string> {
    const map = new Map<number, string>();
    for (const section of cmap.matchAll(/beginbfchar([\s\S]*?)endbfchar/g)) {
        for (const pair of section[1]!.matchAll(/<([0-9A-Fa-f]+)>\s*<([0-9A-Fa-f]*)>/g)) {
            const hex = pair[2]!;
            const units: number[] = [];
            for (let i = 0; i + 4 <= hex.length; i += 4) units.push(parseInt(hex.slice(i, i + 4), 16));
            map.set(parseInt(pair[1]!, 16), String.fromCharCode(...units));
        }
    }
    return map;
}

type Tok =
    | { kind: 'str'; bytes: number[] }
    | { kind: 'name'; value: string }
    | { kind: 'dict-open' }
    | { kind: 'dict-close' }
    | { kind: 'word'; value: string };

const DELIMS = '()<>[]{}/%';
const isSpace = (c: number): boolean => c === 0 || c === 9 || c === 10 || c === 12 || c === 13 || c === 32;

function tokens(s: Buffer): Tok[] {
    const out: Tok[] = [];
    let i = 0;
    const word = (): string => {
        const start = i;
        while (i < s.length && !isSpace(s[i]!) && !DELIMS.includes(String.fromCharCode(s[i]!))) i++;
        return s.subarray(start, i).toString('latin1');
    };
    while (i < s.length) {
        const c = s[i]!;
        if (isSpace(c)) {
            i++;
        } else if (c === 0x25 /* % */) {
            while (i < s.length && s[i] !== 10 && s[i] !== 13) i++;
        } else if (c === 0x28 /* ( */) {
            const bytes: number[] = [];
            let depth = 0;
            i++;
            while (i < s.length) {
                const b = s[i]!;
                if (b === 0x29 && depth === 0) {
                    i++;
                    break;
                }
                if (b === 0x5c /* \ */) {
                    const n = s[++i]!;
                    const esc: Record<number, number> = { 110: 10, 114: 13, 116: 9, 98: 8, 102: 12 };
                    if (n in esc) {
                        bytes.push(esc[n]!);
                        i++;
                    } else if (n >= 0x30 && n <= 0x37) {
                        let v = 0;
                        for (let k = 0; k < 3 && s[i]! >= 0x30 && s[i]! <= 0x37; k++) v = v * 8 + (s[i++]! - 0x30);
                        bytes.push(v & 0xff);
                    } else {
                        bytes.push(n);
                        i++;
                    }
                    continue;
                }
                if (b === 0x28) depth++;
                if (b === 0x29) depth--;
                bytes.push(b);
                i++;
            }
            out.push({ kind: 'str', bytes });
        } else if (c === 0x3c && s[i + 1] === 0x3c) {
            out.push({ kind: 'dict-open' });
            i += 2;
        } else if (c === 0x3e && s[i + 1] === 0x3e) {
            out.push({ kind: 'dict-close' });
            i += 2;
        } else if (c === 0x3c) {
            const end = s.indexOf(0x3e, i);
            const hex = s.subarray(i + 1, end).toString('latin1').replace(/\s/g, '');
            const bytes: number[] = [];
            for (let k = 0; k < hex.length; k += 2) bytes.push(parseInt(hex.slice(k, k + 2).padEnd(2, '0'), 16));
            out.push({ kind: 'str', bytes });
            i = end + 1;
        } else if (c === 0x2f /* / */) {
            i++;
            out.push({ kind: 'name', value: word() });
        } else if (DELIMS.includes(String.fromCharCode(c))) {
            out.push({ kind: 'word', value: String.fromCharCode(c) });
            i++;
        } else {
            out.push({ kind: 'word', value: word() });
        }
    }
    return out;
}

/** A PDF text string (§7.9.2.2): UTF-16BE behind a BOM, else PDFDocEncoding. */
function textString(bytes: number[]): string {
    if (bytes[0] === 0xfe && bytes[1] === 0xff) {
        const units: number[] = [];
        for (let k = 2; k + 1 < bytes.length; k += 2) units.push((bytes[k]! << 8) | bytes[k + 1]!);
        return String.fromCharCode(...units);
    }
    return String.fromCharCode(...bytes);
}

/** One text object: what it shows, and how high it stands (points from the
 *  foot of the page). */
interface Line {
    y: number;
    pieces: string[];
}

/** The text one content stream shows, in content order: a `Tj`'s decoded
 *  codes, or an `/ActualText` replacing what it encloses; `'\n'` at each
 *  text object's end. Content order is VISUAL: an RTL line's pieces read
 *  right to left. */
function linesOf(content: Buffer, fonts: Map<string, Map<number, string>>): Line[] {
    const lines: Line[] = [];
    let out: string[] = [];
    let y: number | undefined;
    let operands: (Tok | { kind: 'dict'; actual?: string })[] = [];
    const marked: boolean[] = [];
    let font: Map<number, string> | undefined;
    let dict: { depth: number; key?: string; actual?: string } | undefined;
    for (const tok of tokens(content)) {
        if (dict) {
            if (tok.kind === 'dict-open') dict.depth++;
            else if (tok.kind === 'dict-close') {
                if (--dict.depth === 0) {
                    operands.push({ kind: 'dict', ...(dict.actual === undefined ? {} : { actual: dict.actual }) });
                    dict = undefined;
                }
            } else if (dict.depth === 1 && tok.kind === 'name') dict.key = tok.value;
            else if (dict.depth === 1 && tok.kind === 'str' && dict.key === 'ActualText') dict.actual = textString(tok.bytes);
            continue;
        }
        if (tok.kind === 'dict-open') {
            dict = { depth: 1 };
            continue;
        }
        if (tok.kind !== 'word' || /^[-+.\d]/.test(tok.value) || tok.value === '[' || tok.value === ']') {
            operands.push(tok);
            continue;
        }
        const replaced = marked.includes(true);
        switch (tok.value) {
            case 'Tf': {
                const name = operands.find((o) => o.kind === 'name') as { value: string } | undefined;
                font = name ? fonts.get(name.value) : undefined;
                break;
            }
            case 'Tj': {
                const str = operands.at(-1);
                if (!replaced && str?.kind === 'str') {
                    let piece = '';
                    for (let k = 0; k + 1 < str.bytes.length; k += 2) {
                        piece += font?.get((str.bytes[k]! << 8) | str.bytes[k + 1]!) ?? '\uFFFD';
                    }
                    out.push(piece);
                }
                break;
            }
            case 'BMC':
                marked.push(false);
                break;
            case 'BDC': {
                const props = operands.at(-1);
                const actual = !replaced && props?.kind === 'dict' ? props.actual : undefined;
                marked.push(actual !== undefined);
                if (actual !== undefined) out.push(actual);
                break;
            }
            case 'EMC':
                marked.pop();
                break;
            case 'Tm': {
                const up = operands.at(-1);
                if (up?.kind === 'word') y ??= Number(up.value);
                break;
            }
            case 'ET':
                lines.push({ y: y ?? 0, pieces: [...out, '\n'] });
                out = [];
                y = undefined;
                break;
        }
        operands = [];
    }
    if (out.length > 0) lines.push({ y: y ?? 0, pieces: out });
    return lines;
}

/** Issue #1009 — a page is painted header, footer, body: what it holds lies
 *  over what the bands hold. A reader takes it from top to bottom, so the
 *  footer goes behind the body: the lines at the foot of the page that come
 *  before anything painted higher up, far below the header. */
function footerLast(lines: Line[], pageHeight: number): Line[] {
    const low = (l: Line): boolean => l.y < pageHeight / 6;
    const from = lines.findIndex(
        (l, i) => low(l) && (i === 0 || lines[i - 1]!.y - l.y > pageHeight / 3),
    );
    if (from < 0) return lines;
    let to = from + 1;
    while (to < lines.length && low(lines[to]!)) to++;
    return [...lines.slice(0, from), ...lines.slice(to), ...lines.slice(from, to)];
}

/** The text a reader extracts from each page of an untagged export, as
 *  pieces from top to bottom, a line's in visual order — see {@link linesOf}
 *  and {@link footerLast}. */
export function pdfPagePieces(pdf: Buffer): string[][] {
    const objs = objects(pdf);
    const ref = (dict: string, key: string): number | undefined => {
        const m = new RegExp(`/${key} (\\d+) 0 R`).exec(dict);
        return m ? Number(m[1]) : undefined;
    };
    const pages = [...objs.values()].filter((o) => /\/Type \/Page\b/.test(o.dict));
    return pages.map((page) => {
        const fonts = new Map<string, Map<number, string>>();
        const fontDict = /\/Font <<([\s\S]*?)>>/.exec(page.dict)?.[1] ?? '';
        for (const m of fontDict.matchAll(/\/(\S+) (\d+) 0 R/g)) {
            const type0 = objs.get(Number(m[2]))?.dict ?? '';
            const cmapRef = ref(type0, 'ToUnicode');
            const cmap = cmapRef === undefined ? undefined : objs.get(cmapRef)?.stream;
            fonts.set(m[1]!, cmap ? parseCmap(cmap.toString('latin1')) : new Map());
        }
        const contentRef = ref(page.dict, 'Contents');
        const content = contentRef === undefined ? undefined : objs.get(contentRef)?.stream;
        const height = Number(/\/MediaBox \[\S+ \S+ \S+ (\S+?)\]/.exec(page.dict)?.[1] ?? 842);
        return content ? footerLast(linesOf(content, fonts), height).flatMap((l) => l.pieces) : [];
    });
}
