import { expect, type CDPSession, type Page } from '@playwright/test';
import { answered, boot, settle } from './editor';
import { newDocument, openFile, saveFile } from './files';
import { readZipEntry } from './docx';
import { DOCX_MIME } from './tables';

/* An Arabic writer at the keyboard (`combo-arabic-*.spec.ts`): the keys of the
 * Arabic layout, one text in every place it can stand in, and the questions
 * every edit is asked: one undo step and back, the same after save and reopen. */

export const INPUT = 'textarea[data-nge-hidden-input]';

/* ---- the keyboard -------------------------------------------------------- */

/** Arabic (101): the physical key of each letter, with Shift where it needs
 *  it. What is not here (Latin letters, digits, most signs) types as on the
 *  English layout. */
const LAYOUT: Record<string, [code: string, shift?: true]> = {};
const row = (codes: string[], letters: string, shift?: true): void => {
    [...letters].forEach((letter, i) => {
        if (letter !== ' ') LAYOUT[letter] = shift ? [codes[i]!, true] : [codes[i]!];
    });
};
const keysOf = (letters: string): string[] => [...letters].map((l) => `Key${l}`);
const TOP = [...keysOf('QWERTYUIOP'), 'BracketLeft', 'BracketRight', 'Backslash'];
const HOME = [...keysOf('ASDFGHJKL'), 'Semicolon', 'Quote'];
const BOTTOM = [...keysOf('ZXCVBNM'), 'Comma', 'Period', 'Slash'];
row(['Backquote'], 'ذ');
row(['Backquote'], 'ّ', true);
row(TOP, 'ضصثقفغعهخحجد');
row(TOP, 'ًٌَُ إ   ؛', true);
row(HOME, 'شسيبلاتنمكط');
row(HOME, 'ٍِ   أـ،', true);
row(BOTTOM, 'ئءؤر ىةوزظ');
row(BOTTOM, ' ْ   آ   ؟', true);

const sessions = new WeakMap<Page, CDPSession>();

/** Down and up of the key that writes `letter`. */
function strokes(letter: string): Array<Record<string, unknown>> {
    const [code, shift] = LAYOUT[letter] ?? [
        letter === '\n'
            ? 'Enter'
            : letter === ' '
              ? 'Space'
              : /\d/.test(letter)
                ? `Digit${letter}`
                : /[a-z]/i.test(letter)
                  ? `Key${letter.toUpperCase()}`
                  : '',
    ];
    const key = {
        key: letter === '\n' ? 'Enter' : letter,
        code,
        modifiers: shift ? 8 : 0,
        windowsVirtualKeyCode: letter === '\n' ? 13 : (/^(?:Key|Digit)(.)$/.exec(code)?.[1]?.charCodeAt(0) ?? 0),
    };
    return [
        { type: 'keyDown', ...key, text: letter === '\n' ? '\r' : letter },
        { type: 'keyUp', ...key },
    ];
}

/** Types `text` as it is typed on an Arabic keyboard: each letter is a key of
 *  its own with its own `beforeinput`, a line break is Enter. The keys follow
 *  one another without waiting for the page. */
export async function type(page: Page, text: string): Promise<void> {
    await page.locator(INPUT).focus();
    let cdp = sessions.get(page);
    if (!cdp) sessions.set(page, (cdp = await page.context().newCDPSession(page)));
    const send = cdp.send.bind(cdp) as (method: string, what: object) => Promise<unknown>;
    await Promise.all(
        [...text].flatMap(strokes).map((stroke) => send('Input.dispatchKeyEvent', stroke)),
    );
    await settle(page);
}

/** Keys by name, one after the other. */
export async function keys(page: Page, ...names: string[]): Promise<void> {
    await page.locator(INPUT).focus();
    for (const name of names) await page.keyboard.press(name);
    await settle(page);
}

/** `name` pressed `n` times. */
export const times = (page: Page, name: string, n: number): Promise<void> =>
    keys(page, ...Array.from({ length: n }, () => name));

/* ---- the document -------------------------------------------------------- */

/** The empty page a user starts on. */
export async function blank(page: Page): Promise<void> {
    await boot(page);
    await page.evaluate(() => {
        (window as any).__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') (window as any).__range = e.range;
        });
    });
    await newDocument(page);
}

export async function open(page: Page, docx: Uint8Array, name = 'report.docx'): Promise<void> {
    await openFile(page, { name, mimeType: DOCX_MIME, buffer: Buffer.from(docx) });
}

/** The package as it would be saved now. */
export async function saved(page: Page): Promise<Uint8Array> {
    await settle(page);
    const bytes = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        if (evt.type !== 'DOCUMENT_SAVED') throw new Error(JSON.stringify(evt).slice(0, 300));
        return Array.from(evt.bytes as Uint8Array);
    });
    return new Uint8Array(bytes);
}

export const xmlOf = async (page: Page, part = 'word/document.xml'): Promise<string> =>
    readZipEntry(await saved(page), part);

/** What the screen reader is told: every paragraph's direction and text. */
export async function spoken(page: Page): Promise<string[]> {
    await settle(page);
    return page.evaluate(() =>
        [...document.querySelectorAll<HTMLElement>('.a11y-mirror p, .a11y-mirror [role="heading"]')].map(
            (p) => `${p.dir}: ${p.textContent}`,
        ),
    );
}

/** Every place in `text` the caret stands at while `key` is pressed, until it
 *  rests, or comes to a place it has been at. */
export async function walk(page: Page, text: string, key: string): Promise<string[]> {
    await page.locator(INPUT).focus();
    const seen = [await at(page, text)];
    for (;;) {
        await page.keyboard.press(key);
        const now = await at(page, text);
        if (now === seen.at(-1)) return seen;
        if (seen.includes(now)) return [...seen, `again ${now}`];
        seen.push(now);
    }
}

/** The caret overlay: its page and its place, CSS px. */
export async function caret(
    page: Page,
): Promise<{ page: number; x: number; y: number; h: number } | null> {
    await settle(page);
    return page.evaluate(() => {
        const el = document.querySelector<HTMLElement>('.editor-page .caret');
        if (!el) return null;
        const px = (v: string): number => Math.round(parseFloat(v) * 10) / 10;
        return {
            page: Number(el.closest<HTMLElement>('.editor-page')!.dataset.pageIndex),
            x: px(el.style.left),
            y: px(el.style.top),
            h: px(el.style.height),
        };
    });
}

/** `text` (the caret's paragraph) with a | where the caret stands, or with the
 *  selected part in [ ]. */
export async function at(page: Page, text: string): Promise<string> {
    await answered(page);
    const [a, z] = await page.evaluate(() => {
        const { start, end } = (window as any).__range;
        return [start.offset as number, end.offset as number];
    });
    const bytes = Buffer.from(text, 'utf8');
    const cut = (from: number, to?: number): string => bytes.subarray(from, to).toString('utf8');
    return a === z ? `${cut(0, a)}|${cut(a)}` : `${cut(0, a)}[${cut(a, z)}]${cut(z)}`;
}

export interface Box {
    left: number;
    right: number;
    top: number;
    bottom: number;
}

/** Where `piece` of paragraph `block` stands on page 1: the box around what a
 *  selection of it covers. It is the first `piece` at or behind `from`. */
export async function place(
    page: Page,
    block: number,
    text: string,
    piece: string,
    from = 0,
): Promise<Box> {
    const i = text.indexOf(piece, from);
    expect(i, `«${piece}» is in «${text}»`).toBeGreaterThanOrEqual(0);
    const bytes = (n: number): number => Buffer.byteLength(text.slice(0, n), 'utf8');
    return page.evaluate(
        async ([block, from, to]) => {
            const point = (offset: number) => ({
                path: { steps: [{ kind: 'BLOCK', idx: block }] },
                offset,
            });
            const evt = await (window as any).__dispatch({
                type: 'SET_SELECTION',
                range: { start: point(from), end: point(to) },
                caret: point(to),
            });
            const rects = evt.rects as { x: number; y: number; w: number; h: number }[];
            return {
                left: Math.min(...rects.map((r) => r.x)),
                right: Math.max(...rects.map((r) => r.x + r.w)),
                top: Math.min(...rects.map((r) => r.y)),
                bottom: Math.max(...rects.map((r) => r.y + r.h)),
            };
        },
        [block, bytes(i), bytes(i + piece.length)] as const,
    );
}

/* ---- what a person sees -------------------------------------------------- */

/** Lets the worker hand out a page's picture: headless Chrome shows the
 *  canvases of the whole editor blank. Call it before {@link boot}. */
export async function withPictures(page: Page): Promise<void> {
    await page.route(/engine\.worker/, async (route) => {
        const script = await route.fetch();
        const lens = `{
            const pages = new Map();
            self.addEventListener('message', (e) => {
                const m = e.data;
                if (m?.canvas instanceof OffscreenCanvas) pages.set(m.idx ?? 0, m.canvas);
                if (m?.type === 'RELEASE_PAGE_CANVAS') pages.delete(m.idx);
                if (m?.type !== '__PICTURE') return;
                e.stopImmediatePropagation();
                const c = pages.get(m.idx);
                void (c ? c.convertToBlob() : Promise.resolve(null)).then((blob) =>
                    self.postMessage({ __picture: m.n, blob }));
            });
        }\n`;
        await route.fulfill({ response: script, body: lens + (await script.text()) });
    });
}

/** The picture of page `idx` as PNG, `null` when it has no canvas. The page is
 *  painted behind the answer to a key: the picture is the one that stays. */
export async function picture(page: Page, idx = 0): Promise<Buffer | null> {
    await settle(page);
    for (let last = await snapshot(page, idx); ; ) {
        await page.waitForTimeout(60);
        const now = await snapshot(page, idx);
        if (now === null || (last !== null && now.equals(last))) return now;
        last = now;
    }
}

async function snapshot(page: Page, idx: number): Promise<Buffer | null> {
    const base64 = await page.evaluate(async (idx) => {
        const worker = (window as any).__engineClient.worker as Worker;
        const n = ((window as any).__pictures = ((window as any).__pictures ?? 0) + 1);
        const blob = await new Promise<Blob | null>((done) => {
            const hear = (e: MessageEvent): void => {
                if (e.data?.__picture !== n) return;
                e.stopImmediatePropagation();
                worker.removeEventListener('message', hear);
                done(e.data.blob);
            };
            worker.addEventListener('message', hear);
            worker.postMessage({ type: '__PICTURE', idx, n });
        });
        if (!blob) return null;
        const bytes = new Uint8Array(await blob.arrayBuffer());
        let binary = '';
        for (let i = 0; i < bytes.length; i += 0x8000) {
            binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
        }
        return btoa(binary);
    }, idx);
    return base64 === null ? null : Buffer.from(base64, 'base64');
}

/** The dark shapes in `box` of page 1's picture, left to right: columns of ink
 *  that touch are one shape (a yellow highlight is no ink, a thin grey line
 *  is). `black`: its pixels that are more black than white. */
export async function ink(page: Page, box: Box): Promise<Array<Box & { black: number }>> {
    const png = (await picture(page))!.toString('base64');
    return page.evaluate(
        async ([png, box]) => {
            const image = await createImageBitmap(
                await (await fetch(`data:image/png;base64,${png}`)).blob(),
            );
            const pen = new OffscreenCanvas(image.width, image.height).getContext('2d')!;
            pen.fillStyle = '#fff';
            pen.fillRect(0, 0, image.width, image.height);
            pen.drawImage(image, 0, 0);
            const [x, y] = [Math.floor(box.left), Math.floor(box.top)];
            const [w, h] = [Math.ceil(box.right) - x, Math.ceil(box.bottom) - y];
            const { data } = pen.getImageData(x, y, w, h);
            const shapes: (Box & { black: number })[] = [];
            let open: (typeof shapes)[number] | undefined;
            for (let i = 0; i < w; i++) {
                const dark: number[] = [];
                let black = 0;
                for (let j = 0; j < h; j++) {
                    const p = (j * w + i) * 4;
                    const light = 0.21 * data[p]! + 0.72 * data[p + 1]! + 0.07 * data[p + 2]!;
                    if (light < 200) dark.push(y + j);
                    if (light < 128) black += 1;
                }
                if (dark.length === 0) {
                    open = undefined;
                    continue;
                }
                if (!open) {
                    open = { left: x + i, right: 0, top: y + h, bottom: 0, black: 0 };
                    shapes.push(open);
                }
                open.black += black;
                open.right = x + i + 1;
                open.top = Math.min(open.top, dark[0]!);
                open.bottom = Math.max(open.bottom, dark.at(-1)! + 1);
            }
            return shapes;
        },
        [png, box] as const,
    );
}

/** Puts the pages' pictures behind their blank canvases, so a screenshot is
 *  the editor as one sees it: pages, caret, selection, handles. */
export async function develop(page: Page): Promise<void> {
    const count = await page.locator('.editor-page').count();
    for (let idx = 0; idx < count; idx++) {
        const png = await picture(page, idx);
        if (!png) continue;
        await page.evaluate(
            ([idx, base64]) => {
                const canvas = document.querySelector<HTMLElement>(
                    `.editor-page[data-page-index="${idx}"] canvas`,
                )!;
                canvas.style.background = `url(data:image/png;base64,${base64}) 0 0 / 100% 100%`;
            },
            [idx, png.toString('base64')] as const,
        );
    }
}

/* ---- the questions every edit is asked ------------------------------------ */

const PARTS = [
    'word/document.xml',
    'word/footnotes.xml',
    'word/endnotes.xml',
    'word/numbering.xml',
    'word/comments.xml',
];

/** The document as a file: its story parts. */
export async function file(page: Page): Promise<Record<string, string>> {
    const zip = await saved(page);
    const out: Record<string, string> = {};
    for (const part of PARTS) {
        try {
            out[part] = readZipEntry(zip, part);
        } catch {
            /* The document has none. */
        }
    }
    for (let n = 1; n < 9; n++) {
        for (const band of ['header', 'footer']) {
            try {
                out[`${band}${n}`] = readZipEntry(zip, `word/${band}${n}.xml`);
            } catch {
                /* No such band. */
            }
        }
    }
    return out;
}

/** `act` is ONE undo step: Ctrl+Z gives back what was there, Ctrl+Y what `act`
 *  made of it. */
export async function oneStep(page: Page, act: () => Promise<unknown>, steps = 1): Promise<void> {
    const before = await file(page);
    await act();
    const after = await file(page);
    expect(after, 'the edit changes the document').not.toEqual(before);
    await times(page, 'Control+z', steps);
    expect(await file(page), 'undone').toEqual(before);
    await times(page, 'Control+y', steps);
    expect(await file(page), 'redone').toEqual(after);
}

/** File > Save, File > Open: the same words in the same directions, and the
 *  same picture of the first page. */
export async function sameAfterReopening(page: Page): Promise<Buffer> {
    await keys(page, 'Control+Home');
    const [words, look] = [await spoken(page), await picture(page)];
    const docx = await saveFile(page);
    await open(page, docx);
    expect(await spoken(page), 'the words after save and reopen').toEqual(words);
    expect((await picture(page))!.equals(look!), 'the page looks the same after save and reopen').toBe(
        true,
    );
    return docx;
}
