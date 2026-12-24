import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, openTab, ribbonTool, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { crash } from './helpers/event-log';
import { saveFile } from './helpers/files';
import { decide, reviewRows, setTracking } from './helpers/review';
import { block, caretRectAt, client, drag, inCell, openDocx, p, tbl, type Step } from './helpers/tables';

/* Issue #1214 — the Paragraph dialog: what no control could set before (keep
 * with next, keep lines together, page break before, exact line spacing, the
 * outline level ...) for the paragraphs of the selection. Its parts and its
 * name on the ribbon are Word for the web's (24 December 2026).
 *
 * Real UI: a file through File > Open, clicks and drags on the page, the
 * ribbon, the keys of the dialog, File > Save. Evidence: what the boxes show,
 * the saved `word/document.xml`, and the page the caret stands on. */

test.use({ viewport: { width: 1280, height: 1000 } });

const INPUT = 'textarea[data-nge-hidden-input]';
const LETTER =
    '<w:sectPr><w:pgSz w:w="12240" w:h="15840"/>' +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>';

/** 8 pt below everything; a heading that holds on to what follows it, and a
 *  chapter that starts a page. */
const STYLES = stylesXml(
    '<w:docDefaults><w:pPrDefault><w:pPr><w:spacing w:after="160"/></w:pPr></w:pPrDefault></w:docDefaults>' +
        '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>' +
        '<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="240" w:after="0"/><w:jc w:val="center"/><w:outlineLvl w:val="0"/></w:pPr></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Chapter"><w:name w:val="Chapter"/><w:basedOn w:val="Normal"/>' +
        '<w:pPr><w:pageBreakBefore/></w:pPr></w:style>',
);
const HEADING = p('Heading words', '<w:pStyle w:val="Heading1"/>');
const PLAIN = p('Plain words');
const ARABIC =
    '<w:p><w:pPr><w:bidi/><w:spacing w:before="120" w:line="360" w:lineRule="exact"/>' +
    '<w:ind w:left="720" w:hanging="360"/></w:pPr>' +
    '<w:r><w:rPr><w:rtl/></w:rPr><w:t>كلمات عربية</w:t></w:r></w:p>';
const CHAPTER = p('Chapter words', '<w:pStyle w:val="Chapter"/>');

const docx = (body: string): Uint8Array => storedDocx(documentXml(`${body}${LETTER}`), STYLES);

async function open(page: Page, body: string): Promise<void> {
    await boot(page);
    await openDocx(page, 'paragraphs.docx', docx(body));
    await page.locator(INPUT).focus();
}

/** The caret into the paragraph at `steps`, by a real click. */
async function clickIn(page: Page, steps: Step[], offset = 2): Promise<void> {
    const at = await caretRectAt(page, steps, offset);
    const { x, y } = await client(page, at.x, at.y + at.h / 2);
    await page.mouse.click(x, y);
    await settle(page);
}

async function keys(page: Page, ...pressed: string[]): Promise<void> {
    for (const key of pressed) await page.keyboard.press(key);
    await settle(page);
}

const dialog = (page: Page): Locator => page.getByRole('dialog', { name: 'Paragraph', exact: true });
const box = (page: Page, name: string): Locator => dialog(page).getByLabel(name, { exact: true });

async function openDialog(page: Page): Promise<Locator> {
    await (await ribbonTool(page, 'Home', 'Paragraph options…')).click();
    await expect(dialog(page)).toBeVisible();
    return dialog(page);
}

async function ok(page: Page): Promise<void> {
    await dialog(page).getByRole('button', { name: 'OK' }).click();
    await expect(dialog(page)).toHaveCount(0);
    await settle(page);
}

const LISTS = ['Alignment', 'Direction', 'Outline level', 'Special', 'Line spacing'] as const;
const NUMBERS = ['Before text', 'After text', 'By', 'Before', 'After', 'At'] as const;
const TICKS = [
    "Don't add space between paragraphs of the same style",
    'Keep with next',
    'Widow/Orphan control',
    'Keep lines together',
    'Page break before',
    'Suppress line numbers',
    "Don't hyphenate",
] as const;

/** Everything the dialog shows: the chosen words, the numbers, and the ticks
 *  as '+', '-' and, half ticked, '?'. */
async function shown(page: Page): Promise<Record<string, string>> {
    const says: Record<string, string> = {};
    const tick = (el: Locator): Promise<string> =>
        el.evaluate((node) => {
            const at = node as HTMLInputElement;
            return at.indeterminate ? '?' : at.checked ? '+' : '-';
        });
    for (const name of LISTS) {
        says[name] = await box(page, name).evaluate(
            (el) => (el as HTMLSelectElement).selectedOptions[0]?.textContent ?? '',
        );
    }
    for (const name of NUMBERS) says[name] = await box(page, name).inputValue();
    for (const name of TICKS) says[name] = await tick(box(page, name));
    return says;
}

const PLAIN_SAYS = {
    Alignment: 'Left',
    Direction: 'Left to right',
    'Outline level': 'Body text',
    Special: '(none)',
    'Line spacing': 'Single',
    'Before text': '0',
    'After text': '0',
    By: '',
    Before: '0',
    After: '8',
    At: '',
    "Don't add space between paragraphs of the same style": '-',
    'Keep with next': '-',
    'Widow/Orphan control': '+',
    'Keep lines together': '-',
    'Page break before': '-',
    'Suppress line numbers': '-',
    "Don't hyphenate": '-',
};

const savedXml = async (page: Page): Promise<string> =>
    readZipEntry(new Uint8Array(await saveFile(page)), 'word/document.xml');

/** The saved `<w:pPr>` of every paragraph with text, '' for none. */
async function savedProps(page: Page): Promise<string[]> {
    const paragraphs = (await savedXml(page)).match(/<w:p[ >][\s\S]*?<\/w:p>/g) ?? [];
    return paragraphs.map((of) => /<w:pPr>([\s\S]*?)<\/w:pPr>/.exec(of)?.[1] ?? '');
}

/** The page the caret stands on. */
async function caretPage(page: Page): Promise<number> {
    await settle(page);
    return page.evaluate(() => {
        const card = document.querySelector('.editor-page .caret')?.closest<HTMLElement>('.editor-page');
        return Number(card?.dataset.pageIndex ?? -1);
    });
}

const undoButton = (page: Page): Locator => page.getByRole('button', { name: 'Undo', exact: true });
const changed = (page: Page): Promise<boolean> =>
    page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges as boolean);

test('the boxes show what each paragraph has, and OK without a change is none (#1214)', async ({
    page,
}) => {
    await open(page, HEADING + PLAIN + ARABIC);
    const before = await savedXml(page);

    await clickIn(page, block(0));
    await openDialog(page);
    expect(await shown(page)).toEqual({
        ...PLAIN_SAYS,
        Alignment: 'Centered',
        'Outline level': 'Level 1',
        Before: '12',
        After: '0',
        'Keep with next': '+',
        'Keep lines together': '+',
    });
    await ok(page);

    await clickIn(page, block(1));
    await openDialog(page);
    expect(await shown(page)).toEqual(PLAIN_SAYS);
    await ok(page);

    await clickIn(page, block(2));
    await openDialog(page);
    expect(await shown(page)).toEqual({
        ...PLAIN_SAYS,
        Alignment: 'Right',
        Direction: 'Right to left',
        'Before text': '0.5',
        Special: 'Hanging',
        By: '0.25',
        Before: '6',
        'Line spacing': 'Exactly',
        At: '18',
    });
    /* A number typed and put back is no change either. */
    await box(page, 'Before').fill('7');
    await box(page, 'Before').fill('6');
    await ok(page);

    await expect(undoButton(page)).toBeDisabled();
    expect(await changed(page)).toBe(false);
    expect(await savedXml(page)).toBe(before);
});

test('a heading at the foot of a page goes with the text below it (#1214)', async ({ page }) => {
    /* 27 lines of 24 pt fill a page; the heading is the last of them. */
    const exact = '<w:spacing w:after="0" w:line="480" w:lineRule="exact"/>';
    const lines = Array.from({ length: 26 }, (_, i) => p(`line ${i}`, exact)).join('');
    await open(page, lines + p('The heading', exact) + p('Its text', exact));
    const before = await savedXml(page);
    await clickIn(page, block(26));
    expect(await caretPage(page)).toBe(0);

    await openDialog(page);
    await box(page, 'Keep with next').check();
    await ok(page);
    expect(await caretPage(page)).toBe(1);
    const props = await savedProps(page);
    expect(props[26]).toBe(`<w:keepNext/>${exact}`);
    expect(props.filter((_, i) => i !== 26)).toEqual(Array(27).fill(exact));

    await undoButton(page).click();
    expect(await caretPage(page)).toBe(0);
    expect(await savedXml(page)).toBe(before);
    await expect(undoButton(page)).toBeDisabled();
});

test('"off" wins over a style that says on, also after the file is opened again (#1143)', async ({
    page,
}) => {
    await open(page, PLAIN + CHAPTER);
    await expect(page.locator('.editor-page[data-page-index]')).toHaveCount(2);
    await page.locator(INPUT).focus();
    await keys(page, 'Control+End');
    await openDialog(page);
    expect((await shown(page))['Page break before']).toBe('+');
    await box(page, 'Page break before').uncheck();
    await ok(page);
    await expect(page.locator('.editor-page[data-page-index]')).toHaveCount(1);
    const off = '<w:pStyle w:val="Chapter"/><w:pageBreakBefore w:val="0"/>';
    expect((await savedProps(page))[1]).toBe(off);

    const saved = await saveFile(page);
    await openDocx(page, 'again.docx', new Uint8Array(saved));
    await expect(page.locator('.editor-page[data-page-index]')).toHaveCount(1);
    await page.locator(INPUT).focus();
    await keys(page, 'Control+End');
    await openDialog(page);
    expect((await shown(page))['Page break before']).toBe('-');

    /* "The style's" is another answer than "off". */
    await dialog(page).getByRole('button', { name: "Use the style's settings" }).click();
    expect((await shown(page))['Page break before']).toBe('+');
    await ok(page);
    await expect(page.locator('.editor-page[data-page-index]')).toHaveCount(2);
    expect((await savedProps(page))[1]).toBe('<w:pStyle w:val="Chapter"/>');
});

test('paragraphs that differ: empty boxes, and only what is touched changes (#1214)', async ({
    page,
}) => {
    await open(page, HEADING + PLAIN + ARABIC);
    const before = await savedXml(page);
    await page.locator(INPUT).focus();
    await keys(page, 'Control+a');
    await openDialog(page);
    expect(await shown(page)).toEqual({
        ...PLAIN_SAYS,
        Alignment: '',
        Direction: '',
        'Outline level': '',
        'Before text': '',
        Special: '',
        By: '',
        Before: '',
        After: '',
        'Line spacing': '',
        At: '',
        'Keep with next': '?',
        'Keep lines together': '?',
    });
    await box(page, 'After').fill('6');
    await ok(page);
    expect(await savedProps(page)).toEqual([
        '<w:pStyle w:val="Heading1"/><w:spacing w:after="120"/>',
        '<w:spacing w:after="120"/>',
        '<w:bidi/><w:spacing w:before="120" w:after="120" w:line="360" w:lineRule="exact"/><w:ind w:left="720" w:hanging="360"/>',
    ]);
    await undoButton(page).click();
    expect(await savedXml(page)).toBe(before);
    await expect(undoButton(page)).toBeDisabled();

    /* The alignment is a side of the page, whichever way a paragraph reads. */
    await openDialog(page);
    await box(page, 'Alignment').selectOption('Right');
    await ok(page);
    const sides = (await savedProps(page)).map((of) => /<w:jc w:val="(\w+)"/.exec(of)?.[1]);
    expect(sides).toEqual(['right', 'right', undefined]);
});

test('Cancel, Escape, the cross and a click beside the dialog change nothing (#1214)', async ({
    page,
}) => {
    await open(page, PLAIN);
    const before = await savedXml(page);
    const ways: ((d: Locator) => Promise<void>)[] = [
        (d) => d.getByRole('button', { name: 'Cancel' }).click(),
        () => page.keyboard.press('Escape'),
        (d) => d.getByRole('button', { name: 'Close dialog' }).click(),
    ];
    const beside = () => page.mouse.click(5, 500);
    for (const leave of ways) {
        const d = await openDialog(page);
        await box(page, 'Before').fill('30');
        await box(page, 'Line spacing').selectOption('Double');
        /* A slip of the mouse throws away nothing that was typed (#1164). */
        await beside();
        await expect(box(page, 'Before')).toHaveValue('30');
        await leave(d);
        await expect(d).toHaveCount(0);
        /* What was typed is gone with it. */
        await openDialog(page);
        expect(await box(page, 'Before').inputValue()).toBe('0');
        await page.keyboard.press('Escape');
        await expect(page.locator(INPUT)).toBeFocused();
    }
    const untouched = await openDialog(page);
    await beside();
    await expect(untouched).toHaveCount(0);
    await expect(undoButton(page)).toBeDisabled();
    expect(await savedXml(page)).toBe(before);
});

/** Tab until the control called `name` has the focus. */
async function tabTo(page: Page, name: string): Promise<void> {
    const focused = () =>
        page.evaluate(() => {
            const el = document.activeElement;
            return el?.getAttribute('aria-label') ?? el?.textContent?.trim();
        });
    for (let i = 0; i < 60 && (await focused()) !== name; i++) await page.keyboard.press('Tab');
    expect(await focused()).toBe(name);
}

test('by the keyboard alone, there and back in the text (#1214)', async ({ page }) => {
    test.setTimeout(120_000);
    await open(page, PLAIN + ARABIC);
    await clickIn(page, block(0), 0);
    await keys(page, 'Shift+ArrowRight', 'Shift+ArrowRight');

    await keys(page, 'ControlOrMeta+F6');
    await tabTo(page, 'More paragraph options');
    await page.keyboard.press('Enter');
    await tabTo(page, 'Paragraph options…');
    await page.keyboard.press('Enter');
    await expect(box(page, 'Alignment')).toBeFocused();

    /* Tab goes round, through every box in the order they stand, and stays
       inside. */
    const passed: string[] = [];
    for (let i = 0; i < 40; i++) {
        const [name, inside] = await dialog(page).evaluate((el) => {
            const at = document.activeElement as HTMLElement;
            const said = at.getAttribute('aria-label') ?? at.closest('label, button')?.textContent;
            return [said?.trim() ?? '', el.contains(at)] as const;
        });
        expect(inside, `after ${passed.join(', ')}`).toBe(true);
        if (i > 0 && name === 'Alignment') break;
        passed.push(name);
        await page.keyboard.press('Tab');
    }
    expect(passed).toEqual([
        'Alignment',
        'Direction',
        'Outline level',
        'Before text',
        'After text',
        'Special',
        'By',
        'Before',
        'After',
        'Line spacing',
        'At',
        ...TICKS,
        "Use the style's settings",
        'Cancel',
        'OK',
        'Close dialog',
    ]);

    /* The arrows choose, Space ticks, Enter in a box is OK. */
    await page.keyboard.press('ArrowDown');
    expect(await box(page, 'Alignment').inputValue()).toBe('Center');
    await tabTo(page, 'At');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Space');
    await expect(box(page, 'Keep with next')).toBeChecked();
    await tabTo(page, 'Before');
    await page.keyboard.press('Enter');
    await expect(dialog(page)).toHaveCount(0);
    expect((await savedProps(page))[0]).toBe('<w:keepNext/><w:jc w:val="center"/>');

    /* The text has the focus again and the same letters selected. */
    await expect(page.locator(INPUT)).toBeFocused();
    await page.keyboard.type('X');
    await expect(page.locator('.a11y-mirror > p').first()).toHaveText('Xain words');
});

test('the last entry of the spacing menu opens it too (#1214)', async ({ page }) => {
    await open(page, PLAIN);
    await clickIn(page, block(0));
    await (await ribbonTool(page, 'Home', 'Line spacing')).click();
    await page.getByRole('menuitem', { name: 'Line spacing options…' }).click();
    await expect(dialog(page)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toHaveCount(0);
    await expect(page.locator(INPUT)).toBeFocused();
});

test('numbers as people type them, and a sentence for what is none (#1214)', async ({ page }) => {
    await open(page, PLAIN);
    const message = () => dialog(page).getByRole('alert');
    await openDialog(page);
    for (const [name, wrong, says] of [
        ['Before', 'abc', 'Before: type a number from 0 to 1584 pt.'],
        ['Before', '-5', 'Before: type a number from 0 to 1584 pt.'],
        ['After', '99999', 'After: type a number from 0 to 1584 pt.'],
        ['Before text', '99999', 'Before text: type a number from -22 to 22 inches.'],
    ] as const) {
        const old = await box(page, name).inputValue();
        await box(page, name).fill(wrong);
        await page.keyboard.press('Enter');
        await expect(message()).toHaveText(says);
        await expect(box(page, name)).toBeFocused();
        await box(page, name).fill(old);
        await expect(message()).toHaveText('');
    }
    await box(page, 'Line spacing').selectOption('Exactly');
    expect(await box(page, 'At').inputValue()).toBe('12');
    await box(page, 'At').fill('0');
    await dialog(page).getByRole('button', { name: 'OK' }).click();
    await expect(message()).toHaveText('Line spacing: type a number from 0.7 to 1584 pt.');
    await expect(box(page, 'At')).toBeFocused();
    await expect(undoButton(page)).toBeDisabled();

    await box(page, 'At').fill('١٨');
    await box(page, 'Before').fill('1,5');
    await box(page, 'After').fill('1 in');
    await box(page, 'Before text').fill('2 cm');
    await box(page, 'After text').fill('-0.5');
    /* A number beside "(none)" is a first line's. */
    await box(page, 'By').fill('0.25');
    expect(await box(page, 'Special').inputValue()).toBe('first');
    await ok(page);
    expect(await savedProps(page)).toEqual([
        '<w:spacing w:before="30" w:after="1440" w:line="360" w:lineRule="exact"/>' +
            '<w:ind w:left="1134" w:right="-720" w:firstLine="360"/>',
    ]);
    await undoButton(page).click();
    await expect(undoButton(page)).toBeDisabled();

    /* Multiples, in lines. */
    await openDialog(page);
    await box(page, 'At').fill('1.15');
    expect(await box(page, 'Line spacing').inputValue()).toBe('multiple');
    await ok(page);
    expect(await savedProps(page)).toEqual(['<w:spacing w:line="276" w:lineRule="auto"/>']);
});

test('in a header and over several cells of a table (#1214)', async ({ page }) => {
    const cells = [0, 1].map((r) => [0, 1].map((c) => p(`r${r}c${c}`)));
    await open(page, PLAIN + tbl([2400, 2400], cells) + PLAIN);
    const [a, b] = [
        await caretRectAt(page, inCell(block(1), 0, 0), 1),
        await caretRectAt(page, inCell(block(1), 1, 0), 1),
    ];
    await drag(page, { x: a.x, y: a.y + a.h / 2 }, { x: b.x, y: b.y + b.h / 2 });
    await openDialog(page);
    await box(page, 'Keep with next').check();
    await ok(page);
    const keep = '<w:keepNext/>';
    expect(await savedProps(page)).toEqual(['', keep, '', keep, '', '']);

    const top = await client(page, 0, 0);
    await page.mouse.dblclick(top.x + 300, top.y + 50);
    await expect(page.locator('.story-band')).toBeVisible();
    await page.keyboard.type('above');
    await openDialog(page);
    await box(page, 'Before').fill('9');
    await ok(page);
    await expect(page.locator('.story-band')).toBeVisible();
    const saved = new Uint8Array(await saveFile(page));
    const header = readZipEntry(saved, 'word/header1.xml');
    expect(header).toContain('<w:spacing w:before="180"/>');
});

test('the engine stops while the dialog is open: OK then changes these paragraphs (#1214)', async ({
    page,
}) => {
    await open(page, PLAIN + HEADING + PLAIN);
    await clickIn(page, block(1));
    await openDialog(page);
    await box(page, 'Before').fill('3');
    await crash(page);
    await settle(page);
    await expect(dialog(page)).toBeVisible();
    await ok(page);
    expect(await savedProps(page)).toEqual([
        '',
        '<w:pStyle w:val="Heading1"/><w:spacing w:before="60"/>',
        '',
    ]);
    await undoButton(page).click();
    expect(await savedProps(page)).toEqual(['', '<w:pStyle w:val="Heading1"/>', '']);
});

test('in review mode it is a recorded change, and Reject gives the paragraph back (#1214)', async ({
    page,
}) => {
    await open(page, HEADING + ARABIC);
    const before = await savedXml(page);
    await setTracking(page, true);
    await page.locator(INPUT).focus();
    await keys(page, 'Control+a');
    await openDialog(page);
    await box(page, 'Before').fill('3');
    await box(page, 'Alignment').selectOption('Justify');
    await box(page, 'Keep with next').uncheck();
    await ok(page);
    /* One card for the change of both paragraphs. */
    await expect(reviewRows(page)).toHaveCount(1);
    await expect(reviewRows(page).first()).toContainText('Paragraph formatted');
    const marked = await savedXml(page);
    expect(marked.match(/<w:pPrChange /g)).toHaveLength(2);
    await decide(reviewRows(page).first(), 'Reject');
    await expect(reviewRows(page)).toHaveCount(0);
    expect(await savedXml(page)).toBe(before);
});

test('it fits a small window, twice as large too (#1214)', async ({ page }) => {
    await open(page, PLAIN);
    for (const [width, height] of [
        [900, 600],
        [640, 400],
    ] as const) {
        await page.setViewportSize({ width, height });
        const d = await openDialog(page);
        const at = (await d.boundingBox())!;
        expect(at.x).toBeGreaterThanOrEqual(0);
        expect(at.y).toBeGreaterThanOrEqual(0);
        expect(at.x + at.width).toBeLessThanOrEqual(width);
        expect(at.y + at.height).toBeLessThanOrEqual(height);
        const body = d.locator('.nge-dialog__body');
        expect(await body.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
        /* Its last box can be reached, and OK is always there. */
        await box(page, 'At').fill('2');
        await expect(d.getByRole('button', { name: 'OK' })).toBeInViewport({ ratio: 1 });
        await page.keyboard.press('Escape');
        await expect(d).toHaveCount(0);
    }
});
