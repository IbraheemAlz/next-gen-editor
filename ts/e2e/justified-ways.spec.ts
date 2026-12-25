import { test, expect, type Page } from '@playwright/test';
import {
    at,
    blank,
    file,
    keys,
    oneStep,
    open,
    place,
    sameAfterReopening,
    type,
    withPictures,
    xmlOf,
} from './helpers/arabic';
import { documentXml, protectionSettingsXml, storedDocx } from './helpers/docx';
import { boot, openTab, ribbonTool, settle, type RibbonTab } from './helpers/editor';
import { crash } from './helpers/event-log';
import { ar } from './helpers/interface-walk';
import { align, alignments, paragraphDialog } from './helpers/paragraph';
import { decide, reviewRows, setTracking } from './helpers/review';
import { block, caretRectAt, client, inCell, tbl } from './helpers/tables';

/* Issue #1271 — the ways to justify. Word fills a justified line with its
 * spaces, in Arabic as in Latin text; it draws letters out only where the
 * paragraph says so ("Justify Low", "Medium", "High"), and "Distributed" goes
 * from margin to margin in every line (read from its own PDFs:
 * `tools/layout-compare`, `justify-arabic` and `justify-strokes`).
 *
 * Real UI: the keys of an Arabic keyboard, the Paragraph dialog, the ribbon,
 * the mouse, File > Save and Open. How wide a word is, is how wide a selection
 * of it is drawn. */

test.use({ viewport: { width: 1280, height: 1000 } });

test.beforeEach(({ page }) => {
    test.setTimeout(180_000);
    return withPictures(page);
});

const TEXT =
    'تسلم الشركة المستندات المختصة للطرف الثاني قبل نهاية الشهر وفقا لما اتفق عليه الطرفان في العقد ' +
    'ويلتزم الطرف الأول بحفظ نسخة منها في سجلاته حتى نهاية مدة العقد المتفق عليها بين الطرفين';
/** Its seen and its teh join: the first joint Word draws out. */
const WORD = 'المستندات';

const WAYS = [
    ['Left', '', false],
    ['Justified', 'both', false],
    ['Distributed', 'distribute', false],
    ['Justify Low', 'lowKashida', true],
    ['Justify Medium', 'mediumKashida', true],
    ['Justify High', 'highKashida', true],
] as const;
const BUTTONS = ['Align end', 'Align center', 'Align start', 'Justify'] as const;

/** How wide `piece` of paragraph `n` stands on the page. */
async function width(page: Page, piece = WORD, text = TEXT, n = 0): Promise<number> {
    const box = await place(page, n, text, piece);
    return box.right - box.left;
}

/** The alignments of the document as they would be saved. */
const saved = (xml: string): string[] =>
    [...xml.matchAll(/<w:jc w:val="(\w+)"\/>/g)].map((m) => m[1]!);

/** The alignment buttons of the Home tab that are pressed, by their names in a right-to-left paragraph. */
async function pressed(page: Page): Promise<string[]> {
    await openTab(page, 'Home');
    const on: string[] = [];
    for (const name of BUTTONS) {
        const button = page.getByRole('button', { name, exact: true });
        if ((await button.getAttribute('aria-pressed')) === 'true') on.push(name);
    }
    return on;
}

test('the Paragraph dialog has the ways to justify; three of them draw letters out (#1271)', async ({
    page,
}) => {
    await blank(page);
    await type(page, TEXT);
    const plain = await width(page);

    const list = await alignments(page);
    await expect
        .poll(() => list.locator('option').allTextContents())
        .toEqual([
            'Left',
            'Centered',
            'Right',
            'Justified',
            'Distributed',
            'Justify Low',
            'Justify Medium',
            'Justify High',
        ]);
    await keys(page, 'Escape');

    for (const [name, jc, drawsOut] of WAYS) {
        await align(page, name);
        const now = await width(page);
        if (drawsOut) expect(now, name).toBeGreaterThan(plain + 1);
        else expect(Math.abs(now - plain), name).toBeLessThan(1);
        if (jc) expect(saved(await xmlOf(page)), name).toEqual([jc]);
        /* As in Word, no button is pressed for a way that has none. */
        expect(await pressed(page), name).toEqual(
            name === 'Justified' ? ['Justify'] : name === 'Left' ? ['Align end'] : [],
        );
        await expect(await alignments(page)).toHaveValue(
            await paragraphDialog(page).getByRole('option', { name, exact: true }).getAttribute('value') ?? '',
        );
        await paragraphDialog(page).getByRole('button', { name: 'Cancel' }).click();
    }

    /* Ctrl+J: justified like any other, the letters as they were. */
    await keys(page, 'Control+j');
    expect(saved(await xmlOf(page))).toEqual(['both']);
    expect(Math.abs((await width(page)) - plain)).toBeLessThan(1);
});

test('drawn-out letters are one undo step, the same after save, reopen and a crash (#1271)', async ({
    page,
}) => {
    await blank(page);
    await type(page, TEXT);
    const plain = await width(page);
    await oneStep(page, () => align(page, 'Justify High'));
    const drawn = await width(page);
    expect(drawn).toBeGreaterThan(plain + 3);
    await sameAfterReopening(page);
    expect(await width(page)).toBeCloseTo(drawn, 0);
    const before = await xmlOf(page);

    /* Typing goes on in the same way, and the strokes are no text. */
    await keys(page, 'Control+Home');
    await type(page, 'ثم ');
    await crash(page);
    expect(await xmlOf(page)).toContain('highKashida');
    const text = `ثم ${TEXT}`;
    expect(await width(page, WORD, text)).toBeGreaterThan(plain + 3);
    await keys(page, 'Control+Home');
    for (const seen of ['ث|م', 'ثم|', 'ثم |', 'ثم ت|']) {
        await keys(page, 'ArrowLeft');
        expect(await at(page, text)).toBe(`${seen}${text.slice(seen.length - 1)}`);
    }
    await keys(page, 'Control+z');
    expect(await xmlOf(page)).toBe(before);
});

test('Distributed spreads a line that did not wrap, and centres a lone Arabic word (#1271)', async ({
    page,
}) => {
    await blank(page);
    await type(page, 'Distributed');
    await keys(page, 'Enter');
    await type(page, 'المحاكم');
    await keys(page, 'Enter');
    await type(page, 'العقد الأول');
    const word = await width(page, 'المحاكم', 'المحاكم', 1);
    await keys(page, 'Control+a');
    await align(page, 'Distributed');
    expect(saved(await xmlOf(page))).toEqual(['distribute', 'distribute', 'distribute']);

    /* From margin to margin, every letter as far from the next. */
    const letters = [];
    for (const i of [0, 1, 4, 9, 10]) {
        letters.push(await caretRectAt(page, block(0), i));
    }
    const all = await place(page, 0, 'Distributed', 'Distributed');
    const step = letters[1]!.x - letters[0]!.x;
    expect(step).toBeGreaterThan(30);
    expect((letters[4]!.x - letters[3]!.x) / step).toBeGreaterThan(0.8);
    const two = await place(page, 2, 'العقد الأول', 'العقد الأول');
    expect(two.left).toBeCloseTo(all.left, 0);
    expect(two.right).toBeCloseTo(all.right, 0);

    const lone = await place(page, 1, 'المحاكم', 'المحاكم');
    expect(lone.right - lone.left).toBeCloseTo(word, 0);
    expect(lone.left - all.left).toBeCloseTo(all.right - lone.right, 0);
    expect(lone.left - all.left).toBeGreaterThan(50);

    /* A click between two letters puts the caret there. */
    const [a, b] = [letters[0]!, letters[1]!];
    const mouse = await client(page, b.x - 4, a.y + a.h / 2);
    await page.mouse.click(mouse.x, mouse.y);
    await settle(page);
    expect(await at(page, 'Distributed')).toBe('D|istributed');
});

const RTL = (text: string): string =>
    `<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t xml:space="preserve">${text}</w:t></w:r></w:p>`;

test('letters are drawn out in a table cell and in the header (#1271)', async ({ page }) => {
    await blank(page);
    await open(page, storedDocx(documentXml(RTL('قبل') + tbl([5000], [[RTL(TEXT)]]) + RTL('بعد'))));
    const cell = inCell(block(1), 0, 0);
    const bytes = (s: string): number => Buffer.byteLength(s, 'utf8');
    const from = bytes(TEXT.slice(0, TEXT.indexOf(WORD)));
    const wide = async (): Promise<number> => {
        const a = await caretRectAt(page, cell, from);
        const b = await caretRectAt(page, cell, from + bytes(WORD) - 2);
        expect(b.y, 'one line').toBe(a.y);
        return a.x - b.x;
    };
    const plain = await wide();
    const spot = await caretRectAt(page, cell, 2);
    const mouse = await client(page, spot.x, spot.y + spot.h / 2);
    await page.mouse.click(mouse.x, mouse.y);
    await settle(page);
    await align(page, 'Justify High');
    expect(await wide()).toBeGreaterThan(plain + 3);
    expect(saved(await xmlOf(page))).toEqual(['highKashida']);

    const top = await client(page, 0, 0);
    await page.mouse.dblclick(top.x + 300, top.y + 50);
    await expect(page.locator('.story-band')).toBeVisible();
    await type(page, TEXT);
    await align(page, 'Justify Medium');
    await expect(page.locator('.story-band')).toBeVisible();
    expect(saved((await file(page)).header1!)).toEqual(['mediumKashida']);
    await sameAfterReopening(page);
});

test('a recorded change names the way, and Reject gives the old one back (#1271)', async ({ page }) => {
    await blank(page);
    await type(page, TEXT);
    await keys(page, 'Control+j');
    const before = await xmlOf(page);
    await setTracking(page, true);
    await align(page, 'Justify Medium');
    expect(await xmlOf(page)).toContain('<w:pPrChange ');
    await expect(reviewRows(page)).toHaveCount(1);
    await expect(reviewRows(page)).toContainText('Justify Medium');
    await decide(reviewRows(page), 'Reject');
    await expect(reviewRows(page)).toHaveCount(0);
    await setTracking(page, false);
    expect(await xmlOf(page)).toBe(before);
});

test('a protected document shows the strokes and changes nothing (#1271)', async ({ page }) => {
    await blank(page);
    const kashida = RTL(TEXT).replace('<w:bidi/>', '<w:bidi/><w:jc w:val="highKashida"/>');
    await open(page, storedDocx(documentXml(RTL(TEXT) + kashida)));
    const [plain, drawn] = [await width(page), await width(page, WORD, TEXT, 1)];
    expect(drawn).toBeGreaterThan(plain + 3);
    const docx = storedDocx(documentXml(kashida), undefined, protectionSettingsXml('readOnly'));
    await open(page, docx);
    expect(await width(page)).toBeCloseTo(drawn, 0);
    const before = await xmlOf(page);
    await keys(page, 'Control+j');
    expect(await xmlOf(page)).toBe(before);
    await expect(await ribbonTool(page, 'Home', 'Paragraph options…')).toBeDisabled();
});

test('the list in Arabic (#1271)', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('nge.language', 'ar'));
    await boot(page);
    await open(page, storedDocx(documentXml(RTL(TEXT))));
    const words = [ar('Home'), ar('Paragraph options…')] as const;
    await (await ribbonTool(page, words[0] as RibbonTab, words[1])).click();
    const dialog = page.getByRole('dialog', { name: ar('Paragraph'), exact: true });
    const list = dialog.getByLabel(ar('Alignment'), { exact: true });
    const kinds = async () => (await list.locator('option').allTextContents()).slice(3);
    await expect
        .poll(kinds)
        .toEqual([
            'ضبط',
            'توزيع',
            'ضبط بكشيدة قصيرة',
            'ضبط بكشيدة متوسطة',
            'ضبط بكشيدة طويلة',
        ]);
    await list.selectOption('ضبط بكشيدة طويلة');
    await dialog.getByRole('button', { name: ar('OK'), exact: true }).click();
    await expect(dialog).toHaveCount(0);
    expect(saved(await xmlOf(page))).toEqual(['highKashida']);
});
