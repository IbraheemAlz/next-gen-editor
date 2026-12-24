/* Issues #1185 / #1167 — the menu of the right mouse button on a page, of the
 * Menu key and of Shift+F10: what it offers at which place, that each row does
 * it there, and that the keys are the document's again afterwards. Real mouse
 * and keyboard; `__dispatch` only finds the place of a character. */
import { test, expect, type Locator, type Page } from '@playwright/test';
import { protectionSettingsXml } from './helpers/docx';
import { boot, burst, documentText, openTab, ribbonTool, settle } from './helpers/editor';
import { clipboardText, copied } from './helpers/clipboard';
import { clickRect, images, waitForImages } from './helpers/images';
import { Walk } from './helpers/interface-walk';
import { shownMarkers } from './helpers/lists';
import { docxPackage, NS, REL, XML, pictureRun, png, type Rel } from './helpers/picture-docx';
import { PLACES, selectIn } from './helpers/picture-places';
import { replyTo } from './helpers/replies';
import { reviewRows, setTracking } from './helpers/review';
import { block, caretRectAt, client, inCell, openDocx, p, type Step } from './helpers/tables';

test.use({ viewport: { width: 1280, height: 1300 } });
/* Many steps each: a busy machine needs more than the usual 30 s. */
test.describe.configure({ timeout: 90_000 });

const INPUT = 'textarea[data-nge-hidden-input]';

const run = (text: string, rpr = ''): string =>
    `<w:r>${rpr}<w:t xml:space="preserve">${text}</w:t></w:r>`;
const mark = (kind: string): string => `<w:r><w:fldChar w:fldCharType="${kind}"/></w:r>`;
const field = (code: string, shown: string): string =>
    `${mark('begin')}<w:r><w:instrText xml:space="preserve"> ${code} </w:instrText></w:r>` +
    `${mark('separate')}${run(shown)}${mark('end')}`;
const inserted = (id: number, text: string): string =>
    `<w:ins w:id="${id}" w:author="Ada" w:date="2026-01-02T03:04:00Z">${run(text)}</w:ins>`;
const item = (text: string): string =>
    p(text, '<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>');
const NUMBERING =
    `${XML}<w:numbering ${NS}><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/>` +
    '<w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr>' +
    '</w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>';
const cell = (text: string): string =>
    `<w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>${p(text)}</w:tc>`;
const TABLE =
    '<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/>' +
    `<w:gridCol w:w="4000"/></w:tblGrid><w:tr>${cell('A1')}${cell('B1')}</w:tr>` +
    `<w:tr>${cell('A2')}${cell('B2')}</w:tr></w:tbl>`;

/** Where each kind of place is in the document of {@link open}. */
const PLAIN = 0;
const LINK = 1;
const FIELD = 2;
const CHANGES = 3;
const LIST = 4;
const ARABIC = 7;
const PICTURE = 8;
const TABLE_AT = 9;
const BODY = [
    p('Plain words to look at'),
    `<w:p>${run('Read the ')}${field('HYPERLINK "https://example.com/manual"', 'manual')}${run(' today')}</w:p>`,
    `<w:p>${run('This is page ')}${field('PAGE', '7')}${run('.')}</w:p>`,
    `<w:p>${run('One ')}${inserted(90, 'new ')}${run('word, ')}${inserted(91, 'another ')}${run('here')}</w:p>`,
    item('First'),
    item('Second'),
    item('Third'),
    `<w:p><w:pPr><w:bidi/></w:pPr>${run('هذه كلمات عربية للتجربة', '<w:rPr><w:rtl/></w:rPr>')}</w:p>`,
    `<w:p>${pictureRun('rId5')}</w:p>`,
    TABLE,
    p('The end'),
].join('');
const SECTION =
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" ' +
    'w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>';

async function open(page: Page, body = BODY, settings?: string): Promise<void> {
    await boot(page);
    const rels: Rel[] = [
        ['rId5', `${REL}image`, 'media/image1.png'],
        ['rId6', `${REL}numbering`, 'numbering.xml'],
        ...(settings === undefined ? [] : ([['rId7', `${REL}settings`, 'settings.xml']] as Rel[])),
    ];
    const docx = docxPackage({
        body: body + SECTION,
        docRels: rels,
        numbering: NUMBERING,
        media: [['word/media/image1.png', png(64, 32, [32, 176, 64])]],
        ...(settings === undefined ? {} : { settings }),
    });
    await openDocx(page, 'menu.docx', docx);
    await settle(page);
}

/** Client px inside the character behind `offset`; the caret goes back to the
 *  start of the document, so whatever is there later the mouse did. */
async function at(page: Page, steps: Step[], offset = 1): Promise<{ x: number; y: number }> {
    const r = await caretRectAt(page, steps, offset);
    await caretRectAt(page, block(0));
    await settle(page);
    const arabic = JSON.stringify(steps) === JSON.stringify(block(ARABIC));
    return client(page, r.x + (arabic ? -2 : 2), r.y + r.h / 2);
}

async function rightClick(page: Page, steps: Step[], offset = 1): Promise<void> {
    const to = await at(page, steps, offset);
    await page.mouse.click(to.x, to.y, { button: 'right' });
    await expect(menu(page)).toBeVisible();
}

const menu = (page: Page): Locator => page.getByRole('menu', { name: 'Page menu' });
const row = (page: Page, name: string | RegExp): Locator =>
    menu(page).locator('.nge-menu__item').filter({ hasText: name });
/** What the rows say, without their keys; a line between two groups is `-`. */
const rows = (page: Page): Promise<string[]> =>
    menu(page)
        .locator(':scope > li')
        .evaluateAll((els) =>
            els.map((li) => {
                if (li.getAttribute('role') === 'separator') return '-';
                const own = li.querySelector('button')!.cloneNode(true) as HTMLElement;
                own.querySelector('kbd')?.remove();
                return own.textContent!.trim();
            }),
        );
/** Paste, not "Paste as text only": its key follows at once. */
const PASTE = /^Paste\s*(Ctrl|⌘)/;
const CLIPBOARD = ['Cut', 'Copy', 'Paste', 'Paste as text only', '-'];
const TEXT = [...CLIPBOARD, 'Font…', 'Link…', 'New Comment'];
const paragraph = async (page: Page, idx: number): Promise<string> =>
    (await documentText(page)).split('\n')[idx]!;

test('on text: the caret goes there, the rows are the text\'s, and typing goes on in the page', async ({
    page,
}) => {
    await open(page);
    await rightClick(page, block(PLAIN), 9);
    expect(await rows(page)).toEqual(TEXT);
    /* No row is chosen before the user chooses one. */
    await expect(menu(page)).toBeFocused();
    for (const name of [/^Cut/, /^Copy/]) {
        await expect(row(page, name)).toBeDisabled();
        await expect(row(page, name)).toHaveAttribute('title', 'Select text or a picture first');
    }
    await page.keyboard.press('Escape');
    await expect(menu(page)).toHaveCount(0);
    await page.keyboard.type('X');
    expect(await paragraph(page, PLAIN)).toBe('Plain worXds to look at');

    /* A press beside it closes it and is an ordinary click there. */
    await rightClick(page, block(PLAIN), 9);
    const other = await client(page, 200, 1000);
    await page.mouse.click(other.x, other.y);
    await expect(menu(page)).toHaveCount(0);

    /* Its dialogs are the ones of the ribbon, and give the keys back too. */
    await rightClick(page, block(PLAIN), 2);
    await row(page, 'Font…').click();
    const font = page.getByRole('dialog', { name: 'Font' });
    await expect(font).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(font).toHaveCount(0);
    await page.keyboard.type('Y');
    expect(await paragraph(page, PLAIN)).toBe('PlYain worXds to look at');
});

test('a press in the selection keeps it: Cut, and Paste where one clicks next', async ({
    page,
    context,
}) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await open(page);
    const inWord = await at(page, block(PLAIN), 8);
    await caretRectAt(page, block(PLAIN), 6);
    await page.locator(INPUT).focus();
    for (let i = 0; i < 6; i++) await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
    await page.mouse.click(inWord.x, inWord.y, { button: 'right' });
    const taken = await copied(page, () => row(page, /^Cut/).click());
    expect(taken['text/plain']).toBe('words ');
    await settle(page);
    expect(await paragraph(page, PLAIN)).toBe('Plain to look at');

    await rightClick(page, block(CHANGES), 4);
    await replyTo(page, ['PASTE_PLAIN'], () => row(page, 'Paste as text only').click());
    expect(await paragraph(page, CHANGES)).toContain('One words new');
    await rightClick(page, block(PLAIN), 0);
    await replyTo(page, ['PASTE_HTML', 'PASTE_PLAIN'], () => row(page, PASTE).click());
    expect(await paragraph(page, PLAIN)).toBe('words Plain to look at');
    await page.locator(INPUT).press('Control+z');
    expect(await paragraph(page, PLAIN)).toBe('Plain to look at');
});

test('on a link: open it, copy its address, change it, take it away', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await page.addInitScript(() => {
        window.open = (...to) => {
            (window as any).__opened = to;
            return null;
        };
    });
    await open(page);
    await rightClick(page, block(LINK), 11);
    expect(await rows(page)).toEqual([
        ...CLIPBOARD,
        'Font…',
        'New Comment',
        '-',
        'Open link',
        'Edit link…',
        'Remove link',
        'Copy link address',
    ]);
    await row(page, 'Open link').click();
    expect(await page.evaluate(() => (window as any).__opened)).toEqual([
        'https://example.com/manual',
        '_blank',
        'noopener,noreferrer',
    ]);

    await rightClick(page, block(LINK), 11);
    await copied(page, () => row(page, 'Copy link address').click());
    expect(await clipboardText(page)).toBe('https://example.com/manual');

    await rightClick(page, block(LINK), 11);
    await row(page, 'Edit link…').click();
    const dialog = page.getByRole('dialog', { name: 'Link', exact: true });
    await expect(dialog.getByRole('textbox', { name: 'Address' })).toHaveValue(
        'https://example.com/manual',
    );
    await page.keyboard.press('Escape');

    await rightClick(page, block(LINK), 11);
    await row(page, 'Remove link').click();
    await rightClick(page, block(LINK), 11);
    expect(await rows(page)).toEqual(TEXT);
    expect(await page.evaluate(() => (window as any).__opened.length)).toBe(3);
});

test('on a picture: it is selected, and the rows are the picture\'s', async ({ page }) => {
    await open(page);
    const [picture] = await waitForImages(page, 1);
    await clickRect(page, picture!.rect, { button: 'right' });
    await expect(page.locator('.image-handles')).toBeVisible();
    await expect
        .poll(() => rows(page))
        .toEqual([
            ...CLIPBOARD,
            'Link…',
            'New Comment',
            '-',
            'Change picture…',
            'Wrap Text',
            'Alt text…',
            'Size and Position…',
            'Crop',
        ]);
    await expect(row(page, /^Copy/)).toBeEnabled();

    /* The keys: the letter of a row, and the arrow into its list. */
    await page.keyboard.press('w');
    await expect(row(page, 'Wrap Text')).toBeFocused();
    await page.keyboard.press('ArrowRight');
    const square = page.getByRole('menuitemradio', { name: 'Square' });
    await expect(square).toBeInViewport({ ratio: 1 });
    await square.click();
    await expect(menu(page)).toHaveCount(0);
    await expect.poll(async () => (await images(page))[0]!.floating).toBe(true);

    for (const [name, dialog] of [
        ['Alt text…', 'Alt Text'],
        ['Size and Position…', 'Size and Position'],
    ] as const) {
        await clickRect(page, (await images(page))[0]!.rect, { button: 'right' });
        await row(page, name).click();
        const box = page.getByRole('dialog', { name: dialog, exact: true });
        await expect(box.locator(':focus')).toHaveCount(1);
        await page.keyboard.press('Escape');
        await expect(page.locator('.nge-dialog')).toHaveCount(0);
        await expect(page.locator('.image-handles')).toBeVisible();
    }

    await clickRect(page, (await images(page))[0]!.rect, { button: 'right' });
    await row(page, 'Crop').click();
    await expect(page.locator('.image-crop')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('.image-crop')).toHaveCount(0);

    /* Shift+F10 opens it at the picture. */
    await page.keyboard.press('Shift+F10');
    await expect(row(page, 'Wrap Text')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(menu(page)).toHaveCount(0);
    await expect(page.locator('.image-handles')).toBeVisible();
});

test('on a tracked change: Accept and Reject are about that one', async ({ page }) => {
    await open(page);
    await expect(reviewRows(page)).toHaveCount(2);
    await rightClick(page, block(CHANGES), 6);
    expect(await rows(page)).toEqual([...TEXT, '-', 'Accept change', 'Reject change']);
    await row(page, 'Accept change').click();
    await expect(reviewRows(page)).toHaveCount(1);
    expect(await paragraph(page, CHANGES)).toBe('One new word, another here');

    await rightClick(page, block(CHANGES), 17);
    await row(page, 'Reject change').click();
    await expect(reviewRows(page)).toHaveCount(0);
    expect(await paragraph(page, CHANGES)).toBe('One new word, here');
    await page.locator(INPUT).press('Control+z');
    await expect(reviewRows(page)).toHaveCount(1);
});

test('in a numbered list: start again, and go on with the one before', async ({ page }) => {
    await open(page);
    const numbers = async () => {
        await settle(page);
        return (await shownMarkers(page)).slice(LIST, LIST + 3).map((line) => line.marker);
    };
    const restart = row(page, 'Restart at 1');
    const resume = row(page, 'Continue numbering');

    await rightClick(page, block(LIST), 2);
    expect(await rows(page)).toEqual([...TEXT, '-', 'Restart at 1', 'Continue numbering']);
    await expect(restart).toBeDisabled();
    await expect(restart).toHaveAttribute('title', 'The numbers start here already');
    await expect(resume).toBeDisabled();
    await expect(resume).toHaveAttribute('title', /no list before this one/);
    await page.keyboard.press('Escape');

    await rightClick(page, block(LIST + 1), 2);
    await expect(resume).toBeDisabled();
    await restart.click();
    expect(await numbers()).toEqual(['1.', '1.', '2.']);

    await rightClick(page, block(LIST + 1), 2);
    await expect(restart).toBeDisabled();
    await resume.click();
    expect(await numbers()).toEqual(['1.', '2.', '3.']);
});

test('on a field: bring it up to date, show the codes', async ({ page }) => {
    await open(page);
    await rightClick(page, block(FIELD), 13);
    expect(await rows(page)).toEqual([...TEXT, '-', 'Update fields', 'Show field codes']);
    await row(page, 'Update fields').click();
    await expect.poll(() => paragraph(page, FIELD)).toBe('This is page 1.');

    /* The code is longer than its result: the full stop behind it moves. */
    const end = async () => (await caretRectAt(page, block(FIELD), 14)).x;
    const result = await end();
    await rightClick(page, block(FIELD), 13);
    await row(page, 'Show field codes').click();
    await settle(page);
    expect(await end()).toBeGreaterThan(result + 20);
    await rightClick(page, block(FIELD), 14);
    await expect(row(page, 'Show field codes')).toHaveAttribute('aria-checked', 'true');
    await row(page, 'Show field codes').click();
    await settle(page);
    expect(await end()).toBe(result);
});

test('in a table of contents: its own row brings it up to date', async ({ page }) => {
    const entry = (to: string, text: string): string =>
        `<w:hyperlink w:anchor="${to}">${run(text)}<w:r><w:tab/></w:r>${run('9')}</w:hyperlink>`;
    await open(
        page,
        `<w:p><w:pPr><w:pStyle w:val="TOC1"/></w:pPr>${mark('begin')}<w:r><w:instrText ` +
            `xml:space="preserve"> TOC \\o "1-3" \\h \\z \\u </w:instrText></w:r>${mark('separate')}` +
            `${entry('_Toc1', 'Old name')}${mark('end')}</w:p>` +
            '<w:p><w:pPr><w:pStyle w:val="Heading1"/><w:outlineLvl w:val="0"/></w:pPr>' +
            `<w:bookmarkStart w:id="0" w:name="_Toc1"/>${run('Alpha')}<w:bookmarkEnd w:id="0"/></w:p>`,
    );
    expect(await paragraph(page, 0)).toBe('Old name\t9');
    await rightClick(page, block(0), 3);
    expect(await rows(page)).toEqual([
        ...CLIPBOARD,
        'Font…',
        'New Comment',
        '-',
        'Go to the linked place',
        '-',
        'Update table of contents',
    ]);
    await row(page, 'Update table of contents').click();
    await settle(page);
    expect(await paragraph(page, 0)).toBe('Alpha\t1');
});

test('on the reference of a note: into the note, and back behind the reference', async ({ page }) => {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('one');
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    await page.keyboard.type('its words');
    await page.keyboard.press('Escape');
    await settle(page);
    /* The caret is right behind the reference. */
    const mark = (await page.locator('.caret').boundingBox())!;
    await page.keyboard.type(' two');
    await settle(page);
    const note = page.locator('.a11y-mirror [role="doc-footnote"]');

    await page.mouse.click(mark.x - 2, mark.y + mark.height / 2, { button: 'right' });
    await expect(row(page, 'Go to the note')).toBeVisible();
    expect((await rows(page)).slice(-3)).toEqual(['-', 'Go to the note', 'Convert to endnote']);
    await row(page, 'Go to the note').click();
    await page.keyboard.type('In ');
    await expect(note).toContainText('In its words');
    await page.keyboard.press('Shift+F10');
    await page.keyboard.press('b');
    await expect(row(page, 'Back to the text')).toBeFocused();
    await page.keyboard.press('Enter');
    await page.keyboard.type('!');
    const line = page.locator('.a11y-mirror p').first();
    await expect(line).toHaveText(/^one1?! two$/);

    /* With the keys alone, from in front of it; and nowhere else. */
    await page.keyboard.press('Shift+F10');
    await expect(menu(page)).toBeVisible();
    await expect(row(page, 'Go to the note')).toHaveCount(0);
    await page.keyboard.press('Escape');
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('Shift+F10');
    await page.keyboard.press('g');
    await expect(row(page, 'Go to the note')).toBeFocused();
    await page.keyboard.press('Enter');
    await page.keyboard.type('and ');
    await expect(note).toContainText('and In its words');
});

test('in an Arabic line the keys find the reference beside the caret too', async ({ page }) => {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.insertText('كلمة');
    await expect(page.locator('.a11y-mirror p').first()).toHaveAttribute('dir', 'rtl');
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    await page.keyboard.type('its words');
    await page.keyboard.press('Escape');
    await settle(page);
    /* Behind it: the mark stands on the caret's right. */
    await page.keyboard.press('Shift+F10');
    await page.keyboard.press('g');
    await expect(row(page, 'Go to the note')).toBeFocused();
    await page.keyboard.press('Enter');
    await page.keyboard.type('In ');
    await expect(page.locator('.a11y-mirror [role="doc-footnote"]')).toContainText('In its words');
});

test('in a table: its rows stand below the text\'s, all of them in the window', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await open(page, TABLE + p('The end'));
    await rightClick(page, inCell(block(0), 0, 1), 1);
    const shown = await rows(page);
    expect(shown.slice(0, TEXT.length)).toEqual(TEXT);
    expect(shown.slice(TEXT.length)).toEqual([
        ...['-', 'Insert row above', 'Insert row below', 'Delete row'],
        ...['-', 'Insert column left', 'Insert column right', 'Delete column'],
        ...['-', 'Merge cells', 'Split Cells…', 'Cell Properties…'],
        ...['-', 'Repeat header rows', 'Distribute rows', 'Distribute columns', 'Sort…'],
        ...['Table Properties…', 'Right-to-left table', 'Delete table'],
    ]);
    await expect(row(page, /^Cut/)).toBeInViewport({ ratio: 1 });
    await expect(row(page, 'Delete table')).toBeInViewport({ ratio: 1 });
    await expect(row(page, 'Merge cells')).toHaveAttribute('title', 'Select several cells to merge');
    await row(page, 'Insert row below').click();
    await expect(page.locator('.a11y-mirror table tr')).toHaveCount(3);
    /* The caret goes into the new row, under the place of the press (#1104). */
    await page.keyboard.type('Q');
    expect(await documentText(page)).toContain('A1\tB1\n\tQ\nA2\tB2');
});

test('in a header: into it from the margin, out of it again; the keys follow', async ({ page }) => {
    await open(page);
    const margin = await client(page, 300, 40);
    await page.mouse.click(margin.x, margin.y, { button: 'right' });
    await row(page, 'Edit header').click();
    await page.keyboard.type('Kopf');
    await settle(page);

    const caret = (await page.locator('.caret').boundingBox())!;
    await page.mouse.click(caret.x - 3, caret.y + caret.height / 2, { button: 'right' });
    await expect(row(page, 'Close header')).toBeVisible();
    expect((await rows(page)).slice(-2)).toEqual(['-', 'Close header']);
    const comment = row(page, 'New Comment');
    await expect(comment).toBeDisabled();
    await expect(comment).toHaveAttribute('title', /header, footer, note or text box/);
    await row(page, 'Close header').click();
    await page.keyboard.type('Z');
    expect(await paragraph(page, PLAIN)).toBe('Plain words to look atZ');
});

test('in a text box: the rows of its text, those of the box itself are grey', async ({ page }) => {
    await open(page);
    await (await ribbonTool(page, 'Insert', 'Insert text box')).click();
    await settle(page);
    await page.keyboard.type('Boxed');
    await settle(page);
    const caret = (await page.locator('.caret').boundingBox())!;
    await page.mouse.click(caret.x - 3, caret.y + caret.height / 2, { button: 'right' });
    await expect(menu(page)).toBeVisible();
    const box = ['Wrap Text', 'Alt text…', 'Size and Position…'];
    expect(await rows(page)).toEqual([...TEXT, '-', ...box, '-', 'Back to the text']);
    for (const name of box) {
        await expect(row(page, name)).toBeDisabled();
        await expect(row(page, name)).toHaveAttribute('title', /from inside the text box/);
    }
    await row(page, 'Back to the text').click();
    await page.keyboard.type('Z');
    expect(await documentText(page)).toContain('Z');
});

/** The row that ends the editing of the part a picture stands in. */
const LEAVES: Record<string, string> = {
    'a header': 'Close header',
    'a footnote': 'Back to the text',
    'a text box': 'Back to the text',
};
for (const place of PLACES) {
    test(`on a picture in ${place.name}: the same rows, and the way back to the text`, async ({
        page,
    }) => {
        await page.setViewportSize({ width: 1280, height: 1600 });
        await boot(page);
        await openDocx(page, 'place.docx', place.docx());
        await settle(page);
        await place.enter(page);
        const picture = await selectIn(page, place);
        await clickRect(page, picture.rect, { button: 'right' });
        await expect(row(page, 'Alt text…')).toBeEnabled();
        await expect(row(page, 'Wrap Text')).toBeVisible();
        const leaves = LEAVES[place.name];
        if (leaves === undefined) {
            /* In a cell the menu is about the picture, not about the table. */
            await expect(row(page, 'Insert row above')).toHaveCount(0);
            return;
        }
        await expect(row(page, 'New Comment')).toBeDisabled();
        await row(page, leaves).click();
        await settle(page);
        await page.keyboard.press('Shift+F10');
        await expect(menu(page)).toBeVisible();
        await expect(row(page, leaves)).toHaveCount(0);
        await expect(row(page, 'New Comment')).toBeEnabled();
    });
}

test('while changes are recorded: deciding is offered, what cannot be recorded is grey with the reason', async ({
    page,
}) => {
    await open(page);
    await setTracking(page, true);
    await rightClick(page, inCell(block(TABLE_AT), 0, 0), 1);
    await expect(row(page, 'Delete column')).toBeDisabled();
    await expect(row(page, 'Delete column')).toHaveAttribute('title', /turn off Track Changes first/);
    /* Rows that change places are recorded (#660). */
    for (const name of ['Insert row below', 'Sort…']) await expect(row(page, name)).toBeEnabled();
    await page.keyboard.press('Escape');
    await rightClick(page, block(PLAIN), 6);
    await page.keyboard.press('Escape');
    await page.keyboard.type('own');
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('Shift+F10');
    await page.keyboard.press('r');
    await expect(row(page, 'Reject change')).toBeFocused();
    await page.keyboard.press('Enter');
    await settle(page);
    expect(await paragraph(page, PLAIN)).toBe('Plain words to look at');
});

test('keys typed before the menu is there are the menu\'s, not the document\'s', async ({ page }) => {
    await open(page);
    await caretRectAt(page, block(PLAIN), 6);
    await page.locator(INPUT).focus();
    for (let i = 0; i < 5; i++) await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
    /* One go, no answer of the engine in between. */
    await burst(page, [
        { key: 'F10', code: 'F10', shift: true },
        { key: 'f', code: 'KeyF', types: 'f' },
        { key: 'Enter', code: 'Enter' },
    ]);
    const font = page.getByRole('dialog', { name: 'Font' });
    await expect(font).toBeVisible();
    await page.keyboard.press('Escape');
    expect(await paragraph(page, PLAIN)).toBe('Plain words to look at');

    /* A press that comes instead takes the menu back, and the keys with it. */
    const to = await at(page, block(PLAIN), 2);
    await page.keyboard.press('Shift+F10');
    await page.mouse.click(to.x, to.y);
    await expect(menu(page)).toHaveCount(0);
    await page.keyboard.type('!');
    expect(await paragraph(page, PLAIN)).toBe('Pl!ain words to look at');
});

test('in a protected document: what it refuses is grey and says why, Copy works', async ({
    page,
    context,
}) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await open(page, TABLE + p('Locked words'), protectionSettingsXml('readOnly'));
    const word = await at(page, block(1), 3);
    await page.mouse.dblclick(word.x, word.y);
    await settle(page);
    await page.mouse.click(word.x, word.y, { button: 'right' });
    for (const name of [/^Cut/, /^Paste as/, 'Font…', 'Link…', 'New Comment']) {
        await expect(row(page, name)).toBeDisabled();
        await expect(row(page, name)).toHaveAttribute('title', /this document is protected/);
    }
    const taken = await copied(page, () => row(page, /^Copy/).click());
    expect(String(taken['text/plain']).trim()).toBe('Locked');
    await rightClick(page, inCell(block(0), 0, 0), 1);
    await expect(row(page, 'Delete table')).toBeDisabled();
    await expect(row(page, 'Delete table')).toHaveAttribute('title', /this document is protected/);
});

test('outside a page the browser\'s own menu stays, also while the caret is in a table (#1167)', async ({
    page,
}) => {
    await open(page);
    /* `window` hears it last: was it taken? */
    await page.evaluate(() => {
        window.addEventListener('contextmenu', (e) => {
            (window as any).__taken = e.defaultPrevented;
            e.preventDefault();
        });
    });
    const taken = () => page.evaluate(() => (window as any).__taken as boolean);
    const inTable = await at(page, inCell(block(TABLE_AT), 1, 1), 1);
    /* The first right click into the table: its own menu at once. */
    await page.mouse.click(inTable.x, inTable.y, { button: 'right' });
    await expect(row(page, 'Delete table')).toBeVisible();
    expect(await taken()).toBe(true);
    await page.keyboard.press('Escape');

    await page.keyboard.press('Control+f');
    const search = page.locator('.nge-navigation input').first();
    await expect(search).toBeFocused();
    await search.click({ button: 'right' });
    expect(await taken()).toBe(false);
    await settle(page);
    await expect(menu(page)).toHaveCount(0);

    await openTab(page, 'Home');
    await page.getByRole('button', { name: 'Bold', exact: true }).click({ button: 'right' });
    expect(await taken()).toBe(false);
    const desk = (await page.locator('.editor-page').first().boundingBox())!;
    await page.mouse.click(desk.x - 20, desk.y + 300, { button: 'right' });
    expect(await taken()).toBe(false);
    await settle(page);
    await expect(menu(page)).toHaveCount(0);
});

test('with the keyboard: at the caret, letters and arrows, a comment, back to the text', async ({
    page,
}) => {
    await open(page);
    await caretRectAt(page, block(PLAIN), 6);
    await page.locator(INPUT).focus();
    for (let i = 0; i < 5; i++) await page.keyboard.press('Shift+ArrowRight');
    await page.keyboard.press('ContextMenu');
    await expect(row(page, /^Cut/)).toBeFocused();
    const caret = (await page.locator(INPUT).boundingBox())!;
    const box = (await menu(page).boundingBox())!;
    expect(Math.abs(box.y - (caret.y + caret.height))).toBeLessThan(3);
    expect(Math.abs(box.x - caret.x)).toBeLessThan(6);

    await page.keyboard.press('ArrowUp');
    await expect(row(page, 'New Comment')).toBeFocused();
    await page.keyboard.press('p');
    await expect(row(page, PASTE)).toBeFocused();
    await page.keyboard.press('p');
    await expect(row(page, 'Paste as text only')).toBeFocused();
    /* Tab leaves it like Escape: there is no button to go on from. */
    await page.keyboard.press('Tab');
    await expect(menu(page)).toHaveCount(0);
    await expect(page.locator(INPUT)).toBeFocused();

    await page.keyboard.press('Shift+F10');
    await page.keyboard.press('n');
    await page.keyboard.press('Enter');
    const draft = page.getByRole('dialog', { name: 'New comment' });
    await expect(draft.getByRole('textbox', { name: 'Comment text' })).toBeFocused();
    await expect(draft).toBeInViewport({ ratio: 1 });
    await page.keyboard.type('Which words?');
    await draft.getByRole('button', { name: 'Comment', exact: true }).click();
    await expect(page.locator('.nge-cm__card')).toContainText('Which words?');
    await expect(page.locator(INPUT)).toBeFocused();
});

test('at the edges of a 1280 pixels wide window it stays inside, and the wheel closes it', async ({
    page,
}) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await open(page);
    const card = (await page.locator('.editor-page').first().boundingBox())!;
    for (const [x, y] of [
        [card.x + card.width - 4, 680],
        [card.x + 4, 680],
        [card.x + card.width - 4, card.y + 4],
    ] as const) {
        await page.mouse.click(x, y, { button: 'right' });
        await expect(menu(page)).toBeInViewport({ ratio: 1 });
        const box = (await menu(page).boundingBox())!;
        expect(box.y + box.height).toBeLessThanOrEqual(713);
        expect(box.x).toBeGreaterThanOrEqual(8);
    }
    /* On the menu itself no second one of the browser. */
    await page.evaluate(() =>
        window.addEventListener('contextmenu', (e) => ((window as any).__taken = e.defaultPrevented)),
    );
    await row(page, 'Font…').click({ button: 'right' });
    expect(await page.evaluate(() => (window as any).__taken)).toBe(true);
    await expect(menu(page)).toBeVisible();
    await page.mouse.move(card.x + 200, card.y + 300);
    await page.mouse.wheel(0, 200);
    await expect(menu(page)).toHaveCount(0);
});

test('in the Arabic interface, on Arabic text: its words, from right to left', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('nge.language', 'ar'));
    await open(page);
    const to = await at(page, block(ARABIC), 9);
    await page.mouse.click(to.x, to.y, { button: 'right' });
    const arabic = page.getByRole('menu', { name: 'قائمة الصفحة' });
    await expect(arabic).toBeVisible();
    await expect(arabic.getByRole('menuitem', { name: 'لصق كنص فقط' })).toBeVisible();
    /* It opens towards the end of the line: to the left of the pointer. */
    const box = (await arabic.boundingBox())!;
    expect(Math.abs(box.x + box.width - to.x)).toBeLessThan(2);
    await page.keyboard.press('Escape');
    await page.keyboard.type('س');
    expect(await paragraph(page, ARABIC)).toContain('س');
    expect((await paragraph(page, ARABIC)).length).toBe('هذه كلمات عربية للتجربة'.length + 1);

    /* A press in the selection is about all of it. */
    await caretRectAt(page, block(PLAIN));
    const picture = (await waitForImages(page, 1))[0]!;
    await clickRect(page, picture.rect, { button: 'right' });
    await expect(arabic.getByRole('menuitem', { name: 'التفاف النص' })).toBeVisible();
    await arabic.getByRole('menuitem', { name: 'التفاف النص' }).click();
    await expect(page.getByRole('menuitemradio', { name: 'مربع' })).toBeInViewport({ ratio: 1 });

    /* No place has a row that is English, cut off or outside the window. */
    const walk = new Walk(page);
    await walk.look('on a picture');
    await page.keyboard.press('Escape');
    await page.keyboard.press('Escape');
    const places: [string, Step[], number][] = [
        ['on a link', block(LINK), 11],
        ['on a field', block(FIELD), 14],
        ['on a change', block(CHANGES), 6],
        ['in a list', block(LIST + 1), 2],
        ['in a table', inCell(block(TABLE_AT), 0, 0), 1],
    ];
    for (const [where, steps, offset] of places) {
        const to = await at(page, steps, offset);
        await page.mouse.click(to.x, to.y, { button: 'right' });
        await expect(arabic).toBeVisible();
        await walk.look(where);
        await page.keyboard.press('Escape');
        await expect(arabic).toHaveCount(0);
    }
    /* The names of files, fonts and people are nobody's words. */
    const names = /\.docx|nge-font__origin|nge-tc__author/;
    expect(walk.found.filter((f) => !names.test(f))).toEqual([]);
});
