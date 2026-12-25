import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, burst, openTab, ribbonTool, settle, type BurstStep } from './helpers/editor';
import { bootWithoutSnapshots, crash } from './helpers/event-log';
import { protectionSettingsXml, readZipEntry } from './helpers/docx';
import { saveFile } from './helpers/files';
import { waitForImages } from './helpers/images';
import { outline, savedXml } from './helpers/outline';
import { REL, docxPackage, floatingPictureRun, pictureRun, png, sectPr } from './helpers/picture-docx';
import { PLACES, open, picture, pictureOf, pictureRel } from './helpers/picture-places';
import { decide, reviewRows, setTracking } from './helpers/review';
import { toldSelection, watchSelection } from './helpers/selection';
import { click as clickBox, handles, theBox } from './helpers/text-boxes';

/* Issue #1388 — a picture is selected from the text with the keys: a selection
 * that is exactly one picture (shape, chart, formula) is that object, with its
 * handles and its ribbon tab, and from there all that a mouse can do is done
 * with keys. Real keys only; `__dispatch` reads.
 *
 * Where the keys go on from in every story, live and replayed, is tested
 * natively (`object_by_keys_tests.rs`). */

/* Tall enough for a whole page: the footnote stands at its foot. */
test.use({ viewport: { width: 1280, height: 1600 } });
test.describe.configure({ timeout: 120_000 });

const run = (text: string, rpr = ''): string =>
    `<w:r>${rpr && `<w:rPr>${rpr}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r>`;
const line = (inside: string, ppr = ''): string =>
    `<w:p>${ppr && `<w:pPr>${ppr}</w:pPr>`}${inside}</w:p>`;
const arabic = (text: string): string => run(text, '<w:rtl/>');

const PICTURE = pictureRun('rId5');
/** "one ", the picture, " two"; the same in Arabic; a line behind them. */
const LTR = line(run('one ') + PICTURE + run(' two'));
const RTL = line(arabic('قبل ') + PICTURE + arabic(' بعد'), '<w:bidi/>');
const AFTER = line(run('after'));

const pictureDocx = (body: string, settings?: string): Uint8Array =>
    docxPackage({
        body: body + sectPr(1440),
        docRels: [
            pictureRel,
            ['rId6', `${REL}image`, 'media/image2.png'],
            ...(settings ? [['rId9', `${REL}settings`, 'settings.xml'] as [string, string, string]] : []),
        ],
        ...(settings ? { settings } : {}),
        media: [picture, ['word/media/image2.png', png(64, 32, [208, 32, 32])]],
    });

const highlight = (page: Page): Locator => page.locator('.selection-rect');
const tab = (page: Page, name: string): Locator => page.getByRole('tab', { name, exact: true });

/** The document `body`, and the caret in front of the picture of its first
 *  line, put there with the keys. */
async function start(
    page: Page,
    body: string,
    { settings, launch = boot, ahead = 4 }: {
        settings?: string;
        launch?: (page: Page) => Promise<void>;
        ahead?: number;
    } = {},
): Promise<void> {
    await launch(page);
    await open(page, pictureDocx(body, settings));
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < ahead; i++) await page.keyboard.press('ArrowRight');
    await settle(page);
    await watchSelection(page);
}

/** What the engine says is selected after `key`: as what, from byte to byte. */
async function after(page: Page, key: string): Promise<string> {
    await page.keyboard.press(key);
    const s = await toldSelection(page);
    return `${s.selection_kind.kind} ${s.range.start.offset}-${s.range.end.offset}`;
}

const openNow = async (page: Page, name: string): Promise<void> =>
    expect(tab(page, name)).toHaveAttribute('aria-selected', 'true');

/** The page shows a selected picture: its handles, no highlight, its tab. */
async function shown(page: Page, is: boolean): Promise<void> {
    await expect(handles(page)).toHaveCount(is ? 1 : 0);
    await expect(tab(page, 'Picture')).toHaveCount(is ? 1 : 0);
    if (is) await expect(highlight(page)).toHaveCount(0);
}

test('Shift and an arrow select the picture, and go on in the text', async ({ page }) => {
    await start(page, LTR + AFTER);
    expect(await after(page, 'Shift+ArrowRight')).toBe('OBJECT 4-7');
    await shown(page, true);
    expect(await after(page, 'Shift+ArrowRight')).toBe('LINEAR 4-8');
    await shown(page, false);
    await expect(highlight(page)).toHaveCount(1);
    expect(await after(page, 'Shift+ArrowLeft')).toBe('OBJECT 4-7');
    await shown(page, true);
    expect(await after(page, 'Shift+ArrowLeft')).toBe('LINEAR 4-4');
    await shown(page, false);

    /* From behind it. */
    expect(await after(page, 'ArrowRight')).toBe('LINEAR 7-7');
    expect(await after(page, 'Shift+ArrowLeft')).toBe('OBJECT 4-7');
    await shown(page, true);
    expect(await after(page, 'Shift+ArrowLeft')).toBe('LINEAR 3-7');
    expect(await after(page, 'Shift+ArrowRight')).toBe('OBJECT 4-7');

    /* Without Shift the caret is on the side of the key. */
    expect(await after(page, 'ArrowLeft')).toBe('LINEAR 4-4');
    await after(page, 'Shift+ArrowRight');
    expect(await after(page, 'ArrowRight')).toBe('LINEAR 7-7');

    /* Escape changes nothing: the letter goes behind the picture. */
    await after(page, 'Shift+ArrowLeft');
    expect(await after(page, 'Escape')).toBe('OBJECT 4-7');
    await shown(page, true);
    await page.keyboard.type('X');
    await settle(page);
    expect(outline(await savedXml(page))[0]).toBe('one [picture]X two');
});

/* As in Word for the web, for a key, a click and an insert alike. */
test('the Picture tab opens with the picture, but not over Review', async ({ page }) => {
    const by = (id: number, inside: string): string =>
        `<w:ins w:id="${id}" w:author="A" w:date="2026-12-25T01:00:00Z">${inside}</w:ins>`;
    await start(page, line(by(1, run('new ')) + run('old ') + by(2, PICTURE) + run(' end')) + AFTER, {
        ahead: 8,
    });
    await openNow(page, 'Home');
    /* At no moment is the new row empty: the page would jump under the pointer. */
    const tops = await page.evaluateHandle(() => {
        const top = () => document.querySelector('.editor-page')!.getBoundingClientRect().top;
        const seen = [top()];
        new MutationObserver(() => seen.push(top())).observe(
            document.querySelector('.nge-ribbon__panel')!,
            { subtree: true, attributeFilter: ['hidden'] },
        );
        return seen;
    });
    expect(await after(page, 'Shift+ArrowRight')).toBe('OBJECT 8-11');
    await openNow(page, 'Picture');
    const seen = await tops.jsonValue();
    expect(seen.length).toBeGreaterThan(1);
    expect(new Set(seen).size, `the page stays at ${seen}`).toBe(1);
    /* Another one is chosen: that one stays, until the picture is left. */
    await openTab(page, 'Layout');
    await settle(page);
    await openNow(page, 'Layout');
    await openTab(page, 'Picture');
    expect(await after(page, 'ArrowRight')).toBe('LINEAR 11-11');
    await openNow(page, 'Home');
    await expect(page.locator('textarea[data-nge-hidden-input]')).toBeFocused();

    /* Going through the changes: the buttons stay under the hand. */
    await page.keyboard.press('Control+Home');
    await toldSelection(page);
    await openTab(page, 'Review');
    const next = await ribbonTool(page, 'Review', 'Next change');
    await next.click();
    expect((await toldSelection(page)).selection_kind.kind).toBe('LINEAR');
    await next.click();
    expect((await toldSelection(page)).selection_kind.kind).toBe('OBJECT');
    await shown(page, true);
    await openNow(page, 'Review');
    await (await ribbonTool(page, 'Review', 'Accept and move to next')).click();
    await settle(page);
    await expect(handles(page)).toHaveCount(0);
    await openNow(page, 'Review');
    expect(outline(await savedXml(page))).toEqual(['new old [picture] end', 'after']);
});

/* The tab's row was measured before it was there: for a frame it was empty, and the
 * page jumped up under the pointer. */
test('the page stands still while the Picture tab opens', async ({ page }) => {
    await start(page, LTR + AFTER);
    await page.evaluate(() => {
        const heights: number[] = [];
        (window as any).__heights = heights;
        new ResizeObserver(([ribbon]) => heights.push(ribbon!.contentRect.height)).observe(
            document.querySelector('.nge-ribbon')!,
        );
    });
    for (let i = 0; i < 2; i++) {
        await after(page, 'Shift+ArrowRight');
        await openNow(page, 'Picture');
        await after(page, 'ArrowLeft');
        await openNow(page, 'Home');
    }
    expect(await page.evaluate(() => (window as any).__heights)).toHaveLength(1);
});

test('in Arabic text the arrows point the other way', async ({ page }) => {
    await start(page, RTL + AFTER, { ahead: 0 });
    /* From the start of the line, its right end, to the picture. */
    for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowLeft');
    expect(await after(page, 'Shift+ArrowLeft')).toBe('OBJECT 7-10');
    await shown(page, true);
    expect(await after(page, 'Shift+ArrowLeft')).toBe('LINEAR 7-11');
    expect(await after(page, 'Shift+ArrowRight')).toBe('OBJECT 7-10');
    expect(await after(page, 'ArrowRight'), 'in front of it, on its right').toBe('LINEAR 7-7');
    await after(page, 'Shift+ArrowLeft');
    expect(await after(page, 'ArrowLeft')).toBe('LINEAR 10-10');
    expect(await after(page, 'Shift+ArrowRight')).toBe('OBJECT 7-10');
    await shown(page, true);
});

/* The page has heard no answer when the next key comes. */
const take: BurstStep = { key: 'ArrowRight', shift: true };
const typed = (key: string): BurstStep => ({ key, types: key });
for (const [what, steps, first] of [
    ['a letter goes behind it', [take, typed('X')], 'one [picture]X two'],
    /* The second step takes the space behind it, and that is typed over too. */
    ['two steps, then a letter', [take, take, typed('X')], 'one Xtwo'],
    ['Delete', [take, { key: 'Delete' }], 'one  two'],
    ['Escape, then a letter', [take, { key: 'Escape' }, typed('X')], 'one [picture]X two'],
    ['back, then a letter', [take, { key: 'ArrowLeft' }, typed('X')], 'one X[picture] two'],
] as Array<[string, BurstStep[], string]>) {
    test(`keys pressed faster than the answers mean the same: ${what}`, async ({ page }) => {
        await start(page, LTR + AFTER);
        await burst(page, steps);
        await settle(page);
        expect(outline(await savedXml(page))).toEqual([first, 'after']);
    });
}

/** Presses `key` until the focus is on `target`. */
async function goTo(page: Page, key: string, target: Locator): Promise<void> {
    const there = () => target.evaluate((el) => el === document.activeElement);
    for (let i = 0; !(await there()); i++) {
        expect(i, `${key} leads there`).toBeLessThan(60);
        await page.keyboard.press(key);
    }
}

test('with the keys alone: the Picture tab, another picture, its width, its words', async ({
    page,
}) => {
    await start(page, LTR + AFTER);
    const chooser = page.waitForEvent('filechooser');
    await page.keyboard.press('Shift+ArrowRight');
    await shown(page, true);

    /* Into the ribbon, along its tabs, into the row. */
    await page.keyboard.press('Control+F6');
    await goTo(page, 'ArrowRight', tab(page, 'Picture'));
    await page.keyboard.press('Enter');
    const change = page.getByRole('button', { name: 'Change Picture', exact: true });
    await goTo(page, 'Tab', change);
    await page.keyboard.press('Enter');
    await (await chooser).setFiles({
        name: 'other.png',
        mimeType: 'image/png',
        buffer: Buffer.from(png(40, 40, [208, 32, 32])),
    });
    /* As wide as the one before it, as high as it is wide. */
    const height = async () => (await waitForImages(page, 1))[0]!.height_emu;
    const [was] = await waitForImages(page, 1);
    await expect.poll(height).toBe(was!.width_emu);
    await expect(handles(page), 'the picture stays selected').toHaveCount(1);
    await page.keyboard.press('Control+z');
    await expect.poll(height).toBe(was!.width_emu / 2);
    await expect(handles(page)).toHaveCount(1);

    /* The menu of the picture: its size, then what it is called. */
    await page.keyboard.press('Shift+F10');
    const row = (name: string): Locator => page.getByRole('menuitem', { name, exact: true });
    await goTo(page, 'ArrowDown', row('Size and Position…'));
    await page.keyboard.press('Enter');
    const size = page.getByRole('dialog', { name: 'Size and Position', exact: true });
    await expect(size.locator(':focus')).toHaveCount(1);
    await page.keyboard.press('Control+a');
    await page.keyboard.type('2');
    await page.keyboard.press('Enter');
    await expect(size).toHaveCount(0);
    await expect.poll(height).toBe(2 * 914_400);

    await page.keyboard.press('Shift+F10');
    await goTo(page, 'ArrowDown', row('Alt text…'));
    await page.keyboard.press('Enter');
    const words = page.getByRole('dialog', { name: 'Alt Text', exact: true });
    await expect(words.locator(':focus')).toHaveCount(1);
    await page.keyboard.type('A green field');
    await goTo(page, 'Tab', words.getByRole('button', { name: /^(OK|Save)$/ }));
    await page.keyboard.press('Enter');
    await expect(words).toHaveCount(0);
    await expect(handles(page)).toHaveCount(1);

    /* And back in the text, in front of the picture. */
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.type('!');
    await settle(page);
    const xml = await savedXml(page);
    expect(outline(xml)).toEqual(['one ![picture] two', 'after']);
    expect(xml).toMatch(/<wp:extent cx="\d+" cy="1828800"\/>/);
    expect(xml).toContain('descr="A green field"');
});

/** The keys that lead from the start of each place to its picture, and the one
 *  that selects it. */
const WAYS: Record<string, { go: (page: Page) => Promise<void>; take: string }> = {
    'a table cell': {
        go: async (page) => {
            await page.keyboard.press('Control+Home');
            await page.keyboard.press('ArrowDown');
            await page.keyboard.press('Tab');
            await page.keyboard.press('ArrowLeft');
        },
        take: 'Shift+ArrowRight',
    },
    'a header': { go: (page) => page.keyboard.press('Home'), take: 'Shift+ArrowRight' },
    'a footnote': { go: (page) => page.keyboard.press('End'), take: 'Shift+ArrowLeft' },
};

for (const place of PLACES.filter((p) => p.name in WAYS)) {
    test(`in ${place.name}: selected, deleted, brought back`, async ({ page }) => {
        await boot(page);
        await open(page, place.docx());
        await place.enter(page);
        const before = await pictureOf(page, place);
        const { go, take } = WAYS[place.name]!;
        await go(page);
        await settle(page);
        await shown(page, false);
        await page.keyboard.press(take);
        await settle(page);
        await shown(page, true);

        await page.keyboard.press('Delete');
        await waitForImages(page, 0);
        await shown(page, false);
        await page.keyboard.press('Control+z');
        expect((await pictureOf(page, place)).rect).toEqual(before.rect);
        await shown(page, true);
        await expect(page.getByRole('button', { name: 'Undo', exact: true })).toBeDisabled();
    });
}

/** A box on the page with `line` as its text. */
const boxOf = (line: string): string =>
    '<w:p><w:r><w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300" ' +
    'simplePos="0" relativeHeight="2" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">' +
    '<wp:simplePos x="0" y="0"/>' +
    '<wp:positionH relativeFrom="column"><wp:posOffset>914400</wp:posOffset></wp:positionH>' +
    '<wp:positionV relativeFrom="paragraph"><wp:posOffset>914400</wp:posOffset></wp:positionV>' +
    '<wp:extent cx="3657600" cy="2743200"/><wp:wrapSquare wrapText="bothSides"/>' +
    '<wp:docPr id="7" name="Text Box 1"/><a:graphic><a:graphicData ' +
    'uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">' +
    '<wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">' +
    '<wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/>' +
    '<a:ext cx="3657600" cy="2743200"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>' +
    `</wps:spPr><wps:txbx><w:txbxContent>${line}</w:txbxContent></wps:txbx><wps:bodyPr/>` +
    '</wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r></w:p>';

test('in a text box', async ({ page }) => {
    await start(page, boxOf(LTR) + AFTER, { ahead: 0 });
    /* Under its text, then to the picture. */
    await clickBox(page, await theBox(page), 0.5, 0.9);
    await page.keyboard.press('Home');
    for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowRight');
    expect(await after(page, 'Shift+ArrowRight')).toBe('OBJECT 4-7');
    await shown(page, true);
    expect(await after(page, 'Shift+ArrowRight')).toBe('LINEAR 4-8');
    expect(await after(page, 'Shift+ArrowLeft')).toBe('OBJECT 4-7');
    await page.keyboard.press('Delete');
    await waitForImages(page, 0);
    await page.keyboard.press('Control+z');
    await waitForImages(page, 1);
    await shown(page, true);
});

test('while changes are recorded: Delete is a record, and Reject takes it back exactly', async ({
    page,
}) => {
    await start(page, LTR + AFTER);
    const original = await savedXml(page);
    await setTracking(page, true);
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Shift+ArrowRight');
    await page.keyboard.press('Delete');
    const rows = reviewRows(page);
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toContainText('Deleted');
    await waitForImages(page, 1);
    await decide(rows.first(), 'Reject');
    await expect(rows).toHaveCount(0);
    const back = (await savedXml(page)).replace(/<w:trackRevisions\/>/, '');
    expect(back).toBe(original);
});

test('in a protected document it is selected and stays as it is', async ({ page }) => {
    await start(page, LTR + AFTER, { settings: protectionSettingsXml('readOnly') });
    await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
    await shown(page, true);
    await expect(handles(page)).toHaveAttribute('data-locked', 'true');
    await page.keyboard.press('Delete');
    await expect(page.locator('.nge-toast')).toContainText('protected');
    await waitForImages(page, 1);
    await expect(handles(page)).toHaveCount(1);
    await expect(await ribbonTool(page, 'Picture', 'Change Picture')).toBeDisabled();
});

test('after a crash it is selected as before, and the next key goes on from there', async ({
    page,
}) => {
    await start(page, LTR + AFTER, { launch: bootWithoutSnapshots });
    expect(await after(page, 'Shift+ArrowRight')).toBe('OBJECT 4-7');
    await crash(page);
    await shown(page, true);
    expect(await after(page, 'Shift+ArrowRight')).toBe('LINEAR 4-8');
    expect(await after(page, 'Shift+ArrowLeft')).toBe('OBJECT 4-7');
    /* Saved and opened again it is the same document. */
    const saved = await saveFile(page);
    expect(outline(readZipEntry(saved, 'word/document.xml'))).toEqual(['one [picture] two', 'after']);
});

test('a formula in the line: Shift and an arrow bring its tab', async ({ page }) => {
    const formula =
        '<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">' +
        '<m:r><m:t>x+1</m:t></m:r></m:oMath>';
    await boot(page);
    await open(page, pictureDocx(line(run('one ') + formula + run(' two')) + AFTER));
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowRight');
    await settle(page);
    await expect(tab(page, 'Equation')).toHaveCount(0);
    await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
    await expect(tab(page, 'Equation')).toHaveCount(1);
    await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
    await expect(tab(page, 'Equation')).toHaveCount(0);
});

/* It stands in no line: the arrows step over it, as in Word (#987). */
test('a picture the text flows around is not marked with the text', async ({ page }) => {
    const floating = floatingPictureRun('rId6', {
        x: 3_657_600,
        y: 914_400,
        cx: 914_400,
        cy: 914_400,
        id: 7,
    });
    await start(page, line(run('one ') + floating + run('two')) + AFTER);
    expect(await after(page, 'Shift+ArrowRight')).toMatch(/^LINEAR/);
    await expect(handles(page)).toHaveCount(0);
});
