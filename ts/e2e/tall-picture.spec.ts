import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { insertPng, waitForImages } from './helpers/images';

/* Issue #1198 — a phone's screenshot, put in without asking for a size, is on
 * the page whole: it used to be as wide as the text and cut off at the foot. */

const INCH = 914_400;
/** A4 less an inch at the top and at the bottom. */
const PAGE_TEXT = 16838 * 635 - 2 * INCH;

async function whole(page: Page): Promise<void> {
    const [img] = await waitForImages(page, 1);
    expect(Math.abs(img!.height_emu - PAGE_TEXT)).toBeLessThan(1_000);
    expect(img!.width_emu / img!.height_emu).toBeCloseTo(1170 / 2532, 2);
    const paper = await page.locator('.editor-page[data-page-index="0"] canvas').first().boundingBox();
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    expect((img!.rect.y + img!.rect.h) / dpr).toBeLessThanOrEqual(paper!.height - 90);
}

test('a picture much higher than wide is put in no higher than the page', async ({ page }) => {
    await boot(page);
    await insertPng(page, '#d02020', { width: 1170, height: 2532 });
    await settle(page);
    await whole(page);
});
