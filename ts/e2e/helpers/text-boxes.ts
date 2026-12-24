import type { Page } from '@playwright/test';
import { readZipEntry } from './docx';
import { settle } from './editor';
import { saveFile } from './files';
import type { Framed } from './framed-pictures';
import { clientPoint, textBoxes } from './images';

/* What a hand does to a text box, and what the document says of it then. */

export const handles = (page: Page) => page.locator('.image-handles');

/** The boxes the engine lists, an outer one in front of those in it. */
export async function boxes(page: Page): Promise<Framed[]> {
    await settle(page);
    return (await textBoxes(page)) as Framed[];
}

export const theBox = async (page: Page): Promise<Framed> => (await boxes(page))[0]!;

/** Client coordinates of the box's own `(fx, fy)`. A quarter along an edge is
 *  border and no handle. */
export async function on(
    page: Page,
    box: Framed,
    fx: number,
    fy: number,
): Promise<{ x: number; y: number }> {
    return clientPoint(page, box.rect.x + fx * box.rect.w, box.rect.y + fy * box.rect.h);
}

export async function click(page: Page, box: Framed, fx: number, fy: number): Promise<void> {
    await settle(page);
    const p = await on(page, box, fx, fy);
    await page.mouse.click(p.x, p.y);
    await settle(page);
}

export async function pull(
    page: Page,
    from: { x: number; y: number },
    dx: number,
    dy: number,
): Promise<void> {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + dx / 2, from.y + dy / 2, { steps: 4 });
    await page.mouse.move(from.x + dx, from.y + dy, { steps: 4 });
    await page.mouse.up();
    await settle(page);
}

/** How far the box went and grew since `was`, CSS px. */
export async function change(page: Page, was: Framed): Promise<Record<'x' | 'y' | 'w' | 'h', number>> {
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const { rect } = await theBox(page);
    /* `|| 0`: no minus zero in a comparison. */
    const by = (side: 'x' | 'y' | 'w' | 'h') =>
        Math.round((rect[side] - was.rect[side]) / dpr) || 0;
    return { x: by('x'), y: by('y'), w: by('w'), h: by('h') };
}

export const STAYS = { x: 0, y: 0, w: 0, h: 0 };

const words = (xml: string): string =>
    [...xml.matchAll(/<w:t[^>]*>([^<]*)<\/w:t>/g)].map((m) => m[1]).join('');

/** What the document (or its `part`) says around its boxes, and in each of
 *  them. */
export async function saved(
    page: Page,
    part = 'word/document.xml',
): Promise<{ body: string; boxes: string[]; xml: string }> {
    const xml = readZipEntry(await saveFile(page), part);
    /* Each box is there twice, the second time for a reader of VML. */
    const once = xml.replace(/<mc:Fallback>.*?<\/mc:Fallback>/gs, '');
    const inside = /<w:txbxContent>(.*?)<\/w:txbxContent>/gs;
    return {
        body: words(once.replace(inside, '')),
        boxes: [...once.matchAll(inside)].map((m) => words(m[1]!)),
        xml,
    };
}
