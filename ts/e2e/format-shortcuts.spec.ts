import { test, expect, type Page } from '@playwright/test';
import { boot, burst, settle } from './helpers/editor';
import { documentXml, protectionSettingsXml, readZipEntry, storedDocx } from './helpers/docx';
import { clickRect, insertPng, RED, waitForImages } from './helpers/images';
import { block, caretRectAt, openDocx, p } from './helpers/tables';

/* Issue #848 - Word's formatting shortcuts (`@nge/core` `formatShortcuts.ts`,
 * the table of UX_BEHAVIOR_SPEC §IX), each pressed once on the real keyboard.
 *
 * Every row: the key changes the saved `word/document.xml` as Word's command
 * does, in ONE undo step (Ctrl+Z gives the old bytes back), and the
 * browser's own action on that key is prevented. Many had one: Ctrl+L goes
 * to the address bar, Ctrl+D bookmarks, Ctrl+R reloads, Ctrl+J opens the
 * downloads, Ctrl+1 / 2 / 5 switch tabs. */

const INPUT = 'textarea[data-nge-hidden-input]';

/** The save is behind the commands of every key pressed so far. */
async function savedXml(page: Page): Promise<string> {
    const bytes = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return Array.from(evt.bytes as Uint8Array);
    });
    return readZipEntry(new Uint8Array(bytes), 'word/document.xml');
}

/** Records `[code, defaultPrevented]` of every keydown, after every handler
 *  of the page ran. */
async function watchKeys(page: Page): Promise<void> {
    await page.evaluate(() => {
        const seen: [string, boolean][] = [];
        (window as any).__keys = seen;
        window.addEventListener('keydown', (e) => {
            setTimeout(() => seen.push([e.code, e.defaultPrevented]), 0);
        });
    });
}

const lastKey = (page: Page): Promise<[string, boolean]> =>
    page.evaluate(
        () =>
            new Promise((resolve) => {
                setTimeout(() => resolve((window as any).__keys.at(-1)), 5);
            }),
    );

/** Press the key and check the browser was kept from acting on it. */
async function press(page: Page, keys: string): Promise<void> {
    await page.keyboard.press(keys);
    expect(await lastKey(page), `${keys}: the browser's action`).toEqual([
        keys.split('+').at(-1),
        true,
    ]);
}

interface Row {
    keys: string;
    /** Keys pressed first, on the same selection. */
    before?: string[];
    /** What the saved document says after the key; `not`: no longer says. */
    has?: string | RegExp;
    not?: string | RegExp;
}

const size = (halfPoints: number) => `<w:sz w:val="${halfPoints}"/>`;
const RIGHT = /<w:jc w:val="right"\/>/;
const ROWS: Row[] = [
    /* The alignment keys toggle, as in Word for the web. */
    { keys: 'Control+KeyE', has: '<w:jc w:val="center"/>' },
    { keys: 'Control+KeyE', before: ['Control+KeyE'], not: 'w:val="center"' },
    { keys: 'Control+KeyR', has: RIGHT },
    { keys: 'Control+KeyR', before: ['Control+KeyR'], not: RIGHT },
    { keys: 'Control+KeyJ', has: '<w:jc w:val="both"/>' },
    { keys: 'Control+KeyJ', before: ['Control+KeyJ'], not: 'w:val="both"' },
    { keys: 'Control+KeyL', has: '<w:jc w:val="both"/>' },
    { keys: 'Control+KeyL', before: ['Control+KeyL'], not: 'w:val="both"' },
    { keys: 'Control+KeyL', before: ['Control+KeyE'], not: 'w:val="center"' },
    { keys: 'Control+KeyM', has: '<w:ind w:left="720"/>' },
    { keys: 'Control+Shift+KeyM', before: ['Control+KeyM'], not: '<w:ind ' },
    { keys: 'Control+Digit2', has: 'w:line="480"' },
    { keys: 'Control+Digit5', has: 'w:line="360"' },
    { keys: 'Control+Digit1', before: ['Control+Digit2'], not: 'w:line="480"' },
    { keys: 'Control+BracketRight', has: size(50) },
    { keys: 'Control+BracketLeft', has: size(46) },
    { keys: 'Control+Shift+Period', has: size(52) },
    { keys: 'Control+Shift+Comma', has: size(44) },
    { keys: 'Control+Equal', has: '<w:vertAlign w:val="subscript"/>' },
    { keys: 'Control+Shift+Equal', has: '<w:vertAlign w:val="superscript"/>' },
    { keys: 'Control+Shift+KeyX', has: '<w:strike/>' },
    { keys: 'Alt+Shift+Digit5', has: '<w:strike/>' },
    { keys: 'Control+Shift+KeyA', has: '<w:caps/>' },
    { keys: 'Control+Shift+KeyK', has: '<w:smallCaps/>' },
    { keys: 'Control+Period', has: '<w:numPr>' },
    { keys: 'Control+Shift+KeyL', has: '<w:numPr>' },
    { keys: 'Control+Slash', has: '<w:numPr>' },
    { keys: 'Control+Slash', before: ['Control+Slash'], not: '<w:numPr>' },
    { keys: 'Control+Shift+KeyN', before: ['Control+Alt+Digit1'], not: 'Heading1' },
    { keys: 'Control+Alt+Digit0', before: ['Control+Alt+Digit1'], not: 'Heading1' },
    { keys: 'Control+Space', before: ['Control+KeyB', 'Control+KeyI'], not: /<w:[bi]\/>/ },
    { keys: 'Control+KeyQ', before: ['Control+KeyE', 'Control+KeyM'], not: /<w:(jc|ind) / },
    { keys: 'Shift+F3', has: '>Alpha beta<' },
    { keys: 'Control+Shift+Space', has: '\u00a0 beta' },
    { keys: 'Control+Shift+Minus', has: '<w:noBreakHyphen/>' },
    { keys: 'Alt+Shift+Minus', has: '<w:noBreakHyphen/>' },
    { keys: 'Control+Alt+Minus', has: '<w:softHyphen/>' },
    { keys: 'Control+Enter', has: '<w:br w:type="page"/>' },
    { keys: 'Control+Shift+Enter', has: '<w:br w:type="column"/>' },
    { keys: 'Alt+Equal', has: /<m:oMath [^>]*>.*alpha.*<\/m:oMath>/ },
];

test('each formatting key does what it does in Word, in one undo step', async ({ page }) => {
    test.setTimeout(180_000);
    await boot(page);
    await watchKeys(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+KeyA');
    await page.keyboard.type('alpha beta');
    for (const { keys, before = [], has, not } of ROWS) {
        const name = [...before, keys].join(', ');
        /* The first word. */
        await page.keyboard.press('Control+Home');
        for (let i = 0; i < 5; i++) await page.keyboard.press('Shift+ArrowRight');
        const original = await savedXml(page);
        for (const k of before) await press(page, k);
        const start = await savedXml(page);
        if (not) expect(start, name).toMatch(not);
        await press(page, keys);
        const after = await savedXml(page);
        if (has) expect(after, name).toMatch(typeof has === 'string' ? literal(has) : has);
        if (not) expect(after, name).not.toMatch(typeof not === 'string' ? literal(not) : not);
        expect(after, name).not.toBe(start);
        await page.keyboard.press('Control+KeyZ');
        expect(await savedXml(page), `${name}: one step`).toBe(start);
        for (const _ of before) await page.keyboard.press('Control+KeyZ');
        expect(await savedXml(page), name).toBe(original);
    }
});

const literal = (s: string): RegExp => new RegExp(s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));

test('the alignment buttons never toggle, only the keys do', async ({ page }) => {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+KeyA');
    await page.keyboard.type('alpha');
    for (const [name, jc] of [
        ['Align center', 'center'],
        ['Align end', 'right'],
    ] as const) {
        for (let i = 0; i < 2; i++) {
            await page.getByRole('button', { name }).click();
            expect(await savedXml(page), name).toContain(`<w:jc w:val="${jc}"/>`);
        }
    }
    /* The side the text is on without a word: the file says none (#1199). */
    for (let i = 0; i < 2; i++) {
        await page.getByRole('button', { name: 'Align start' }).click();
        expect(await savedXml(page), 'Align start').not.toContain('<w:jc ');
    }
});

test('Ctrl+D opens the Font dialog; a text box of the page keeps its keys', async ({ page }) => {
    await boot(page);
    await watchKeys(page);
    await page.locator(INPUT).focus();
    await press(page, 'Control+KeyD');
    const dialog = page.getByRole('dialog', { name: 'Font' });
    await expect(dialog).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);

    await page.getByRole('spinbutton', { name: 'Font size (pt)' }).focus();
    for (const key of ['KeyL', 'KeyE', 'KeyD', 'Space', 'Equal']) {
        await page.keyboard.press(`Control+${key}`);
        expect(await lastKey(page), 'not taken').toEqual([key, false]);
    }
    await expect(dialog).toHaveCount(0);
});

test('zoom keys are the browser\'s, not the document\'s', async ({ page }) => {
    await boot(page);
    await watchKeys(page);
    await page.locator(INPUT).focus();
    const zoom = page.locator('.nge-zoom__select').first();
    const before = await zoom.inputValue();
    for (const key of ['Minus', 'Digit0', 'NumpadAdd', 'NumpadSubtract']) {
        await page.keyboard.press(`Control+${key}`);
        expect(await lastKey(page)).toEqual([key, false]);
    }
    await press(page, 'Control+Equal');
    await settle(page);
    expect(await zoom.inputValue()).toBe(before);
});

test('in a protected document the keys change nothing and stay prevented', async ({ page }) => {
    await boot(page);
    await openDocx(
        page,
        'protected.docx',
        storedDocx(documentXml(p('alpha beta')), undefined, protectionSettingsXml('readOnly')),
    );
    await expect(page.locator('.a11y-mirror')).toContainText('alpha beta');
    const original = await savedXml(page);
    await watchKeys(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+KeyA');
    for (const { keys } of ROWS) await press(page, keys);
    await press(page, 'Control+KeyD');
    await expect(page.getByRole('dialog', { name: 'Font' })).toHaveCount(0);
    expect(await savedXml(page)).toBe(original);
});

/* The engine's caret is still where it was before the click on the picture. */
test('a key on a selected picture formats its paragraph, never the one with the caret', async ({
    page,
}) => {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+KeyA');
    await page.keyboard.type('first');
    await page.keyboard.press('Enter');
    await settle(page);
    await insertPng(page, RED);
    const [picture] = await waitForImages(page, 1);
    await page.keyboard.press('Control+Home');
    await settle(page);
    await clickRect(page, picture!.rect);
    await page.keyboard.press('Control+KeyE');
    await page.keyboard.press('Shift+F3');
    await page.keyboard.press('Control+Shift+Space');
    await page.keyboard.type('x');
    const [first, second] = (await savedXml(page)).match(/<w:p[ >][\s\S]*?<\/w:p>/g)!;
    expect(first).toContain('>first<');
    expect(first).not.toContain('<w:jc');
    expect(second).toContain('<w:jc w:val="center"/>');
    expect(second).toMatch(/<w:drawing>[\s\S]*<\/w:drawing>[\s\S]*>\u00a0x</);
});

/* The keys carry no position: pressed before the engine answered the click or
 * the typing in front of them, they act on what those just did. */
test('a shortcut right after a click or typing acts on the live caret', async ({ page }) => {
    await boot(page);
    await openDocx(page, 'two.docx', storedDocx(documentXml(p('first line') + p('second line'))));
    await expect(page.locator('.a11y-mirror')).toContainText('second line');
    const second = await caretRectAt(page, block(1), 3);
    await caretRectAt(page, block(0), 0);
    await settle(page);
    await burst(page, [
        { pointerdown: { x: second.x, y: second.y + second.h / 2 } },
        { pointerup: true },
        { key: 'e', code: 'KeyE', ctrl: true },
        { key: 'F3', code: 'F3', shift: true },
        { key: 'End' },
        ' TAIL',
        { key: 'F3', code: 'F3', shift: true },
        { key: ' ', code: 'Space', ctrl: true, shift: true },
        'x',
    ]);
    const xml = await savedXml(page);
    const [first, after] = xml.match(/<w:p[ >][\s\S]*?<\/w:p>/g)!;
    expect(first).toContain('>first line<');
    expect(first).not.toContain('<w:jc');
    expect(after).toContain('<w:jc w:val="center"/>');
    expect(after!.replace(/<[^>]*>/g, '')).toBe('Second line tail\u00a0x');
});
