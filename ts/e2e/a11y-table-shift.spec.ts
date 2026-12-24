import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { docxPackage, sectPr } from './helpers/picture-docx';
import { openDocx, p, tbl } from './helpers/tables';

/* Issue #829 - an Enter above a table used to send the whole table to the
 * screen reader's mirror again, which rebuilt its DOM: the reader lost its
 * place in it, and a 500-cell table cost its full text on every Enter. Now the
 * mirror is told that the block number moved.
 *
 * Real keys; the mirror is plain DOM, valid under headless Chrome. */

const cells = Array.from({ length: 50 }, (_, r) =>
    Array.from({ length: 10 }, (_, c) => p(`r${r}c${c}`)),
);

const box =
    '<w:p><w:r><w:t>Box here</w:t></w:r><w:r><w:pict><v:shape style="width:120pt;height:40pt">' +
    `<v:textbox><w:txbxContent>${p('In the box')}</w:txbxContent></v:textbox></v:shape></w:pict></w:r></w:p>`;

/** Every address of a body block the mirror shows. */
const numbers = (page: Page) =>
    page.locator('.a11y-mirror').evaluate((root) => {
        const link = root.querySelector<HTMLAnchorElement>('a[data-object-ref]')!;
        const region = root.querySelector<HTMLElement>('[data-story-id]')!;
        return {
            table: root.querySelector<HTMLElement>('table')!.dataset.blockIndex,
            link: link.dataset.objectRef,
            href: link.getAttribute('href'),
            region: region.dataset.storyId,
            id: `#${region.id}`,
        };
    });

test('an Enter above a table leaves the table of the mirror alone', async ({ page }) => {
    await boot(page);
    const body = `${p('First')}${p('Second')}${tbl(Array(10).fill(900), cells)}${box}${sectPr(1440)}`;
    await openDocx(page, 'shift.docx', docxPackage({ body }));
    const mirror = page.locator('.a11y-mirror');
    await expect(mirror).toContainText('In the box');
    await settle(page);

    await mirror.evaluate((root) => {
        for (const el of root.querySelectorAll('table, [data-story-id]')) (el as any).__same = true;
        (window as any).__sent = [];
        (window as any).__engineClient.subscribe((e: any) => {
            if (e.type === 'ACCESSIBILITY_TREE_DELTA') (window as any).__sent.push(e.patches);
        });
    });
    const at = (block: number) => ({
        table: String(block),
        link: `${block + 1}@8`,
        href: `#nge-a11y-tb-${block + 1}@8`,
        region: `${block + 1}@8`,
        id: `#nge-a11y-tb-${block + 1}@8`,
    });
    expect(await numbers(page)).toEqual(at(2));

    await page.keyboard.press('Control+Home');
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('New');
    await page.keyboard.press('Enter');
    await expect.poll(() => numbers(page)).toEqual(at(4));
    await page.keyboard.press('Backspace');
    await expect.poll(() => numbers(page)).toEqual(at(3));
    await page.keyboard.press('Control+z');
    await expect.poll(() => numbers(page)).toEqual(at(4));

    await expect(mirror.locator('p').nth(1)).toHaveText('New');
    const kept = await mirror.evaluate((root) =>
        [...root.querySelectorAll('table, [data-story-id]')].map((el) => (el as any).__same === true),
    );
    expect(kept, 'the same DOM nodes').toEqual([true, true]);
    const sent = await page.evaluate(() => (window as any).__sent.flat() as any[]);
    expect(sent.filter((s) => s.type === 'SHIFT').map((s) => s.by)).toEqual([1, 1, -1, 1]);
    expect(sent.filter((s) => s.node && s.node.kind !== 'PARAGRAPH')).toEqual([]);
});
