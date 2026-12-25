import { expect, test, type Locator, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { savedXml } from './helpers/outline';
import { decideAll, openThroughFileMenu, setTracking } from './helpers/review';

/* Issue #1040 - a cross-reference that shows the searched word twice. The
 * selection covers the whole field at either of them, so the pane and the page
 * have to say which one is meant: Enter goes to both, a click on a row and
 * Replace change the one that was clicked. */

const BOX = '.nge-navigation input[aria-label="Search in document"]';
const pane = (page: Page): Locator => page.locator('.nge-navigation');
const count = (page: Page): Locator => page.locator('.nge-navigation__count > p');
const rows = (page: Page): Locator => page.locator('.nge-navigation__rows .nge-navigation__row');
const current = (page: Page): Locator => page.locator('.nge-find-highlight--current');

const run = (text: string): string => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
const field = (text: string): string =>
    `<w:fldSimple w:instr=" REF pets \\h ">${run(text)}</w:fldSimple>`;

/** A line with the word once, one with a field that has it twice and with a
 *  third behind the field. */
const LATIN = {
    word: 'cat',
    with: 'dog',
    lines: [run('a cat here'), run('See ') + field('cat and cat') + run(' and a cat.')],
    after: ['a cat here', 'See cat and dog and a cat.'],
    rtl: false,
};
const ARABIC = {
    word: 'كتاب',
    with: 'قلم',
    lines: [run('هذا كتاب هنا'), run('انظر ') + field('كتاب وكتاب') + run(' أو كتاب.')],
    after: ['هذا كتاب هنا', 'انظر كتاب وقلم أو كتاب.'],
    rtl: true,
};

async function open(page: Page, text: typeof LATIN): Promise<void> {
    await boot(page);
    const props = text.rtl ? '<w:pPr><w:bidi/></w:pPr>' : '';
    const size = (line: string): string =>
        line.replaceAll('<w:r>', '<w:r><w:rPr><w:sz w:val="48"/><w:szCs w:val="48"/></w:rPr>');
    const body = text.lines.map((line) => `<w:p>${props}${size(line)}</w:p>`).join('');
    await openThroughFileMenu(page, storedDocx(documentXml(body)));
    await expect.poll(() => documentText(page)).toContain(text.after[0]);
}

const boxOf = async (of: Locator) => {
    await expect(of).toHaveCount(1);
    const box = await of.boundingBox();
    if (box === null) throw new Error('not on the page');
    return box;
};

/** What the selection covers of the one line it is in. */
async function selected(page: Page) {
    const all = page.locator('.selection-rect');
    await expect(all.first()).toBeVisible();
    return all.evaluateAll((rects) => {
        const boxes = rects.map((r) => r.getBoundingClientRect());
        const x = Math.min(...boxes.map((b) => b.left));
        return { x, width: Math.max(...boxes.map((b) => b.right)) - x };
    });
}

for (const text of [LATIN, ARABIC]) {
    test(`both matches in a field: ${text.word}`, async ({ page }) => {
        await open(page, text);
        await page.keyboard.press('ControlOrMeta+h');
        await expect(page.locator(BOX)).toBeFocused();
        await page.keyboard.type(text.word);
        await expect(count(page)).toHaveText('Result 1 of 4');
        await expect(current(page)).toHaveCount(0);

        /* Enter visits both, and the page shows which of the two it is. */
        await page.keyboard.press('Enter');
        await expect(count(page)).toHaveText('Result 2 of 4');
        const first = await boxOf(current(page));
        const whole = await selected(page);
        await page.keyboard.press('Enter');
        await expect(count(page)).toHaveText('Result 3 of 4');
        await expect
            .poll(async () => ((await boxOf(current(page))).x > first.x) !== text.rtl)
            .toBe(true);
        const second = await boxOf(current(page));
        expect(await selected(page)).toEqual(whole);
        for (const one of [first, second]) {
            expect(one.width).toBeLessThan(whole.width / 2);
            expect(one.x).toBeGreaterThan(whole.x - 2);
            expect(one.x + one.width).toBeLessThan(whole.x + whole.width + 2);
        }
        await page.keyboard.press('Enter');
        await expect(count(page)).toHaveText('Result 4 of 4');
        await expect(current(page)).toHaveCount(0);
        await page.keyboard.press('Shift+Enter');
        await expect(count(page)).toHaveText('Result 3 of 4');
        await expect(rows(page).nth(2)).toHaveAttribute('aria-current', 'true');

        /* The row that is clicked is the one Replace changes. */
        await rows(page).nth(0).click();
        await expect(count(page)).toHaveText('Result 1 of 4');
        await rows(page).nth(2).click();
        await expect(count(page)).toHaveText('Result 3 of 4');
        await expect(current(page)).toHaveCount(1);
        const before = await savedXml(page);
        await setTracking(page, true);
        await pane(page).getByRole('textbox', { name: 'Replace with' }).fill(text.with);
        await pane(page).getByRole('button', { name: 'Replace', exact: true }).click();
        await expect(count(page)).toHaveText('Result 3 of 3', { timeout: 20_000 });
        await settle(page);
        const recorded = await savedXml(page);
        expect(recorded.match(/<w:del /g)).toHaveLength(1);
        await decideAll(page, 'Reject');
        expect(await savedXml(page)).toBe(before);
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press('ControlOrMeta+z');
        await decideAll(page, 'Accept');
        await expect.poll(() => documentText(page)).toBe(text.after.join('\n'));
    });
}
