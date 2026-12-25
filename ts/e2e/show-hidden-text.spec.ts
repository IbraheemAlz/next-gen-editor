import { expect, test, type Locator, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { copyKeys, count, flavours, pasteKeys, savedXml } from './helpers/clipboard';
import { crash } from './helpers/event-log';
import { documentXml, protectionSettingsXml, storedDocx } from './helpers/docx';
import { exportAs, newDocument, saveFile } from './helpers/files';
import { pixels } from './helpers/images';
import { toast } from './helpers/messages';
import { pdfPagePieces } from './helpers/pdf-text';
import { printedPdf, prints, recordPrints } from './helpers/print';
import { decideAll, setTracking } from './helpers/review';
import { block, caretRectsAt, client, openDocx, pickTableSize, type Rect } from './helpers/tables';

/* Issue #910 - hidden text on the screen: View > Hidden Text, or with the
 * formatting marks. While it shows, the keys and clicks treat it as text like
 * any other, and what is typed in it is hidden; a print, a PDF, an export and a
 * copy are without it as ever. That the page is then laid out as if nothing were
 * hidden is proven in `crates/engine-wasm`. */

const INPUT = 'textarea[data-nge-hidden-input]';
const MARKS_KEY = 'Control+Shift+KeyP';

const run = (text: string, rpr = ''): string =>
    `<w:r>${rpr && `<w:rPr>${rpr}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r>`;
const hidden = (text: string): string => run(text, '<w:vanish/>');
const para = (inner: string, ppr = ''): string =>
    `<w:p>${ppr && `<w:pPr>${ppr}</w:pPr>`}${inner}</w:p>`;
const GONE = '<w:rPr><w:vanish/></w:rPr>';
const BODY =
    para(run('one ') + hidden('SECRET ') + run('two')) +
    para(hidden('SECRET too'), GONE) +
    para(run('the end'));
const OFF = ['one two', 'the end'];
const ON = ['one SECRET two', 'SECRET too', 'the end'];

const button = (page: Page): Promise<Locator> => ribbonTool(page, 'View', 'Hidden Text');
const marks = (page: Page): Promise<Locator> => ribbonTool(page, 'View', 'Formatting Marks');
/** The paragraphs a screen reader reads: those of the page. */
const lines = (page: Page): Locator => page.locator('.a11y-mirror p');

async function open(page: Page, body = BODY, settings?: string): Promise<void> {
    await openDocx(page, 'hidden.docx', storedDocx(documentXml(body), undefined, settings));
    await expect(lines(page).last()).toHaveText('the end');
    await page.locator(INPUT).focus();
}

async function turn(page: Page, on: boolean): Promise<void> {
    const tool = await button(page);
    await tool.click();
    await expect(tool).toHaveAttribute('aria-pressed', String(on));
    await settle(page);
    await page.locator(INPUT).focus();
}

async function press(page: Page, key: string, times = 1): Promise<void> {
    for (let i = 0; i < times; i++) await page.keyboard.press(key);
}

/** The dark pixels below the letters between two carets of one line; a dot at
 *  either end may lie half under the caret. */
async function dotted(page: Page, from: Rect, to: Rect): Promise<number> {
    const points: Array<{ x: number; y: number }> = [];
    const [left, right] = [Math.min(from.x, to.x) + 2, Math.max(from.x, to.x) - 2];
    for (let y = Math.ceil(from.y + from.h * 0.84); y < from.y + from.h; y++) {
        for (let x = Math.ceil(left); x < right; x++) points.push({ x, y });
    }
    const colors = await pixels(page, points);
    return colors.filter((c) => c !== null && c[0] < 128).length;
}

test('the button shows it over dots, keys and clicks go into it, and off is as before', async ({
    page,
}) => {
    await boot(page);
    await open(page);
    await expect(lines(page)).toHaveText(OFF);
    const places = [0, 4, 11, 14].map((offset) => ({ steps: block(0), offset }));
    const plain = await caretRectsAt(page, places);

    await turn(page, true);
    await expect(lines(page)).toHaveText(ON);
    const [start, from, to, end] = (await caretRectsAt(page, places)) as [Rect, Rect, Rect, Rect];
    expect(to.x - from.x).toBeGreaterThan(50);
    expect(await dotted(page, from, to)).toBeGreaterThan(20);
    expect(await dotted(page, start, from)).toBe(0);
    expect(await dotted(page, to, end)).toBe(0);

    /* The arrows stop at its letters; Delete and Backspace take them. */
    await press(page, 'Control+Home');
    await press(page, 'ArrowRight', 5);
    await page.keyboard.type('x');
    await press(page, 'Delete');
    await expect(lines(page).first()).toHaveText('one SxCRET two');
    await press(page, 'Backspace');
    await expect(lines(page).first()).toHaveText('one SCRET two');
    await press(page, 'Control+z', 3);
    await expect(lines(page)).toHaveText(ON);
    /* The view is no step of its own. */
    await expect(page.getByRole('button', { name: 'Undo' }).first()).toBeDisabled();

    /* A click puts the caret into it. */
    const middle = await client(page, (from.x + to.x) / 2, from.y + from.h / 2);
    await page.mouse.click(middle.x, middle.y);
    await page.keyboard.type('#');
    await expect(lines(page).first()).toHaveText(/^one S[ECRT]*#[ECRT]+ two$/);
    await press(page, 'Control+z');
    await expect(lines(page).first()).toHaveText(ON[0]!);

    await turn(page, false);
    await expect(lines(page)).toHaveText(OFF);
    expect(await caretRectsAt(page, places)).toEqual(plain);
});

test('it shows with the formatting marks, and its button says so', async ({ page }) => {
    await boot(page);
    await open(page);
    await expect(await button(page)).toBeEnabled();
    await (await marks(page)).click();
    await expect(lines(page)).toHaveText(ON);
    const own = await button(page);
    await expect(own).toHaveAttribute('aria-pressed', 'true');
    await expect(own).toBeDisabled();
    await expect(own).toHaveAttribute('title', 'Hidden text shows with the formatting marks');

    await page.locator(INPUT).focus();
    await page.keyboard.press(MARKS_KEY);
    await expect(lines(page)).toHaveText(OFF);
    await expect(own).toBeEnabled();
    await expect(own).toHaveAttribute('aria-pressed', 'false');

    /* Its own choice is there again when the marks go. */
    await turn(page, true);
    await press(page, MARKS_KEY, 2);
    await expect(own).toBeEnabled();
    await expect(lines(page)).toHaveText(ON);
});

test('the browser keeps the choice, and the engine after a crash shows it too', async ({ page }) => {
    test.setTimeout(120_000);
    await boot(page);
    await open(page);
    await turn(page, true);
    await press(page, 'Control+Home');
    await press(page, 'ArrowRight', 5);
    await page.keyboard.type('x');
    await expect(lines(page).first()).toHaveText('one SxECRET two');
    await crash(page);
    await expect(lines(page)).toHaveText(['one SxECRET two', 'SECRET too', 'the end']);
    /* The caret is where it was: in text nobody sees elsewhere. */
    await page.locator(INPUT).focus();
    await page.keyboard.type('y');
    await expect(lines(page).first()).toHaveText('one SxyECRET two');
    expect(await savedXml(page)).toMatch(/<w:vanish\/>(?:(?!<w:r>)[^])*SxyECRET/);

    /* Another visit of the same browser. */
    await boot(page);
    await expect(await button(page)).toHaveAttribute('aria-pressed', 'true');
    await open(page);
    await expect(lines(page)).toHaveText(ON);
    await turn(page, false);
    await boot(page);
    await expect(await button(page)).toHaveAttribute('aria-pressed', 'false');
});

/** Hide what is selected, with the Font dialog. */
async function hideSelection(page: Page): Promise<void> {
    await (await ribbonTool(page, 'Home', /^Font dialog/)).click();
    const dialog = page.locator('.nge-font-dialog');
    await dialog.locator('[data-nge-field="hidden"]').check();
    await page.locator('.nge-dialog__footer button', { hasText: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
}

const PLACES: Array<{
    name: string;
    enter: (page: Page) => Promise<void>;
    part: string;
    word?: string;
}> = [
    {
        name: 'a table cell',
        enter: (page) => pickTableSize(page, 2, 2),
        part: 'word/document.xml',
    },
    {
        name: 'a header',
        enter: async (page) => {
            const card = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
            await page.mouse.dblclick(card.x + card.width / 2, card.y + 30);
        },
        part: 'word/header1.xml',
    },
    {
        name: 'a footnote',
        enter: async (page) => (await ribbonTool(page, 'References', 'Insert footnote')).click(),
        part: 'word/footnotes.xml',
    },
    {
        name: 'a text box',
        enter: async (page) => (await ribbonTool(page, 'Insert', 'Insert text box')).click(),
        part: 'word/document.xml',
    },
    {
        name: 'Arabic text',
        enter: async () => undefined,
        part: 'word/document.xml',
        word: 'كتاب',
    },
];

for (const { name, enter, part, word = 'SECRET' } of PLACES) {
    test(`what is typed among it is hidden with it: ${name}`, async ({ page }) => {
        const [before, after, letter] =
            word === 'SECRET' ? ['aa', 'bb', 'x'] : ['مرحبا', 'بيت', 'م'];
        await boot(page);
        await newDocument(page);
        await enter(page);
        await settle(page);
        await page.locator(INPUT).focus();
        await page.keyboard.type(before + word + after);
        const line = lines(page).filter({ hasText: before }).first();
        await expect(line).toContainText(before + word + after);
        /* Back over what was typed last: to the left, in Arabic to the right.
         * The caret takes a joined lam-alef in one step: no word here has one. */
        const [back, take] =
            word === 'SECRET' ? ['ArrowLeft', 'Shift+ArrowLeft'] : ['ArrowRight', 'Shift+ArrowRight'];
        await press(page, back, after.length);
        await press(page, take, word.length);
        await hideSelection(page);
        await expect(line).toContainText(before + after);

        await turn(page, true);
        await expect(line).toContainText(before + word + after);
        /* From the end of the line back into the word. */
        await press(page, 'End');
        await press(page, back, after.length + 2);
        await page.keyboard.type(letter);
        const typed = `${word.slice(0, -2)}${letter}${word.slice(-2)}`;
        await expect(line).toContainText(before + typed + after);
        expect(await savedXml(page, part)).toMatch(
            new RegExp(`<w:vanish/>(?:(?!<w:r>)[^])*${typed}`),
        );
        await turn(page, false);
        await expect(line).toContainText(before + after);
        await page.locator(INPUT).focus();
        await press(page, 'Control+z');
        await turn(page, true);
        await expect(line).toContainText(before + word + after);
    });
}

test('a print, an export and a copy are without it while it shows', async ({ context }) => {
    test.setTimeout(90_000);
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const page = await context.newPage();
    await recordPrints(page);
    await boot(page);
    await open(page);
    await turn(page, true);
    await page.keyboard.press('ControlOrMeta+p');
    await expect.poll(() => prints(page), { timeout: 60_000 }).toEqual({ page: 0, frames: 1 });
    const printed = pdfPagePieces((await printedPdf(page)).bytes).flat().join('');
    expect(printed).toContain('one');
    expect(printed).toContain('the end');
    expect(printed).not.toContain('SEC');
    for (const kind of ['Plain Text', 'HTML']) {
        const file = (await exportAs(page, kind)).toString('utf8');
        expect(file).toContain('two');
        expect(file).not.toContain('SECRET');
    }

    await page.locator(INPUT).focus();
    await press(page, 'Control+a');
    await copyKeys(page, 'one two');
    const all = Object.values(await flavours(page)).join('\n');
    expect(all).toContain('two');
    expect(all).not.toContain('SECRET');

    /* Cut and paste of nothing but hidden text moves it. */
    await press(page, 'Control+Home');
    await press(page, 'ArrowRight', 4);
    await press(page, 'Shift+ArrowRight', 7);
    await copyKeys(page, 'data-nge-copy', 'Control+x');
    await expect(lines(page).first()).toHaveText('one two');
    expect(Object.values(await flavours(page)).join('\n')).not.toContain('SECRET');
    await press(page, 'End');
    await pasteKeys(page);
    await expect(lines(page).first()).toHaveText('one twoSECRET ');
    expect(count(await savedXml(page), 'SECRET ')).toBe(2);
    await turn(page, false);
    await expect(lines(page).first()).toHaveText('one two');
});

test('review mode records what is typed in it; rejecting brings the file back', async ({ page }) => {
    await boot(page);
    await open(page);
    const original = await saveFile(page);
    await turn(page, true);
    await setTracking(page, true);
    await page.locator(INPUT).focus();
    await press(page, 'Control+Home');
    await press(page, 'ArrowRight', 6);
    await page.keyboard.type('new');
    await press(page, 'Delete');
    await expect(lines(page).first()).toHaveText('one SEnewCRET two');
    const recorded = await savedXml(page);
    expect(recorded).toContain('<w:ins ');
    expect(recorded).toContain('<w:del ');
    await decideAll(page, 'Reject');
    await (await ribbonTool(page, 'Review', 'Track changes')).click();
    await settle(page);
    await expect(lines(page)).toHaveText(ON);
    expect((await saveFile(page)).equals(original)).toBe(true);
});

test('a protected document shows it and keeps it', async ({ page }) => {
    await boot(page);
    await open(page, BODY, protectionSettingsXml('readOnly'));
    await turn(page, true);
    await expect(lines(page)).toHaveText(ON);
    await press(page, 'Control+Home');
    await press(page, 'ArrowRight', 5);
    await page.keyboard.type('x');
    await expect(toast(page)).toContainText(/protected/i);
    await expect(lines(page)).toHaveText(ON);
});
