import type { Page } from '@playwright/test';
import { settle } from './editor';
import { readZipEntry } from './docx';

/* List read-backs shared by the list specs. `packageMarkers` counts the
 * lists of a saved package the way WORD does, from the package alone: it
 * shares no code with the engine, so a spec that compares the two says what
 * the person who opens the file in Word will see.
 *
 * Word's rule (ECMA-376 §17.9, measured on Word's own page rendering,
 * issue #803):
 *   - one counter per level of an ABSTRACT definition, shared by every
 *     `<w:num>` over it;
 *   - a num's `<w:startOverride>` restarts its level once, at the first
 *     paragraph the num puts on a level it overrides;
 *   - a paragraph makes the deeper levels start again, unless their
 *     `<w:lvlRestart>` says 0, or names a level above the paragraph's;
 *   - a paragraph that names no list is in the one of its style, on the level
 *     that names that style (`<w:pStyle>`): numbered headings (issue #1224). */

export interface ListLine {
    text: string;
    /** `null` for a paragraph in no list. */
    marker: string | null;
}

interface Level {
    start: number;
    format: string;
    text: string;
    legal: boolean;
    restart: number | undefined;
    /** The style the level belongs to. */
    style: string | undefined;
}

type Levels = Map<number, Level>;

const attr = (xml: string, element: string, name = 'val'): string | undefined =>
    new RegExp(`<w:${element}(?:\\s[^>]*)?\\sw:${name}="([^"]*)"`).exec(xml)?.[1];

const num = (value: string | undefined): number | undefined =>
    value === undefined ? undefined : Number(value);

/** Every `<w:name …>…</w:name>` of `xml`, with its attributes' text. */
function elements(xml: string, name: string): string[] {
    return [...xml.matchAll(new RegExp(`<w:${name}(?=[\\s/>])[^>]*(?:/>|>[\\s\\S]*?</w:${name}>)`, 'g'))].map(
        (m) => m[0],
    );
}

function readLevels(xml: string): Levels {
    const levels: Levels = new Map();
    for (const lvl of elements(xml, 'lvl')) {
        const legal = /<w:isLgl(?:\s+w:val="([^"]*)")?\s*\/>/.exec(lvl);
        const format = attr(lvl, 'numFmt') ?? 'decimal';
        levels.set(Number(attr(lvl, 'lvl', 'ilvl')), {
            start: num(attr(lvl, 'start')) ?? 0,
            /* In an `mc:AlternateContent` the first one is Word's. */
            format: format === 'custom' ? (attr(lvl, 'numFmt', 'format') ?? '') : format,
            text: attr(lvl, 'lvlText') ?? '',
            legal: legal !== null && !['0', 'false', 'off'].includes(legal[1] ?? '1'),
            restart: num(attr(lvl, 'lvlRestart')),
            style: attr(lvl, 'pStyle'),
        });
    }
    return levels;
}

function roman(n: number): string {
    const digits: Array<[number, string]> = [
        [1000, 'm'], [900, 'cm'], [500, 'd'], [400, 'cd'], [100, 'c'], [90, 'xc'],
        [50, 'l'], [40, 'xl'], [10, 'x'], [9, 'ix'], [5, 'v'], [4, 'iv'], [1, 'i'],
    ];
    let out = '';
    for (const [value, digit] of digits) {
        while (n >= value) {
            out += digit;
            n -= value;
        }
    }
    return out;
}

function spell(n: number, format: string): string {
    switch (format) {
        case 'decimal':
            return String(n);
        case 'decimalZero':
            return String(n).padStart(2, '0');
        case 'lowerRoman':
            return roman(n);
        case 'upperRoman':
            return roman(n).toUpperCase();
        case 'lowerLetter':
        case 'upperLetter': {
            /* a … z, aa, bb … zz, aaa: the letter repeats. */
            if (n < 1) return '';
            const letter = String.fromCharCode(97 + ((n - 1) % 26));
            const letters = letter.repeat(Math.ceil(n / 26));
            return format === 'upperLetter' ? letters.toUpperCase() : letters;
        }
        case 'arabicAlpha':
        case 'arabicAbjad': {
            const letters =
                format === 'arabicAlpha'
                    ? 'أبتثجحخدذرزسشصضطظعغفقكلمنهوي'
                    : 'أبجدهوزحطيكلمنسعفصقرشتثخذضظغ';
            return n < 1 ? '' : letters[(n - 1) % 28]!.repeat(Math.ceil(n / 28));
        }
        /* A `w:format` of Arabic digits. */
        case '١, ٢, ٣, ...':
            return String(n).replace(/\d/g, (d) => String.fromCharCode(0x660 + Number(d)));
        case 'none':
            return '';
        default:
            throw new Error(`packageMarkers: number format ${format} is not one this reader knows`);
    }
}

/** The list the paragraphs of each style are in, `basedOn` followed. */
function listsOfStyles(xml: string): (style: string | undefined) => { numId?: string; ilvl?: number } {
    const styles = new Map(elements(xml, 'style').map((s) => [attr(s, 'style', 'styleId') ?? '', s]));
    const find = (id: string | undefined, name: string, depth = 0): string | undefined => {
        const own = id === undefined || depth > 20 ? undefined : styles.get(id);
        return own && (attr(own, name) ?? find(attr(own, 'basedOn'), name, depth + 1));
    };
    return (style) => {
        const numId = find(style, 'numId');
        const ilvl = num(find(style, 'ilvl'));
        return { ...(numId === undefined ? {} : { numId }), ...(ilvl === undefined ? {} : { ilvl }) };
    };
}

/** The markers Word shows for the body paragraphs of a saved package. */
export function packageMarkers(zip: Uint8Array): ListLine[] {
    /* What a tracked change says a paragraph WAS is no list it is in. */
    const recorded = /<w:pPrChange[\s\S]*?<\/w:pPrChange>/g;
    const body = readZipEntry(zip, 'word/document.xml').replace(recorded, '');
    const styles = readZipEntry(zip, 'word/styles.xml');
    const listed = `${body}${styles}`.includes('<w:numId ');
    const part = listed ? readZipEntry(zip, 'word/numbering.xml') : '';
    const ofStyle = listsOfStyles(styles);
    const abstracts = new Map<string, Levels>();
    for (const xml of elements(part, 'abstractNum')) {
        abstracts.set(attr(xml, 'abstractNum', 'abstractNumId') ?? '', readLevels(xml));
    }
    const nums = new Map<string, { abstract: string; starts: Map<number, number>; levels: Levels }>();
    for (const xml of elements(part, 'num')) {
        const starts = new Map<number, number>();
        const levels: Levels = new Map();
        for (const override of elements(xml, 'lvlOverride')) {
            const ilvl = Number(attr(override, 'lvlOverride', 'ilvl'));
            const start = num(attr(override, 'startOverride'));
            if (start !== undefined) starts.set(ilvl, start);
            for (const [level, own] of readLevels(override)) levels.set(level, own);
        }
        nums.set(attr(xml, 'num', 'numId') ?? '', {
            abstract: attr(xml, 'abstractNumId') ?? '',
            starts,
            levels,
        });
    }

    const counters = new Map<string, Array<number | undefined>>();
    const spent = new Set<string>();
    return elements(body, 'p').map((p) => {
        const text = [...p.matchAll(/<w:t(?: [^>]*)?>([^<]*)<\/w:t>/g)].map((t) => t[1]).join('');
        const style = attr(p, 'pStyle');
        const inherited = ofStyle(style);
        const numId = attr(p, 'numId') ?? inherited.numId;
        const list = numId === undefined ? undefined : nums.get(numId);
        const shared = list && abstracts.get(list.abstract);
        if (numId === undefined || !list || !shared) return { text, marker: null };
        const level = (i: number): Level | undefined => list.levels.get(i) ?? shared.get(i);
        const linked = [0, 1, 2, 3, 4, 5, 6, 7, 8].find(
            (i) => style !== undefined && level(i)?.style === style,
        );
        const ilvl = num(attr(p, 'ilvl')) ?? linked ?? inherited.ilvl ?? 0;
        /* A start inside an override's own <w:lvl> means nothing to Word. */
        const start = (i: number): number => list.starts.get(i) ?? shared.get(i)?.start ?? 0;

        const count = counters.get(list.abstract) ?? [];
        counters.set(list.abstract, count);
        for (let above = 0; above < ilvl; above++) count[above] ??= start(above);
        const restarts = list.starts.has(ilvl) && !spent.has(numId);
        if (restarts) spent.add(numId);
        const before = count[ilvl];
        count[ilvl] = before === undefined || restarts ? start(ilvl) : before + 1;
        for (let below = ilvl + 1; below < 9; below++) {
            const restart = shared.get(below)?.restart;
            if (restart === undefined || (restart > 0 && ilvl < restart)) count[below] = undefined;
        }

        const own = level(ilvl);
        if (!own) return { text, marker: null };
        const marker = own.text.replace(/%([1-9])/g, (_, digit: string) => {
            const i = Number(digit) - 1;
            const format = level(i)?.format ?? 'decimal';
            const legal = own.legal && format !== 'decimalZero';
            return spell(count[i] ?? start(i), legal ? 'decimal' : format);
        });
        return { text, marker: own.format === 'bullet' ? own.text : marker };
    });
}

/** What the editor shows, read off the accessibility tree: every paragraph's
 *  text and list marker. The number of a heading is part of the heading there. */
export async function shownMarkers(page: Page): Promise<ListLine[]> {
    return page.evaluate(() =>
        [...document.querySelectorAll('.a11y-mirror p')].map((p) => {
            const item = p.parentElement?.getAttribute('role') === 'listitem';
            const own = (item ? p.parentElement! : p).querySelector(':scope > .a11y-marker');
            const text = p.textContent ?? '';
            return {
                text: item || own === null ? text : text.slice(own.textContent!.length),
                marker: item || own !== null ? (own?.textContent ?? '?').trim() : null,
            };
        }),
    );
}

/** Read-back: save the document and count its lists as Word does. */
export async function savedMarkers(page: Page): Promise<ListLine[]> {
    await settle(page);
    const saved = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return Array.from(evt.bytes as Uint8Array);
    });
    return packageMarkers(new Uint8Array(saved));
}
