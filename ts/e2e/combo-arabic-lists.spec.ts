import { expect, test, type Page } from '@playwright/test';
import { openTab, ribbonTool, settle } from './helpers/editor';
import {
    blank,
    caret,
    keys,
    oneStep,
    place,
    sameAfterReopening,
    spoken,
    type,
    withPictures,
    xmlOf,
} from './helpers/arabic';
import { savedMarkers, shownMarkers } from './helpers/lists';
import { pickTableSize } from './helpers/tables';

/* An Arabic document from the first word to the printed page, part 4: lists,
 * indents and tab stops, which begin at the right. */

test.beforeEach(({ page }) => {
    test.setTimeout(180_000);
    return withPictures(page);
});

const press = async (
    page: Page,
    tab: Parameters<typeof ribbonTool>[1],
    name: string,
): Promise<void> => {
    await (await ribbonTool(page, tab, name)).click();
    await settle(page);
};

/** A list of three levels, typed: numbers and Tab / Shift+Tab. */
async function typeList(page: Page): Promise<void> {
    await press(page, 'Home', 'Numbered list');
    await type(page, 'الأول\n');
    await oneStep(page, () => keys(page, 'Tab'));
    await type(page, 'فرع\n');
    await keys(page, 'Tab');
    await type(page, 'أعمق\n');
    await oneStep(page, () => keys(page, 'Shift+Tab'));
    await type(page, 'فرع ثان\n');
    await keys(page, 'Shift+Tab');
    await type(page, 'الثاني 2026\n');
    await keys(page, 'Enter');
    await type(page, 'خارجها');
}
const LIST = [
    ['١.', 'الأول'],
    ['أ.', 'فرع'],
    ['١)', 'أعمق'],
    ['ب.', 'فرع ثان'],
    ['٢.', 'الثاني 2026'],
    [null, 'خارجها'],
];

test('a numbered list of three levels, on the page and in a cell: from the right, counted as Word counts it', async ({
    page,
}) => {
    await blank(page);
    await type(page, 'م');
    await keys(page, 'Backspace');
    await typeList(page);
    const shown = async (from = 0): Promise<unknown[]> =>
        (await shownMarkers(page)).slice(from, from + LIST.length).map((l) => [l.marker, l.text]);
    expect(await shown()).toEqual(LIST);
    expect((await savedMarkers(page)).map((l) => [l.marker, l.text])).toEqual(LIST);
    /* Each level begins further from the right edge. */
    const starts = [];
    for (const [i, [, text]] of LIST.entries()) starts.push((await place(page, i, text!, text!)).right);
    const [first, second, third, , , outside] = starts as [number, ...number[]];
    expect(first).toBeLessThan(outside! - 10);
    expect(second).toBeLessThan(first - 10);
    expect(third).toBeLessThan(second! - 10);

    await keys(page, 'Control+End', 'Enter');
    await pickTableSize(page, 2, 2);
    await typeList(page);
    expect(await shown(LIST.length + 1)).toEqual(LIST);
    await sameAfterReopening(page);
});

/* The owner's choice (2026-12-25); Word for the web begins with `1.` there too. */
test('the numbering button on an empty page: the first Arabic letter turns the number with the line', async ({
    page,
}) => {
    const shown = async (): Promise<unknown[]> =>
        (await shownMarkers(page)).map(({ marker, text }) => [marker, text]);
    await blank(page);
    await press(page, 'Home', 'Numbered list');
    expect(await shown()).toEqual([['1.', '']]);
    await oneStep(page, () => type(page, 'أ'));
    expect(await shown()).toEqual([['١.', 'أ']]);
    await type(page, 'ولا\nثانيا\n');
    await keys(page, 'Tab');
    await type(page, 'فرع');
    const list = [
        ['١.', 'أولا'],
        ['٢.', 'ثانيا'],
        ['أ.', 'فرع'],
    ];
    expect(await shown()).toEqual(list);
    await sameAfterReopening(page);
    expect(await shown()).toEqual(list);
    /* The other numbers stay in the menu beside the button. */
    await keys(page, 'Control+Home');
    await press(page, 'Home', 'Numbering options');
    await oneStep(page, async () => {
        await page.getByRole('menuitemradio', { name: '1. 2. 3.', exact: true }).first().click();
        await settle(page);
    });
    expect((await shown()).slice(0, 2)).toEqual([
        ['1.', 'أولا'],
        ['2.', 'ثانيا'],
    ]);
});

test('restart, continue, and an item cut and pasted elsewhere: the numbers follow', async ({
    page,
    context,
}) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const markers = async (): Promise<Array<string | null>> =>
        (await shownMarkers(page)).map((l) => l.marker);
    await blank(page);
    await type(page, 'أ');
    await press(page, 'Home', 'Numbered list');
    await type(page, '\nب\nج\nد');
    const entry = async (name: string): Promise<void> => {
        await press(page, 'Home', 'Numbering options');
        await page.getByRole('menuitem', { name }).click();
        await settle(page);
    };
    await keys(page, 'ArrowUp');
    await oneStep(page, () => entry('Restart at 1'));
    expect(await markers()).toEqual(['١.', '٢.', '١.', '٢.']);
    await oneStep(page, () => entry('Continue numbering'));
    expect(await markers()).toEqual(['١.', '٢.', '٣.', '٤.']);
    expect((await savedMarkers(page)).map((l) => l.marker)).toEqual(['١.', '٢.', '٣.', '٤.']);

    /* The second item with its mark, to the end of the list. */
    await keys(page, 'Control+Home', 'ArrowDown', 'Shift+ArrowDown', 'Control+x');
    expect(await spoken(page)).toEqual(['rtl: أ', 'rtl: ج', 'rtl: د']);
    expect(await markers()).toEqual(['١.', '٢.', '٣.']);
    await keys(page, 'Control+End', 'Enter', 'Control+v');
    await expect.poll(() => spoken(page)).toContain('rtl: ب');
    expect((await shownMarkers(page)).slice(0, 4)).toEqual(
        ['أ', 'ج', 'د', 'ب'].map((text, i) => ({ text, marker: `${'١٢٣٤'[i]}.` })),
    );
});

test('the ruler: tab stops and indents count from the right margin', async ({ page }) => {
    const text = 'البند\tالسعر\tالعدد';
    await page.setViewportSize({ width: 1400, height: 900 });
    await blank(page);
    await type(page, text);
    await openTab(page, 'Home');
    const strip = (await page.locator('.nge-ruler__strip').boundingBox())!;
    const sheet = (await page.locator('.editor-page').first().boundingBox())!;
    const edge = sheet.width - 96;
    const stop = async (inches: number): Promise<void> => {
        await page.mouse.click(sheet.x + edge - inches * 96, strip.y + strip.height * 0.7);
        await settle(page);
    };
    await oneStep(page, () => stop(2));
    await oneStep(page, () => stop(4));
    const [, price, count] = [
        await place(page, 0, text, 'البند'),
        await place(page, 0, text, 'السعر'),
        await place(page, 0, text, 'العدد'),
    ];
    expect(Math.abs(price!.right - (edge - 192)), 'the price begins at 2 in').toBeLessThan(6);
    expect(Math.abs(count!.right - (edge - 384)), 'the number begins at 4 in').toBeLessThan(6);
    await sameAfterReopening(page);

    /* The handle at the right is where the lines begin: 48 px to the left. */
    const before = (await place(page, 0, text, 'البند')).right;
    const handle = page.getByTitle(/^First-line indent/);
    const grip = (await handle.boundingBox())!;
    await oneStep(page, async () => {
        await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
        await page.mouse.down();
        await page.mouse.move(grip.x + grip.width / 2 - 48, grip.y + grip.height / 2, { steps: 5 });
        await page.mouse.up();
        await settle(page);
    });
    expect(await xmlOf(page)).toContain('w:firstLine="720"');
    expect(before - (await place(page, 0, text, 'البند')).right).toBeCloseTo(48, 0);
    expect((await caret(page))!.page).toBe(0);
});
