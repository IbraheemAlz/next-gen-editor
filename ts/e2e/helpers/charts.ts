import type { Page } from '@playwright/test';
import type { Img } from './images';

/* What a chart shows, read back in the worker: headless Chrome never
 * composites the interactive canvas (CLAUDE.md). */

export type Px = [number, number, number, number] | null;

/** The first three automatic series colours (accent 1 to 3 of Word's default
 *  theme) and the grey of a picture that has nothing to show. */
export const BLUE = [0x44, 0x72, 0xc4];
export const ORANGE = [0xed, 0x7d, 0x31];
export const GREY = [0xa5, 0xa5, 0xa5];
export const PLACEHOLDER = [221, 221, 221];

export const is = (p: Px, c: number[]): boolean => !!p && c.every((v, i) => Math.abs(p[i]! - v) <= 6);

/** The colours of a lattice of points over `rect`, read on the page it is on
 *  (the rectangle is in the document's space, a page's pixels in its own). */
export async function lattice(page: Page, { rect }: Img): Promise<Px[]> {
    const tops = await page.locator('canvas').evaluateAll((all) => {
        const top = (e: Element | undefined) => e?.getBoundingClientRect().top ?? 0;
        return all.map((e) => top(e) - top(all[0]));
    });
    const index = tops.filter((t) => t <= rect.y).length - 1;
    await page.locator('canvas').nth(index).scrollIntoViewIfNeeded();
    const pts: { x: number; y: number }[] = [];
    for (let i = 1; i < 40; i++) {
        for (let j = 1; j < 40; j++) {
            pts.push({
                x: Math.round(rect.x + (rect.w * i) / 40),
                y: Math.round(rect.y - tops[index]! + (rect.h * j) / 40),
            });
        }
    }
    return page.evaluate(
        ([i, p]) => (window as any).__engineClient.probePagePixels(i, p),
        [index, pts] as const,
    );
}
