import type { Page } from '@playwright/test';
import { settle } from './editor';
import { readZipEntry } from './docx';

/* List read-backs shared by the list specs (`list-tab-routing.spec.ts`,
 * `list-edit-keys.spec.ts`). */

/** Read-back: save the document and resolve each body paragraph's
 *  level-0 marker from the saved package itself — the counter per `numId`
 *  (Word keeps one per `<w:num>`), starting at the num's `startOverride`
 *  or its abstract's level-0 `start`, spelled with the level's `lvlText`.
 *  Enough for decimal / bullet level-0 lists, which is all the list specs
 *  make;
 *  `marker` is `null` for a paragraph in no list. */
export async function savedMarkers(page: Page): Promise<{ text: string; marker: string | null }[]> {
    await settle(page);
    const saved = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return Array.from(evt.bytes as Uint8Array);
    });
    const zip = new Uint8Array(saved);
    const doc = readZipEntry(zip, 'word/document.xml');
    const numbering = readZipEntry(zip, 'word/numbering.xml');
    const attr = (xml: string, re: RegExp): string | undefined => re.exec(xml)?.[1];
    const level0 = new Map<string, { start: number; text: string }>();
    for (const m of numbering.matchAll(/<w:abstractNum [^>]*w:abstractNumId="(\d+)"[\s\S]*?<\/w:abstractNum>/g)) {
        const lvl = /<w:lvl [^>]*w:ilvl="0"[\s\S]*?<\/w:lvl>/.exec(m[0])?.[0] ?? '';
        level0.set(m[1]!, {
            start: Number(attr(lvl, /<w:start w:val="(-?\d+)"/) ?? 1),
            text: attr(lvl, /<w:lvlText w:val="([^"]*)"/) ?? '',
        });
    }
    const nums = new Map<string, { start: number; text: string }>();
    for (const m of numbering.matchAll(/<w:num [^>]*w:numId="(\d+)"[\s\S]*?<\/w:num>/g)) {
        const lvl = level0.get(attr(m[0], /<w:abstractNumId w:val="(\d+)"/) ?? '');
        if (!lvl) continue;
        const override = attr(m[0], /<w:startOverride w:val="(-?\d+)"/);
        nums.set(m[1]!, { start: override === undefined ? lvl.start : Number(override), text: lvl.text });
    }
    const counters = new Map<string, number>();
    return [...doc.matchAll(/<w:p[ >][\s\S]*?<\/w:p>/g)].map((m) => {
        const text = [...m[0].matchAll(/<w:t(?: [^>]*)?>([^<]*)<\/w:t>/g)].map((t) => t[1]).join('');
        const numId = attr(m[0], /<w:numId w:val="(\d+)"/);
        const num = numId === undefined ? undefined : nums.get(numId);
        if (numId === undefined || !num) return { text, marker: null };
        const n = counters.has(numId) ? counters.get(numId)! + 1 : num.start;
        counters.set(numId, n);
        return { text, marker: num.text.replace('%1', String(n)) };
    });
}
