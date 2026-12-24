/* Issues #846 / #149 — links as a person makes, changes, removes and follows
 * them: the real keyboard, the real mouse, File -> Save. `__dispatch` only
 * places the caret and reads back. No test loads a real site. */
import { test, expect, type Page } from '@playwright/test';
import { copied } from './helpers/clipboard';
import { boot, burst, documentText, ribbonTool, settle } from './helpers/editor';
import { documentXml, protectionSettingsXml, storedDocx, stylesXml } from './helpers/docx';
import { partXml, saveThroughFileMenu } from './helpers/review';
import { RED, clickRect, insertPng, waitForImages } from './helpers/images';
import { block, caretRectAt, client, openDocx, p } from './helpers/tables';

const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/>' +
        '<w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>',
);
const HEADING = '<w:pPr><w:pStyle w:val="Heading1"/></w:pPr>';
const field = (kind: string): string => `<w:r><w:fldChar w:fldCharType="${kind}"/></w:r>`;
const link = (instr: string, text: string): string =>
    `${field('begin')}<w:r><w:instrText xml:space="preserve"> HYPERLINK ${instr} </w:instrText></w:r>` +
    `${field('separate')}<w:r><w:t>${text}</w:t></w:r>${field('end')}`;

/** Open `body` and wait until `text` is the document's. */
async function open(page: Page, body: string, text: string, settings?: string): Promise<void> {
    await boot(page);
    await openDocx(page, 'links.docx', storedDocx(documentXml(body), STYLES, settings));
    await expect.poll(() => documentText(page)).toBe(text);
}

/** Client px of a point just inside the character at `offset`. */
async function inText(page: Page, idx: number, offset: number): Promise<{ x: number; y: number }> {
    const r = await caretRectAt(page, block(idx), offset);
    await settle(page);
    return client(page, r.x + 1, r.y + r.h / 2);
}

const dialog = (page: Page) => page.getByRole('dialog', { name: 'Link', exact: true });
const modal = (page: Page) => page.locator('.nge-dialog');
const card = (page: Page) => page.locator('.nge-linkcard');
const address = (page: Page) => modal(page).getByRole('textbox', { name: 'Address' });
const shown = (page: Page) => modal(page).getByRole('textbox', { name: 'Display text:' });

/** Select `[from, to)` of a paragraph with the keyboard. */
async function select(page: Page, idx: number, from: number, to: number): Promise<void> {
    await caretRectAt(page, block(idx), from);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    for (let i = from; i < to; i++) await page.keyboard.press('Shift+ArrowRight');
}

test('Ctrl+K makes the selection a link, typing goes on beside it, and the file holds it (#846)', async ({
    page,
}) => {
    await open(page, p('Read the manual today'), 'Read the manual today');
    await select(page, 0, 9, 15);
    await page.keyboard.press('Control+k');
    await expect(modal(page)).toBeVisible();
    await expect(address(page)).toBeFocused();
    await expect(shown(page)).toHaveValue('manual');
    await expect(modal(page).getByRole('button', { name: 'Insert' })).toBeDisabled();

    await page.keyboard.type('example.com/a');
    await page.keyboard.press('Enter');
    await expect(modal(page)).toHaveCount(0);
    /* The caret is at the link's end, the keys are the document's again. */
    await page.keyboard.type('s');
    expect(await documentText(page)).toBe('Read the manuals today');

    const saved = await saveThroughFileMenu(page);
    const xml = partXml(saved, 'word/document.xml');
    const made = /<w:hyperlink [^>]*r:id="([^"]+)"[^>]*>(.*?)<\/w:hyperlink>/.exec(xml);
    expect(made?.[2]).toContain('<w:rStyle w:val="Hyperlink"/>');
    expect(made?.[2]).toContain('manual</w:t>');
    expect(xml).toContain('s today</w:t>');
    const rels = partXml(saved, 'word/_rels/document.xml.rels');
    expect(rels).toContain(`Id="${made?.[1]}"`);
    expect(rels).toMatch(/Target="https:\/\/example\.com\/a"[^>]*TargetMode="External"/);
    expect(partXml(saved, 'word/styles.xml')).toContain('w:styleId="Hyperlink"');

    /* One step, one undo: the typing, then the link. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    const undone = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    expect(undone).not.toContain('<w:hyperlink');
});

test('keys typed right behind Ctrl+K land in the address box (#846)', async ({ page }) => {
    await open(page, p('Some text'), 'Some text');
    await select(page, 0, 0, 4);
    /* One synchronous task: no engine reply can come between. */
    const focused = await page.evaluate(() => {
        const ta = document.querySelector<HTMLTextAreaElement>('textarea[data-nge-hidden-input]')!;
        const press = { key: 'k', code: 'KeyK', ctrlKey: true, bubbles: true, cancelable: true };
        ta.dispatchEvent(new KeyboardEvent('keydown', press));
        const box = document.activeElement as HTMLInputElement;
        box.value = 'example.com';
        box.dispatchEvent(new InputEvent('input', { bubbles: true }));
        return box.getAttribute('aria-label');
    });
    expect(focused).toBe('Address');
    /* The engine's answer fills the text, never the box being typed in. */
    await expect(shown(page)).toHaveValue('Some');
    await expect(address(page)).toHaveValue('example.com');
    await page.keyboard.press('Escape');

    /* Enter in the same task too: the selected text is linked, not replaced
       by the address. */
    await select(page, 0, 0, 4);
    await page.evaluate(() => {
        const ta = document.querySelector<HTMLTextAreaElement>('textarea[data-nge-hidden-input]')!;
        const press = { key: 'k', code: 'KeyK', ctrlKey: true, bubbles: true, cancelable: true };
        ta.dispatchEvent(new KeyboardEvent('keydown', press));
        const box = document.activeElement as HTMLInputElement;
        box.value = 'example.com';
        box.dispatchEvent(new InputEvent('input', { bubbles: true }));
        box.form!.requestSubmit();
        box.form?.requestSubmit();
    });
    await expect(modal(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('Some text');
    const xml = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    expect(/<w:hyperlink [^>]*>(.*?)<\/w:hyperlink>/.exec(xml)?.[1]).toContain('Some</w:t>');
});

test('the dialog still inserts after the engine restarted under it (#846)', async ({ page }) => {
    test.setTimeout(60_000);
    await open(page, p('Some text'), 'Some text');
    await caretRectAt(page, block(0), 9);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    /* The key before Ctrl+K stops the engine: what the dialog asks it when it
       opens is never answered. */
    await page.evaluate(() => (window as any).__engineClient.armTrap(1));
    await burst(page, ['x', { key: 'k', code: 'KeyK', ctrl: true }]);
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 30_000,
    });
    await address(page).fill('example.com');
    await address(page).press('Enter');
    await expect(modal(page)).toHaveCount(0);
    expect(await documentText(page)).toContain('example.com');
});

test('an address no editor opens is refused with a message; Escape leaves the text alone (#846)', async ({
    page,
}) => {
    await open(page, p('Some text'), 'Some text');
    await select(page, 0, 0, 4);
    await page.keyboard.press('Control+k');
    await address(page).fill('javascript:alert(1)');
    await page.keyboard.press('Enter');
    await expect(modal(page).getByRole('alert')).toContainText('can be linked');
    await expect(modal(page)).toBeVisible();
    /* The message is about the address: it does not follow to the places. */
    await modal(page).getByRole('tab', { name: 'Headings and Bookmarks' }).click();
    await expect(modal(page).getByRole('alert')).toBeEmpty();
    await page.keyboard.press('Escape');
    await expect(modal(page)).toHaveCount(0);
    /* The selection and the keyboard are back. */
    await page.keyboard.type('Any');
    expect(await documentText(page)).toBe('Any text');
    const xml = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    expect(xml).not.toContain('hyperlink');
});

test('a click on a link shows its card: the full address, copy, edit, remove (#846)', async ({
    page,
    context,
}) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await open(
        page,
        `<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r>${link('"https://example.com/old"', 'the page')}<w:r><w:t xml:space="preserve"> now</w:t></w:r></w:p>`,
        'See the page now',
    );
    const at = await inText(page, 0, 7);
    await expect(card(page)).toHaveCount(0);
    await page.mouse.click(at.x, at.y);
    await expect(card(page)).toContainText('https://example.com/old');
    const title = card(page).getByRole('link', { name: 'example.com/old' });
    await expect(title).toHaveAttribute('rel', 'noopener noreferrer');
    await expect(title).toHaveAttribute('target', '_blank');

    const copyLink = card(page).getByRole('button', { name: 'Copy link' });
    expect(await copied(page, () => copyLink.click())).toMatchObject({
        'text/plain': 'https://example.com/old',
    });
    /* The next key is the document's. */
    await expect(page.locator('textarea[data-nge-hidden-input]')).toBeFocused();

    /* Escape hides it, a click elsewhere too. */
    await page.keyboard.press('Escape');
    await expect(card(page)).toHaveCount(0);
    await page.mouse.click(at.x, at.y);
    await expect(card(page)).toBeVisible();
    const outside = await inText(page, 0, 1);
    await page.mouse.click(outside.x, outside.y);
    await expect(card(page)).toHaveCount(0);

    await page.mouse.click(at.x, at.y);
    await card(page).getByRole('button', { name: 'Edit link' }).click();
    await expect(shown(page)).toHaveValue('the page');
    await expect(address(page)).toHaveValue('https://example.com/old');
    await shown(page).fill('our page');
    await address(page).fill('name@example.com');
    await page.keyboard.press('Enter');
    await expect(modal(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('See our page now');

    const edited = await inText(page, 0, 7);
    await page.mouse.click(edited.x, edited.y);
    await expect(card(page)).toContainText('mailto:name@example.com');
    await card(page).getByRole('button', { name: 'Remove link' }).click();
    await expect(card(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('See our page now');
    const xml = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    expect(xml).not.toMatch(/hyperlink/i);
});

test('an address with an override character in it cannot read as another one (#846)', async ({
    page,
}) => {
    /* Drawn as it is stored, this one reads `https://bank.com/…`. */
    const stored = 'https://\u202Ea@evil.example/moc.knab';
    const spelled = 'https://%E2%80%AEa@evil.example/moc.knab';
    await open(page, `<w:p>${link(`"${stored}"`, 'the bank')}</w:p>`, 'the bank');
    await page.evaluate(() => {
        (window as any).__opened = [];
        window.open = (...args: unknown[]) => {
            (window as any).__opened.push(args);
            return null;
        };
    });
    const at = await inText(page, 0, 3);
    await page.mouse.click(at.x, at.y);
    await expect(card(page).locator('.nge-linkcard__address')).toHaveText(spelled);
    const title = card(page).getByRole('link', { name: spelled.slice('https://'.length) });
    await title.click();
    expect(await page.evaluate(() => (window as any).__opened)).toEqual([
        [stored, '_blank', 'noopener,noreferrer'],
    ]);

    /* The dialog spells it alike; a new text alone leaves the file's own. */
    await card(page).getByRole('button', { name: 'Edit link' }).click();
    await expect(address(page)).toHaveValue(spelled);
    await shown(page).fill('a bank');
    await page.keyboard.press('Enter');
    await expect(modal(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('a bank');
    const rels = partXml(await saveThroughFileMenu(page), 'word/_rels/document.xml.rels');
    expect(rels).toContain(`Target="${stored}"`);
});

test('Ctrl+click opens an address beside the editor; a plain click does not (#149)', async ({
    page,
}) => {
    await open(
        page,
        `<w:p>${link('"https://example.com/x"', 'outside')}<w:r><w:t xml:space="preserve"> and </w:t></w:r>` +
            `${link('"javascript:alert(1)"', 'unsafe')}</w:p>`,
        'outside and unsafe',
    );
    await page.evaluate(() => {
        (window as any).__opened = [];
        window.open = (...args: unknown[]) => {
            (window as any).__opened.push(args);
            return null;
        };
    });
    const opened = () => page.evaluate(() => (window as any).__opened as unknown[][]);
    const at = await inText(page, 0, 3);
    await page.mouse.click(at.x, at.y);
    await settle(page);
    expect(await opened()).toEqual([]);

    const cursor = () =>
        page.evaluate(() => getComputedStyle(document.querySelector('.editor-canvas')!).cursor);
    expect(await cursor()).toBe('text');
    await page.keyboard.down('Control');
    await expect.poll(cursor).toBe('pointer');
    await page.mouse.click(at.x, at.y);
    await expect
        .poll(opened)
        .toEqual([['https://example.com/x', '_blank', 'noopener,noreferrer']]);

    /* An address from the file that no editor opens stays closed. */
    const unsafe = await inText(page, 0, 15);
    await page.mouse.move(unsafe.x, unsafe.y);
    await expect.poll(cursor).toBe('text');
    await page.mouse.click(unsafe.x, unsafe.y);
    await page.keyboard.up('Control');
    await settle(page);
    expect(await opened()).toHaveLength(1);
    await page.mouse.click(unsafe.x, unsafe.y);
    await expect(card(page)).toContainText('cannot be opened');
    await expect(card(page)).toContainText('javascript:alert(1)');
    await expect(card(page).getByRole('link')).toHaveCount(0);
});

test('Ctrl+click on a table-of-contents entry goes to its heading, pages away (#149)', async ({
    page,
}) => {
    const filler = Array.from({ length: 400 }, (_, i) => `Line ${i}`);
    const body = [
        `<w:p>${field('begin')}<w:r><w:instrText xml:space="preserve"> TOC \\o "1-3" \\h \\z \\u </w:instrText></w:r>${field('separate')}`,
        '<w:hyperlink w:anchor="_Toc1"><w:r><w:t>Results</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>9</w:t></w:r></w:hyperlink></w:p>',
        `<w:p>${field('end')}</w:p>`,
        ...filler.map((t) => p(t)),
        `<w:p>${HEADING}<w:bookmarkStart w:id="1" w:name="_Toc1"/><w:r><w:t>Results</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p>`,
        ...filler.map((t) => p(t)),
    ].join('');
    await open(page, body, ['Results\t9', '', ...filler, 'Results', ...filler].join('\n'));
    const at = await inText(page, 0, 3);
    const scrolled = () =>
        page.evaluate(() => document.querySelector('.editor-viewport')!.scrollTop);
    await page.locator('.editor-viewport').evaluate((v) => (v.scrollTop = 0));
    await page.keyboard.down('Control');
    await page.mouse.click(at.x, at.y);
    await page.keyboard.up('Control');
    await expect.poll(scrolled).toBeGreaterThan(2000);
    /* The caret is there: typing goes in front of the heading's text. */
    await page.keyboard.type('Final ');
    const text = await documentText(page);
    expect(text).toContain('Line 399\nFinal Results\nLine 0');
});

test('a link to a heading of the document (#846)', async ({ page }) => {
    await open(
        page,
        `${p('Look below')}<w:p>${HEADING}<w:r><w:t>Costs</w:t></w:r></w:p>`,
        'Look below\nCosts',
    );
    await select(page, 0, 5, 10);
    /* The toolbar opens the same dialog. */
    await (await ribbonTool(page, 'Insert', 'Link')).click();
    await modal(page).getByRole('tab', { name: 'Headings and Bookmarks' }).click();
    await expect(modal(page).getByRole('button', { name: 'Insert' })).toBeDisabled();
    await modal(page).getByRole('button', { name: 'Costs' }).click();
    await modal(page).getByRole('button', { name: 'Insert' }).click();
    await expect(modal(page)).toHaveCount(0);

    const at = await inText(page, 0, 7);
    await page.mouse.click(at.x, at.y);
    await card(page).getByRole('button', { name: 'Costs' }).click();
    await expect(card(page)).toHaveCount(0);
    await page.keyboard.type('All ');
    expect(await documentText(page)).toBe('Look below\nAll Costs');

    const xml = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    const name = /<w:hyperlink [^>]*w:anchor="([^"]+)"/.exec(xml)?.[1];
    expect(name).toBeDefined();
    expect(xml.slice(xml.indexOf('Heading1'))).toContain(`w:name="${name}"`);
});

test('a link in a header is written into the header part (#846, #285)', async ({ page }) => {
    await open(page, p('Body'), 'Body');
    const top = await client(page, 200, 60);
    await page.mouse.dblclick(top.x, top.y);
    await page.keyboard.type('Head');
    await page.keyboard.press('Shift+Control+ArrowLeft');
    await page.keyboard.press('Control+k');
    await expect(shown(page)).toHaveValue('Head');
    await page.keyboard.type('https://example.com/h');
    await page.keyboard.press('Enter');
    await expect(modal(page)).toHaveCount(0);

    /* Its card is closed by Escape; the header stays open. */
    await settle(page);
    const caret = await page.locator('.caret').first().boundingBox();
    await page.mouse.click(caret!.x - 5, caret!.y + caret!.height / 2);
    await expect(card(page)).toContainText('https://example.com/h');
    await page.keyboard.press('Escape');
    await expect(card(page)).toHaveCount(0);
    await page.keyboard.press('End');
    await page.keyboard.type('!');
    const saved = await saveThroughFileMenu(page);
    expect(partXml(saved, 'word/header1.xml')).toMatch(
        /<w:hyperlink [^>]*r:id="[^"]+".*<\/w:hyperlink>.*!<\/w:t>/,
    );
    expect(partXml(saved, 'word/_rels/header1.xml.rels')).toContain('https://example.com/h');
    expect(partXml(saved, 'word/_rels/document.xml.rels')).not.toContain('https://example.com/h');
});

test('a protected document opens no link dialog and says why (#846)', async ({ page }) => {
    await open(page, p('Locked'), 'Locked', protectionSettingsXml('readOnly'));
    await select(page, 0, 0, 3);
    await settle(page);
    await expect(await ribbonTool(page, 'Insert', 'Link')).toBeDisabled();
    await page.keyboard.press('Control+k');
    await expect(page.locator('.nge-toast__message')).toBeVisible();
    await expect(dialog(page)).toHaveCount(0);
});

test('Ctrl+K on a selected picture links the picture (#846)', async ({ page }) => {
    await open(page, `${p('Above')}${p('Below')}`, 'Above\nBelow');
    await caretRectAt(page, block(1), 0);
    await insertPng(page, RED);
    const [picture] = await waitForImages(page, 1);
    /* The caret stays in the first paragraph; the click selects the picture. */
    await caretRectAt(page, block(0), 2);
    await clickRect(page, picture!.rect);
    await page.keyboard.press('Control+k');
    await expect(address(page)).toBeFocused();
    await expect(shown(page)).toHaveCount(0);
    await page.keyboard.type('example.com');
    await page.keyboard.press('Enter');
    await expect(modal(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('Above\nBelow');
    const xml = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    expect(/<w:hyperlink [^>]*>(.*?)<\/w:hyperlink>/.exec(xml)?.[1]).toContain('<w:drawing>');
});

test('the card stays on the page beside a link at its right edge (#846)', async ({ page }) => {
    const rtl = link('"https://example.com/a-long-address-to-show-in-the-card"', 'رابط');
    await open(page, `<w:p><w:pPr><w:bidi/></w:pPr>${rtl}</w:p>`, 'رابط');
    const at = await inText(page, 0, 4);
    await page.mouse.click(at.x, at.y);
    const box = await card(page).boundingBox();
    const sheet = await page.locator('.editor-page').first().boundingBox();
    expect(box!.x + box!.width).toBeLessThanOrEqual(sheet!.x + sheet!.width + 1);
    expect(box!.x).toBeLessThan(at.x);
    expect(box!.x + box!.width).toBeGreaterThan(at.x);
});
