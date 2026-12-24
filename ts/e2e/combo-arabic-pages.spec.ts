import { expect, test, type Page } from '@playwright/test';
import { ribbonTool, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import {
    blank,
    caret,
    ink,
    keys,
    oneStep,
    open,
    picture,
    sameAfterReopening,
    spoken,
    type,
    withPictures,
    xmlOf,
} from './helpers/arabic';

/* An Arabic document from the first word to the printed page, part 6: what
 * stands around the text. Page numbers, notes, the contents, captions and a
 * page whose columns run from the right. Its text column is 602 px wide and
 * begins 96 px from the page's left edge. */

const [LEFT, RIGHT] = [96, 698];

test.beforeEach(({ page }) => {
    test.setTimeout(180_000);
    return withPictures(page);
});

const press = async (
    page: Page,
    tab: Parameters<typeof ribbonTool>[1],
    name: string | RegExp,
): Promise<void> => {
    await (await ribbonTool(page, tab, name)).click();
    await settle(page);
};

/** An entry of the menu behind a button. */
const choose = async (
    page: Page,
    tab: Parameters<typeof ribbonTool>[1],
    name: string | RegExp,
    entry: string | RegExp,
): Promise<void> => {
    await press(page, tab, name);
    await page.getByRole('menu').last().locator('[role^="menuitem"]').filter({ hasText: entry }).click();
    await settle(page);
};

/** Left and right edge of the ink between two heights of page 1. */
async function span(page: Page, top: number, bottom: number): Promise<[number, number]> {
    const shapes = await ink(page, { left: 0, right: 794, top, bottom });
    return [shapes[0]!.left, shapes.at(-1)!.right];
}

test('page numbers: left is left, «1 من 3» goes from the right, words can stand around them', async ({
    page,
}) => {
    await blank(page);
    await type(page, 'الفصل الأول');
    for (const chapter of ['الفصل الثاني', 'الفصل الثالث']) {
        await keys(page, 'Control+Enter');
        await type(page, chapter);
    }
    await keys(page, 'Control+Home');
    for (const side of ['left', 'center', 'right']) {
        await oneStep(page, async () => {
            await press(page, 'Insert', /^Page Numbers/);
            const count = page.getByRole('menuitemcheckbox', { name: /Include Page Count/ });
            if ((await count.getAttribute('aria-checked')) !== 'true') await count.click();
            await page.getByRole('menuitem', { name: `Footer, ${side}`, exact: true }).click();
            await settle(page);
        });
        const [left, right] = await span(page, 1030, 1080);
        if (side === 'left') expect(left).toBeLessThan(LEFT + 6);
        if (side === 'center') expect((left + right) / 2).toBeCloseTo((LEFT + RIGHT) / 2, -1);
        if (side === 'right') expect(right).toBeGreaterThan(RIGHT - 6);
    }
    await press(page, 'Insert', 'Edit footer');
    await keys(page, 'Home');
    await type(page, 'صفحة ');
    await keys(page, 'End');
    await type(page, ' تقريبًا');
    /* The page counts 3, the mirror says what the field was made with (#854). */
    expect((await spoken(page)).at(-1)).toMatch(/^rtl: صفحة 1 من \d تقريبًا$/);
    expect((await span(page, 1030, 1080))[1]).toBeGreaterThan(RIGHT - 6);
    await keys(page, 'Escape', 'Control+Home');
    /* The page whose footer was open shows the stored count until something in
       the text changes (#1106). */
    await type(page, 'و');
    const look = await picture(page);
    await open(page, await saveFile(page));
    expect((await picture(page))!.equals(look!), 'the same page after save and reopen').toBe(true);
});

test('a footnote and an endnote: written from the right, and the text goes on behind the mark', async ({
    page,
}) => {
    await blank(page);
    await type(page, 'هذه جملة لها حاشية.');
    await keys(page, 'ArrowRight');
    await oneStep(page, () => press(page, 'References', 'Insert footnote'));
    await type(page, 'انظر Word 2024، ص 25.');
    const note = (await caret(page))!;
    expect(note.y, 'the note stands at the foot of the page').toBeGreaterThan(950);
    await keys(page, 'Escape');
    await type(page, ' قصيرة');
    await keys(page, 'End');
    await oneStep(page, () => press(page, 'References', 'Insert endnote'));
    await type(page, 'خاتمة');
    await keys(page, 'Escape');
    const words = [
        'rtl: هذه جملة لها حاشية1 قصيرة.i',
        'rtl: 1 انظر Word 2024، ص 25.',
        'rtl: i خاتمة',
    ];
    expect(await spoken(page)).toEqual(words);
    expect((await span(page, 1000, 1027))[1], 'its number is at the right').toBeGreaterThan(RIGHT - 6);
    /* The marks change their size on the way (#1115): only the words count. */
    await open(page, await saveFile(page));
    expect(await spoken(page)).toEqual(words);
});

test('the contents, two captions with an Arabic label, a reference and a list of figures', async ({
    page,
}) => {
    await blank(page);
    await keys(page, 'Enter');
    for (const [i, title] of ['المقدمة', 'النتائج 2026'].entries()) {
        await type(page, title);
        await choose(page, 'Home', /^Paragraph style/, `Heading ${i + 1}`);
        await keys(page, 'End', 'Enter');
        await type(page, 'نص الفصل، انظر ');
        await keys(page, 'Enter');
    }
    for (const words of [': خريطة المدينة', ': صورة القلعة']) {
        await press(page, 'References', 'Caption');
        const dialog = page.getByRole('dialog', { name: 'Caption' });
        await dialog.getByRole('combobox', { name: 'Label' }).selectOption({ label: 'شكل' });
        await dialog.getByRole('textbox', { name: 'Caption' }).fill(words);
        await dialog.getByRole('button', { name: 'Insert' }).click();
        await settle(page);
    }
    await keys(page, 'Control+Home', 'ArrowDown', 'ArrowDown', 'End');
    await press(page, 'References', 'Cross-reference');
    const dialog = page.getByRole('dialog', { name: /Cross-reference/ });
    await dialog.getByRole('combobox', { name: 'Reference type' }).selectOption({ label: 'شكل' });
    await dialog
        .getByRole('combobox', { name: 'Insert reference to' })
        .selectOption({ label: 'Only label and number' });
    await oneStep(page, async () => {
        await dialog
            .getByRole('listbox', { name: 'For which' })
            .selectOption({ label: 'شكل 2: صورة القلعة' });
        await dialog.getByRole('button', { name: 'Insert' }).click();
        await settle(page);
    });
    await page.keyboard.press('Escape');
    await type(page, '.');
    await keys(page, 'Control+Home');
    await oneStep(page, () => press(page, 'References', /^Table of Contents/));
    expect((await spoken(page)).filter((line) => !line.endsWith(': '))).toEqual([
        'rtl: المقدمة\t1',
        'rtl: النتائج 2026\t1',
        'rtl: المقدمة',
        'rtl: نص الفصل، انظر شكل 2.',
        'rtl: النتائج 2026',
        'rtl: نص الفصل، انظر ',
        'rtl: شكل 1: خريطة المدينة',
        'rtl: شكل 2: صورة القلعة',
    ]);
    await sameAfterReopening(page);
});

test('a page that runs from the right: its first column and its line numbers are at the right', async ({
    page,
}) => {
    const line = 'هذه فقرة طويلة نكتبها كي تمتد على أكثر من سطر واحد في الصفحة، ونرى أين يبدأ كل سطر.';
    await blank(page);
    await type(page, line);
    await choose(page, 'Layout', 'Columns', /^Two$/);
    await keys(page, 'Control+Home');
    expect((await caret(page))!.x, 'the first column of a page as New makes it').toBeLessThan(400);
    await oneStep(page, async () => {
        await press(page, 'Layout', /^Page setup/i);
        const dialog = page.getByRole('dialog').last();
        await dialog.getByRole('radio', { name: /right-to-left/i }).click();
        await dialog.getByRole('button', { name: 'Apply' }).click();
        await settle(page);
    });
    expect((await caret(page))!.x, 'the first column').toBeGreaterThan(RIGHT - 6);
    await oneStep(page, () => choose(page, 'Layout', /Line numbers/i, 'Continuous'));
    expect((await span(page, 96, 200))[1], 'the line numbers').toBeGreaterThan(RIGHT + 10);
    expect(await xmlOf(page)).toMatch(/<w:lnNumType [^>]*\/>.*<w:bidi\/>.*<\/w:sectPr>/);
    await sameAfterReopening(page);
});
