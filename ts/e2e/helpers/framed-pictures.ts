import { expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, settle } from './editor';
import { readZipEntry } from './docx';
import { drag, openDocx } from './tables';
import { clientPoint, pixels, waitForImages, type Img } from './images';

/* `framed_pictures.docx` (`tools/roundtrip --gen-seed`) through the real UI:
 * one 80 x 40 flag in five 2 in x 1 in frames, one per paragraph: whole,
 * cropped, turned by 90 degrees, padded, and floating (tilted by 30 degrees,
 * mirrored, right-aligned). The flag: the left half red, the right half blue,
 * a green square in the top-left corner (15 % x 30 %), a yellow band along the
 * bottom (15 %).
 *
 * Points are fractions of a frame, taken through the frame's own rotation, so
 * a spec does not depend on zoom or on where the lines break; the window has to
 * be tall enough for all five (1280 x 1400). Evidence is the
 * worker-side pixel read-back (`probePagePixels`: headless Chrome never
 * composites the interactive canvas, CLAUDE.md), the engine's picture rects
 * and the saved package. */

export const FIXTURE = fileURLToPath(
    new URL('../../../crates/format-docx/tests/fixtures/framed_pictures.docx', import.meta.url),
);

export const RED = [208, 32, 32];
export const BLUE = [32, 64, 208];
export const GREEN = [32, 176, 64];
export const YELLOW = [240, 200, 32];
export const PAPER = [255, 255, 255];

/** The frame's size in the file. */
export const FRAME = { w: 1_828_800, h: 914_400 };

export type Framed = Img & {
    rotation_deg: number;
    floating: boolean;
    framing?: {
        crop_left?: number;
        crop_top?: number;
        crop_right?: number;
        crop_bottom?: number;
        rotation?: number;
        flip_h?: boolean;
        flip_v?: boolean;
    };
};

/** The five pictures by paragraph: whole, cropped, turned, padded, tilted. */
export async function framed(page: Page): Promise<Framed[]> {
    const all = (await waitForImages(page, 5)) as Framed[];
    return all.sort((a, b) => a.path.steps[0]!.idx - b.path.steps[0]!.idx);
}

/** Page point of the picture's own `(fx, fy)`: a fraction of the unrotated
 *  frame, turned clockwise with it about its centre. */
export function at(img: Framed, fx: number, fy: number): { x: number; y: number } {
    const a = (img.rotation_deg * Math.PI) / 180;
    const [dx, dy] = [(fx - 0.5) * img.rect.w, (fy - 0.5) * img.rect.h];
    return {
        x: img.rect.x + img.rect.w / 2 + dx * Math.cos(a) - dy * Math.sin(a),
        y: img.rect.y + img.rect.h / 2 + dx * Math.sin(a) + dy * Math.cos(a),
    };
}

/** The colour under each `(fx, fy)` of picture `index`, waited for: the
 *  bitmap is decoded after the open's own first paint. */
export async function expectColours(
    page: Page,
    index: number,
    want: Array<[fx: number, fy: number, colour: number[], what: string]>,
): Promise<void> {
    await expect
        .poll(
            async () => {
                const img = (await framed(page))[index]!;
                const got = await pixels(
                    page,
                    want.map(([fx, fy]) => at(img, fx, fy)),
                );
                return want
                    .filter(([, , colour], i) =>
                        colour.some((c, k) => Math.abs((got[i]?.[k] ?? -1) - c) > 12),
                    )
                    .map(([, , colour, what]) => `${what} is not ${colour}`);
            },
            { message: `picture ${index}`, timeout: 15_000 },
        )
        .toEqual([]);
}

export async function openFixture(page: Page): Promise<void> {
    await boot(page);
    await page.locator('.nge-fm__trigger').click();
    await openDocx(page, 'framed_pictures.docx', new Uint8Array(readFileSync(FIXTURE)));
    await framed(page);
    await settle(page);
}

/** File > Save: the downloaded package. */
export async function savePackage(page: Page): Promise<Uint8Array> {
    const download = page.waitForEvent('download', { timeout: 20_000 });
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    return new Uint8Array(readFileSync(await (await download).path()));
}

/** File > Save, the downloaded package's `word/document.xml`. */
export const saveXml = async (page: Page): Promise<string> =>
    readZipEntry(await savePackage(page), 'word/document.xml');

/** The `<w:drawing>` elements of a saved part, in document order. */
export const drawings = (xml: string): string[] => xml.match(/<w:drawing>.*?<\/w:drawing>/gs) ?? [];

/** A real click on picture `index`; its handles show. */
export async function select(page: Page, index: number): Promise<void> {
    await expect(async () => {
        const c = at((await framed(page))[index]!, 0.5, 0.5);
        const p = await clientPoint(page, c.x, c.y);
        await page.mouse.click(p.x, p.y);
        await expect(page.locator('.image-handles')).toBeVisible({ timeout: 1_000 });
    }).toPass({ timeout: 15_000 });
}

/** Drag the handle at `(fx, fy)` of picture `index` along the picture's OWN
 *  axes: `right` along its width, `down` along its height, page device px. */
export async function dragHandle(
    page: Page,
    index: number,
    [fx, fy]: [number, number],
    right: number,
    down: number,
): Promise<void> {
    const img = (await framed(page))[index]!;
    await drag(
        page,
        at(img, fx, fy),
        at(img, fx + right / img.rect.w, fy + down / img.rect.h),
    );
}
