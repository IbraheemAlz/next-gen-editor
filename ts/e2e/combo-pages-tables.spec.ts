import { expect, test, type Page } from '@playwright/test';
import { copied } from './helpers/clipboard';
import {
    book,
    caretAt,
    cellsOf,
    choose,
    clickPage,
    documentXmlOf,
    grid,
    keys,
    lines,
    oneStep,
    pages,
    para,
    picture,
    sameAfterReopening,
    start,
    type,
} from './helpers/combo';
import { ribbonTool, settle } from './helpers/editor';
import { images, waitForImages } from './helpers/images';
import { outline } from './helpers/outline';
import { pickTableSize } from './helpers/tables';

/* Tables inside something else: a header, a landscape section, a column, the
 * foot of a full page, a right-to-left table. Real clicks and keys. */

test.use({ viewport: { width: 1500, height: 1300 } });

const cells = async (page: Page): Promise<string[]> => cellsOf(await documentXmlOf(page));
const press = async (page: Page, name: string): Promise<void> => {
    await (await ribbonTool(page, 'Table', name)).click();
    await settle(page);
};

test('a table in a header, filled with Tab: the text of every page moves down', async ({ page }) => {
    await start(page, book([{ body: lines('body', 60), headers: { default: 'Head' } }]));
    await clickPage(page, 0, 400, 60, { double: true });
    await keys(page, 'End');
    await oneStep(page, () => pickTableSize(page, 2, 2), 'the table');
    await type(page, 'a');
    for (const text of ['b', 'c', 'd']) {
        await keys(page, 'Tab');
        await type(page, text);
    }
    await oneStep(page, () => keys(page, 'Tab'), 'a row by Tab');
    await type(page, 'e');
    /* 51 lines fit under one line of a header, 48 under this table. */
    expect((await pages(page)).map((p) => p.split('|').slice(0, 7).join('|'))).toEqual([
        'Head|a|b|c|d|e|body 1',
        'Head|a|b|c|d|e|body 49',
    ]);
    await keys(page, 'Escape');
    await sameAfterReopening(page);
});

test('a new table is as wide as where it stands: a landscape page, one of two columns', async ({
    page,
}) => {
    await start(
        page,
        book([
            { columns: 2, body: lines('col', 60) },
            { landscape: true, body: para('wide') },
        ]),
    );
    const widths = async () =>
        [...(await documentXmlOf(page)).matchAll(/<w:gridCol w:w="(\d+)"/g)].map((m) => Number(m[1]));
    await keys(page, 'Control+End');
    await oneStep(page, () => pickTableSize(page, 3, 1), 'a table in the landscape section');
    /* 9 in of text and the cell margins outside it, by three. */
    expect(await widths()).toEqual([4392, 4392, 4392]);
    await keys(page, 'Control+z', 'Control+Home');
    await oneStep(page, () => pickTableSize(page, 3, 1), 'a table in a column');
    expect(await widths()).toEqual([1512, 1512, 1512]);
    await sameAfterReopening(page);
});

test('columns put in left and right of a cell of an Arabic table, and taken out', async ({
    page,
}) => {
    await start(page, book([{ body: para('نص عربي') + para('') }]));
    await keys(page, 'End');
    /* From a right-to-left paragraph: the first column is on the right. */
    await pickTableSize(page, 2, 2);
    for (const text of ['أ', 'ب', 'ج', 'د']) {
        await type(page, text);
        if (text !== 'د') await keys(page, 'Tab');
    }
    await keys(page, 'Shift+Tab', 'ArrowLeft');
    await oneStep(page, () => press(page, 'Insert column left'), 'a column on the left');
    expect(await cells(page)).toEqual(['أ |  | ب', 'ج |  | د']);
    await oneStep(page, () => press(page, 'Insert column right'), 'a column on the right');
    expect(await cells(page)).toEqual([' | أ |  | ب', ' | ج |  | د']);
    /* The caret is in the new one, as behind every insert. */
    await type(page, 'س');
    expect(await cells(page)).toEqual([' | أ |  | ب', 'س | ج |  | د']);
    await oneStep(page, () => choose(page, 'Table', 'Delete', 'Delete column'), 'it, deleted');
    expect(await cells(page)).toEqual(['أ |  | ب', 'ج |  | د']);
    await sameAfterReopening(page);
});

test('Tab in the last cell at the foot of a page: the new row stands under the header row', async ({
    page,
}) => {
    const rows = [['Name', 'Value'], ...Array.from({ length: 43 }, (_, i) => [`n${i + 1}`, 'v'])];
    await start(page, book([{ body: grid(rows, { header: true }) + para('Below') }]));
    const before = await pages(page);
    expect(before).toHaveLength(1);
    await keys(page, 'Control+End', 'ArrowUp', 'End', 'Tab');
    /* Rows until the page is full, one more behind it. */
    for (let i = 0; i < 6 && (await caretAt(page))!.page === 0; i++) await keys(page, 'Tab', 'Tab');
    await type(page, 'last');
    const [, second] = await pages(page);
    expect(second).toBe('Name|Value|last|Below');
    expect((await caretAt(page))!.page).toBe(1);
    await sameAfterReopening(page);
});

test('two cells of a right-to-left table merged, saved, opened and split', async ({ page }) => {
    const rows = [
        ['أ', 'ب', 'ج'],
        ['د', 'ه', 'و'],
    ];
    await start(
        page,
        book([{ body: para('فوق') + grid(rows, { rtl: true }) + para('تحت') }]),
    );
    await keys(page, 'ArrowDown');
    const at = (await caretAt(page))!;
    const card = (await page.locator('.editor-page').first().boundingBox())!;
    /* The first cell is the right one; the second ends 266 px left of it. */
    await page.mouse.move(card.x + at.x - 5, card.y + at.y + 8);
    await page.mouse.down();
    await page.mouse.move(card.x + at.x - 200, card.y + at.y + 8, { steps: 6 });
    await page.mouse.up();
    await settle(page);
    await oneStep(page, () => press(page, 'Merge cells'), 'merged');
    expect(await cells(page)).toEqual(['أب | ج', 'د | ه | و']);
    await sameAfterReopening(page);
    await keys(page, 'ArrowDown');
    await oneStep(page, () => press(page, 'Split cell'), 'split');
    expect(await cells(page)).toEqual(['أب |  | ج', 'د | ه | و']);
    await sameAfterReopening(page);
});

test('an Arabic table is sorted by its alphabet, the header row stays', async ({ page }) => {
    const rows = [
        ['الاسم', 'رقم'],
        ['ياسر', '3'],
        ['أحمد', '1'],
        ['سعيد', '2'],
        ['بدر', '4'],
    ];
    await start(page, book([{ body: grid(rows, { rtl: true, header: true }) + para('تحت') }]));
    await keys(page, 'ArrowDown');
    await oneStep(page, async () => {
        await choose(page, 'Table', 'Table layout', 'Sort…');
        const dialog = page.getByRole('dialog', { name: 'Sort' });
        await expect(dialog.getByLabel('My list has a header row')).toBeChecked();
        await dialog.getByRole('button', { name: 'OK' }).click();
        await settle(page);
    });
    expect(await cells(page)).toEqual([
        'الاسم | رقم',
        'أحمد | 1',
        'بدر | 4',
        'سعيد | 2',
        'ياسر | 3',
    ]);
    await sameAfterReopening(page);
});

test('a right-to-left table with a picture, cut and pasted into a landscape section', async ({
    page,
    context,
}) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const rows = [
        ['a', `<w:p>${picture()}</w:p>`],
        ['c', 'd'],
    ];
    await start(
        page,
        book(
            [
                { body: para('one') + grid(rows, { rtl: true }) + para('behind') },
                { landscape: true, body: para('two') },
            ],
            { picture: [32, 176, 64] },
        ),
    );
    await waitForImages(page, 1);
    const card = (await page.locator('.editor-page').first().boundingBox())!;
    /* From the empty part of the first cell, on the right, to the last one. */
    await page.mouse.move(card.x + 700, card.y + 125);
    await page.mouse.down();
    await page.mouse.move(card.x + 460, card.y + 172, { steps: 8 });
    await page.mouse.up();
    await settle(page);
    await oneStep(
        page,
        async () => {
            await copied(page, () => page.keyboard.press('Control+x'));
            await settle(page);
        },
        'cut',
    );
    expect(await pages(page)).toEqual(['one|behind', 'two']);
    await keys(page, 'Control+End');
    await oneStep(
        page,
        async () => {
            await page.keyboard.press('Control+v');
            await waitForImages(page, 1);
        },
        'pasted',
    );
    expect(await pages(page)).toEqual(['one|behind', 'two|a|c|d']);
    const xml = await documentXmlOf(page);
    expect(outline(xml).slice(-2)).toEqual(['[table]', '']);
    expect(xml).toContain('<w:bidiVisual/>');
    const [img] = await images(page);
    expect([img!.width_emu, img!.height_emu], '1 in x 1/2 in').toEqual([914_400, 457_200]);
    await sameAfterReopening(page);
});

test('Left border of a cell in a right-to-left table is the line on its left (#1116)', async ({
    page,
}) => {
    const bare = grid([['', '']], { rtl: true }).replace('<w:tblStyle w:val="TableGrid"/>', '');
    await start(page, book([{ body: bare + para('تحت') }]));
    const dialog = page.getByRole('dialog', { name: 'Cell Properties' });
    /* In the first cell, the right one: 100 pt wide, up to x = 727. */
    const openDialog = async () => {
        await clickPage(page, 0, 660, 104, { right: true });
        await page.getByRole('menuitem', { name: 'Cell Properties…' }).click();
    };
    await oneStep(page, async () => {
        await openDialog();
        await dialog.getByRole('button', { name: 'Left border' }).click();
        await dialog.getByRole('button', { name: 'Apply' }).click();
        await settle(page);
    });
    const dark = await page.evaluate(async () => {
        const row = Array.from({ length: 300 }, (_, i) => ({ x: 440 + i, y: 104 }));
        const px = (await (window as any).__engineClient.probePagePixels(0, row)) as number[][];
        return px.flatMap((p, i) => (p[0]! < 120 ? [440 + i] : []));
    });
    /* Between the two cells, not at the table's right edge. */
    expect(dark.length).toBeGreaterThan(0);
    for (const x of dark) expect(Math.abs(x - (727 - 133))).toBeLessThan(3);
    /* The dialog shows it where it is. */
    await openDialog();
    await expect(dialog.getByRole('button', { name: 'Left border' })).toHaveAttribute(
        'aria-pressed',
        'true',
    );
    await expect(dialog.getByRole('button', { name: 'Right border' })).toHaveAttribute(
        'aria-pressed',
        'false',
    );
});

test.fixme('the caret stays where a deleted table was, in a long document (#1104)', async ({
    page,
}) => {
    const rows = [
        ['a', 'b'],
        ['c', 'd'],
    ];
    await start(page, book([{ body: para('before') + grid(rows) + lines('after', 200) }]));
    await keys(page, 'ArrowDown');
    await choose(page, 'Table', 'Delete', 'Delete table');
    await type(page, 'Q');
    expect(outline(await documentXmlOf(page)).slice(0, 2)).toEqual(['before', 'Qafter 1']);
    expect((await caretAt(page))!.page).toBe(0);
});
